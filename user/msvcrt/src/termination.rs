//! Legacy CRT callback ownership and the distinction between full, quick and
//! loader-driven cleanup. This selected CRT has no exported buffered streams
//! or TLS destructors; future owners must join this cleanup sequence.
use alloc::vec::Vec;
use core::ptr;
type AtExit = unsafe extern "C" fn();
type OnExit = unsafe extern "C" fn() -> i32;
enum Callback {
    Void(AtExit),
    Int(OnExit),
}
static mut CALLBACKS: Vec<Callback> = Vec::new();
static mut CLEANUP_REQUESTED: bool = false;

unsafe fn register(callback: Callback) -> Result<(), ()> {
    let callbacks = unsafe { (&raw mut CALLBACKS).as_mut().unwrap() };
    if callbacks.try_reserve(1).is_err() {
        unsafe {
            super::_errno().write(12);
        }
        return Err(());
    }
    callbacks.push(callback);
    Ok(())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn atexit(callback: Option<AtExit>) -> i32 {
    let Some(callback) = callback else {
        unsafe {
            super::_errno().write(22);
        }
        return -1;
    };
    if unsafe { register(Callback::Void(callback)) }.is_ok() {
        0
    } else {
        -1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _onexit(callback: Option<OnExit>) -> Option<OnExit> {
    let Some(callback) = callback else {
        unsafe {
            super::_errno().write(22);
        }
        return None;
    };
    unsafe { register(Callback::Int(callback)) }
        .ok()
        .map(|()| callback)
}
unsafe fn run() {
    loop {
        // Release the queue's loan before the callback: it may register another
        // function, which is then processed before older remaining functions.
        let callback = unsafe { (&raw mut CALLBACKS).as_mut().unwrap().pop() };
        match callback {
            Some(Callback::Void(callback)) => unsafe {
                callback();
            },
            Some(Callback::Int(callback)) => unsafe {
                callback();
            },
            None => return,
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _cexit() {
    unsafe {
        CLEANUP_REQUESTED = true;
        run();
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _c_exit() {
    // Returning quick cleanup preserves registrations for a subsequent full
    // exit, but suppresses implicit cleanup on later DLL detach. Native legacy
    // traces distinguish this from doing nothing or discarding the queue.
    unsafe {
        CLEANUP_REQUESTED = true;
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn exit(code: i32) -> ! {
    unsafe {
        _cexit();
        crate::ExitProcess(code as u32)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _exit(code: i32) -> ! {
    unsafe {
        _c_exit();
        crate::ExitProcess(code as u32)
    }
}
pub(super) unsafe fn detach() {
    unsafe {
        if !CLEANUP_REQUESTED {
            run();
        }
        drop(ptr::replace(&raw mut CALLBACKS, Vec::new()));
    }
}
