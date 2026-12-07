//! ntdll.dll.
use core::ffi::c_void;

use crate::OsVersionInfo;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RtlRestoreContext(
        context: *mut crate::Context,
        record: *mut crate::ExceptionRecord,
    ) -> !;
    pub fn RtlUnwindEx(
        target_frame: *mut core::ffi::c_void,
        target_ip: *mut core::ffi::c_void,
        record: *mut crate::ExceptionRecord,
        return_value: *mut core::ffi::c_void,
        context: *mut crate::Context,
        history: *mut core::ffi::c_void,
    ) -> !;
    pub fn RtlCaptureContext(context: *mut crate::Context);
    pub fn RtlLookupFunctionEntry(
        pc: u64,
        image_base: *mut u64,
        history: *mut core::ffi::c_void,
    ) -> *mut crate::RuntimeFunction;
    pub fn RtlVirtualUnwind(
        handler_type: u32,
        image_base: u64,
        pc: u64,
        function: *const crate::RuntimeFunction,
        context: *mut crate::Context,
        handler_data: *mut *mut core::ffi::c_void,
        establisher: *mut u64,
        pointers: *mut crate::NonvolatileContextPointers,
    ) -> *mut core::ffi::c_void;
    pub fn RtlGetVersion(information: *mut OsVersionInfo) -> i32;
    pub fn RtlAdjustPrivilege(privilege: u32, enable: u8, thread: u8, previous: *mut u8) -> i32;
    pub fn NtShutdownSystem(action: u32) -> i32;
}

/// SE_SHUTDOWN_PRIVILEGE, and NtShutdownSystem's SHUTDOWN_ACTION values.
pub const SE_SHUTDOWN_PRIVILEGE: u32 = 19;
pub const SHUTDOWN_REBOOT: u32 = 1;
pub const SHUTDOWN_POWER_OFF: u32 = 2;

// Code generation calls these for buffer zeroing and copies, and there is no
// CRT. Declaring them here imports them from ntdll for every program.
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "C" {
    pub fn memset(destination: *mut c_void, value: i32, count: usize) -> *mut c_void;
    pub fn memcpy(destination: *mut c_void, source: *const c_void, count: usize) -> *mut c_void;
    pub fn memmove(destination: *mut c_void, source: *const c_void, count: usize) -> *mut c_void;
    pub fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32;
    pub fn wcslen(input: *const u16) -> usize;
}
