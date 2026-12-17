//! Selected legacy CRT signal/filter contracts. The current OS admits one
//! user thread per process; no asynchronous console/CPU dispatch is implied.
use core::{
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};
use deados_bindings::ExceptionPointers;

// Public Windows status -> signal mappings; independently observed legacy
// behavior retains actions per exception, rather than one action per signal.
const CODES: [u32; 10] = [
    0xc0000005, 0xc000001d, 0xc0000096, 0xc000008d, 0xc000008e, 0xc000008f, 0xc0000090, 0xc0000091,
    0xc0000092, 0xc0000093,
];
const SUBCODES: [i32; 7] = [0x82, 0x83, 0x86, 0x81, 0x84, 0x8a, 0x85];
static ACTIONS: [AtomicUsize; 10] = [const { AtomicUsize::new(0) }; 10];
static INTERRUPT: AtomicUsize = AtomicUsize::new(0);
static ABORT: AtomicUsize = AtomicUsize::new(0);
static TERMINATE: AtomicUsize = AtomicUsize::new(0);
static BREAK: AtomicUsize = AtomicUsize::new(0);
static mut FPE_CODE: i32 = 0;
static mut EXCEPTION_POINTERS: *mut ExceptionPointers = ptr::null_mut();

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "C" fn __fpecode() -> *mut i32 {
    &raw mut FPE_CODE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "C" fn __pxcptinfoptrs() -> *mut *mut ExceptionPointers {
    &raw mut EXCEPTION_POINTERS
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "C" fn signal(number: i32, action: usize) -> usize {
    let indices = match number {
        11 => Some(0..1),
        4 => Some(1..3),
        8 => Some(3..10),
        _ => None,
    };
    if let Some(indices) = indices {
        let previous = ACTIONS[indices.start].load(Ordering::SeqCst);
        for at in indices {
            ACTIONS[at].store(action, Ordering::SeqCst);
        }
        return previous;
    }
    match number {
        2 => &INTERRUPT,
        6 | 22 => &ABORT,
        15 => &TERMINATE,
        21 => &BREAK,
        // Legacy MSVCRT returns SIG_ERR without changing errno here. The
        // modern UCRT invalid-parameter callback contract is not claimed.
        _ => return usize::MAX,
    }
    .swap(action, Ordering::SeqCst)
}

/// A constructed exception-filter call must provide valid pointer/context
/// records if it selects a registered callback. No CPU exception is raised.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _XcptFilter(code: u32, pointers: *mut ExceptionPointers) -> i32 {
    let Some(at) = CODES.iter().position(|value| *value == code) else {
        return 0;
    };
    let action = ACTIONS[at].load(Ordering::SeqCst);
    match action {
        0 => return 0,
        1 => return -1,
        _ => {}
    }
    let floating = at >= 3;
    if floating {
        for entry in &ACTIONS[3..] {
            entry.store(0, Ordering::SeqCst);
        }
    } else {
        ACTIONS[at].store(0, Ordering::SeqCst);
    }
    unsafe {
        let previous = EXCEPTION_POINTERS;
        EXCEPTION_POINTERS = pointers;
        if floating {
            let old = FPE_CODE;
            FPE_CODE = SUBCODES[at - 3];
            let callback: unsafe extern "C" fn(i32, i32) = core::mem::transmute(action);
            callback(8, FPE_CODE);
            FPE_CODE = old;
        } else {
            let callback: unsafe extern "C" fn(i32) = core::mem::transmute(action);
            callback(if at == 0 { 11 } else { 4 });
        }
        EXCEPTION_POINTERS = previous;
    }
    -1
}

pub unsafe fn abort_signal() {
    let action = ABORT.swap(0, Ordering::SeqCst);
    if action > 1 {
        let callback: unsafe extern "C" fn(i32) = unsafe { core::mem::transmute(action) };
        unsafe { callback(22) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn raise(number: i32) -> i32 {
    let action = signal(number, 0);
    match action {
        usize::MAX => {
            crate::stdlib::errno(22);
            -1
        }
        0 => unsafe { crate::_exit(3) },
        1 => {
            signal(number, 1);
            0
        }
        _ => unsafe {
            let saved = EXCEPTION_POINTERS;
            if matches!(number, 4 | 8 | 11) {
                EXCEPTION_POINTERS = ptr::null_mut()
            }
            if number == 8 {
                let old = FPE_CODE;
                FPE_CODE = 0x8c;
                let callback: unsafe extern "C" fn(i32, i32) = core::mem::transmute(action);
                callback(8, FPE_CODE);
                FPE_CODE = old;
            } else {
                let callback: unsafe extern "C" fn(i32) = core::mem::transmute(action);
                callback(number);
            }
            EXCEPTION_POINTERS = saved;
            0
        },
    }
}
