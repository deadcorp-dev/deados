//! Selected legacy MSVCRT data and constructor contracts. These are real data
//! exports; the loader runs this DLL entry before its clients.
// _initterm/_initterm_e are adapted from Wine 4e9b98f157d13c5a8c86a0eeaf239e1f25553018,
// dlls/msvcrt/data.c, Copyright 2000 Jon Griffiths, LGPL-2.1-or-later.
// GPL-3.0-or-later election under LGPL section 3; see licenses/wine/NOTICE.md.
// Other state and DLL lifecycle integration are DeadOS-owned code.
#![no_std]
#![allow(non_snake_case, non_upper_case_globals)]
extern crate alloc;
extern crate deados_startup;
pub use deados_bindings::{
    ExitProcess, FindClose, FindData as FindDataW, FindFirstFileW, FindNextFileW,
    FreeEnvironmentStringsW, GetCommandLineW, GetEnvironmentStringsW, GetLastError, Handle,
};
mod calendar;
mod format;
mod jump;
mod locale;
mod locks;
mod memory;
mod numeric;
mod paths;
mod policy;
mod seh;
mod signals;
mod stdlib;
mod streams;
mod strings;
pub use memory::*;
pub use policy::{
    __set_app_type, __setusermatherr, _amsg_exit, _set_error_mode, abort, set_terminate, sqrt,
    terminate,
};
pub use seh::__C_specific_handler;
pub use signals::{__fpecode, __pxcptinfoptrs, _XcptFilter, signal};
mod text;
// MSVC's object marker; the kernel initializes the FPU/SSE execution state.
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;
use core::ptr;
mod args;
pub use args::{__wgetmainargs, _errno, _query_new_mode};
mod termination;
pub use termination::{_c_exit, _cexit, _exit, _onexit, atexit, exit};
type Void = unsafe extern "C" fn();
type Int = unsafe extern "C" fn() -> i32;

// Verified against legacy msvcrt.dll in a fresh authored PE. Modern UCRT's
// documented explicit _O_TEXT value is not this raw legacy default.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub static mut _fmode: i32 = 0;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub static mut _commode: i32 = 0;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub static mut _wcmdln: *mut u16 = ptr::null_mut();

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeadosCrtInitialize(
    _module: usize,
    reason: u32,
    _reserved: usize,
) -> i32 {
    unsafe {
        match reason {
            1 => {
                let command = crate::GetCommandLineW();
                if command.is_null() {
                    return 0;
                }
                if args::attach().is_err() {
                    return 0;
                }
                locks::attach();
                calendar::start();
                streams::attach();
                _wcmdln = command.cast_mut();
            }
            0 => {
                termination::detach();
                streams::detach();
                locks::detach();
                args::cleanup();
                _wcmdln = ptr::null_mut();
            }
            _ => {}
        }
    }
    1
}

/// # Safety
/// The caller supplies one valid half-open table of optional constructor
/// pointers. Each non-null function must be callable on this process/thread.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _initterm(mut begin: *const Option<Void>, end: *const Option<Void>) {
    while begin < end {
        unsafe {
            if let Some(callback) = begin.read() {
                callback();
            }
            begin = begin.add(1);
        }
    }
}

/// # Safety
/// Same table contract as _initterm. The first nonzero initializer return is
/// propagated immediately; subsequent entries are not invoked.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _initterm_e(
    mut begin: *const Option<Int>,
    end: *const Option<Int>,
) -> i32 {
    let mut result = 0;
    while result == 0 && begin < end {
        unsafe {
            if let Some(callback) = begin.read() {
                result = callback();
            }
            begin = begin.add(1);
        }
    }
    result
}
