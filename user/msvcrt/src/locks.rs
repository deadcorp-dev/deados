//! CRT lock numbers select process-local recursive critical sections.
use core::mem::MaybeUninit;
use deados_bindings::*;
const COUNT: usize = 64;
static mut LOCKS: [MaybeUninit<CriticalSection>; COUNT] = [const { MaybeUninit::uninit() }; COUNT];
fn slot(n: usize) -> *mut CriticalSection {
    (&raw mut LOCKS).cast::<CriticalSection>().wrapping_add(n)
}
pub(super) unsafe fn attach() {
    for i in 0..COUNT {
        unsafe { InitializeCriticalSection(slot(i)) }
    }
}
pub(super) unsafe fn detach() {
    for i in 0..COUNT {
        unsafe { DeleteCriticalSection(slot(i)) }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _lock(n: i32) {
    if (n as usize) < COUNT {
        unsafe { EnterCriticalSection(slot(n as usize)) }
    } else {
        crate::stdlib::errno(22)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _unlock(n: i32) {
    if (n as usize) < COUNT {
        unsafe { LeaveCriticalSection(slot(n as usize)) }
    } else {
        crate::stdlib::errno(22)
    }
}
