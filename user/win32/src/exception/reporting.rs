//! Per-process runtime exception module registrations. The local crash
//! reporter can describe pending registrations. There is no out-of-process
//! WER service, so never load third-party handlers in a faulting process.
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive};
use core::ffi::c_void;
use deados_bindings::SrwLock;
#[derive(Clone, Copy, PartialEq)]
struct Module {
    path: [u16; 260],
    context: usize,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut MODULES: [Option<Module>; 16] = [None; 16];
unsafe fn update(name: *const u16, context: *mut c_void, add: bool) -> i32 {
    const INVALID: i32 = 0x80070057u32 as i32;
    const FULL: i32 = 0x8007007au32 as i32;
    // Windows 26100 reports HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
    // for a missing (path, context), even with a matching path.
    const MISSING: i32 = 0x80070002u32 as i32;
    if name.is_null() {
        return INVALID;
    }
    let mut entry = Module {
        path: [0; 260],
        context: context as usize,
    };
    for (i, c) in entry.path.iter_mut().enumerate() {
        *c = unsafe { *name.add(i) };
        if *c == 0 {
            break;
        }
    }
    if entry.path[0] == 0 || entry.path[259] != 0 {
        return INVALID;
    }
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let entries = &mut *(&raw mut MODULES);
        let result = if let Some(index) = entries.iter().position(|v| *v == Some(entry)) {
            if !add {
                entries.copy_within(index + 1.., index);
                entries[15] = None;
            }
            0
        } else if !add {
            MISSING
        } else if let Some(slot) = entries.iter_mut().find(|e| e.is_none()) {
            *slot = Some(entry);
            0
        } else {
            FULL
        };
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WerRegisterRuntimeExceptionModule(
    path: *const u16,
    context: *mut c_void,
) -> i32 {
    unsafe { update(path, context, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WerUnregisterRuntimeExceptionModule(
    path: *const u16,
    context: *mut c_void,
) -> i32 {
    unsafe { update(path, context, false) }
}
pub(super) fn report() {
    // The fault could have interrupted registration. Never wait here.
    for i in 0..16 {
        let entry = unsafe {
            if crate::synchronization::TryAcquireSRWLockExclusive(&raw mut LOCK) == 0 {
                return;
            }
            let entry = MODULES[i];
            ReleaseSRWLockExclusive(&raw mut LOCK);
            entry
        };
        let Some(module) = entry else { return };
        let end = module.path.iter().position(|v| *v == 0).unwrap();
        let base = module.path[..end]
            .iter()
            .rposition(|v| matches!(v, 92 | 47))
            .map_or(0, |i| i + 1);
        unsafe {
            crate::OutputDebugStringA(
                c"Runtime exception module unavailable to local reporter"
                    .as_ptr()
                    .cast(),
            );
            crate::OutputDebugStringW(module.path.as_ptr().add(base));
        }
    }
}
