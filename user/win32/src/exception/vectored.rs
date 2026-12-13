//! First-chance callbacks run outside the registration lock and may remove
//! themselves. Use fresh ids so removal and reuse cannot substitute a callback
//! in a dispatch already in progress.
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive};
use deados_bindings::{ExceptionFilter, ExceptionPointers, SrwLock};
const LIMIT: usize = 64;
struct Chain {
    entries: [Option<(usize, ExceptionFilter)>; LIMIT],
    next: usize,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut CHAIN: Chain = Chain {
    entries: [None; LIMIT],
    next: 1,
};
fn locked<T>(f: impl FnOnce(&mut Chain) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let r = f(&mut *(&raw mut CHAIN));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        r
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddVectoredExceptionHandler(
    first: u32,
    callback: Option<ExceptionFilter>,
) -> usize {
    let Some(callback) = callback else { return 0 };
    locked(|chain| {
        let Some(n) = chain.entries.iter().position(Option::is_none) else {
            return 0;
        };
        let id = chain.next;
        chain.next = id.wrapping_add(1).max(1);
        let at = if first != 0 {
            chain.entries.copy_within(..n, 1);
            0
        } else {
            n
        };
        chain.entries[at] = Some((id, callback));
        id
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveVectoredExceptionHandler(id: usize) -> u32 {
    locked(|chain| {
        let Some(i) = chain
            .entries
            .iter()
            .position(|v| v.is_some_and(|(k, _)| k == id))
        else {
            return 0;
        };
        chain.entries.copy_within(i + 1.., i);
        chain.entries[LIMIT - 1] = None;
        1
    })
}
pub(super) unsafe fn dispatch(p: &mut ExceptionPointers) -> bool {
    let entries = locked(|chain| chain.entries);
    for (id, callback) in entries.into_iter().flatten() {
        if locked(|chain| chain.entries.iter().flatten().any(|e| e.0 == id))
            && unsafe { callback(p) } == -1
        {
            return true;
        }
    }
    false
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DebugBreak() {
    unsafe { core::arch::asm!("int3", options(nostack)) }
}
