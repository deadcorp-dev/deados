//! ntdll.dll.
use core::ffi::c_void;

use crate::OsVersionInfo;

pub const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
/// AMD64 SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION, published in winternl.h.
/// Reserved members and tail padding are not interpreted by callers.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessorPerformanceInformation {
    pub idle_time: i64,
    pub kernel_time: i64,
    pub user_time: i64,
    pub reserved1: [i64; 2],
    pub reserved2: u32,
    pub padding: u32,
}
const _: () = {
    assert!(core::mem::size_of::<ProcessorPerformanceInformation>() == 48);
    assert!(core::mem::offset_of!(ProcessorPerformanceInformation, kernel_time) == 8);
    assert!(core::mem::offset_of!(ProcessorPerformanceInformation, reserved2) == 40);
};

/// Native x64 UNICODE_STRING and OBJECT_ATTRIBUTES.
#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub padding: u32,
    pub buffer: *const u16,
}
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub padding: u32,
    pub root_directory: crate::Handle,
    pub object_name: *const UnicodeString,
    pub attributes: u32,
    pub padding2: u32,
    pub security_descriptor: *const c_void,
    pub security_quality_of_service: *const c_void,
}
const _: () = {
    assert!(core::mem::size_of::<UnicodeString>() == 16);
    assert!(core::mem::offset_of!(UnicodeString, buffer) == 8);
    assert!(core::mem::size_of::<ObjectAttributes>() == 48);
    assert!(core::mem::offset_of!(ObjectAttributes, object_name) == 16);
    assert!(core::mem::offset_of!(ObjectAttributes, security_descriptor) == 32);
};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtCreateSection(
        section: *mut crate::Handle,
        desired_access: u32,
        attributes: *const ObjectAttributes,
        maximum_size: *const i64,
        protection: u32,
        allocation: u32,
        file: crate::Handle,
    ) -> i32;
    pub fn NtOpenSection(
        section: *mut crate::Handle,
        desired_access: u32,
        attributes: *const ObjectAttributes,
    ) -> i32;
    pub fn NtMapViewOfSection(
        section: crate::Handle,
        process: crate::Handle,
        base: *mut *mut c_void,
        zero_bits: usize,
        commit_size: usize,
        offset: *mut i64,
        view_size: *mut usize,
        inherit: u32,
        allocation: u32,
        protection: u32,
    ) -> i32;
    pub fn NtUnmapViewOfSection(process: crate::Handle, base: *const c_void) -> i32;
    pub fn NtProtectVirtualMemory(
        process: crate::Handle,
        base: *mut *mut c_void,
        length: *mut usize,
        protection: u32,
        old: *mut u32,
    ) -> i32;
    pub fn NtQueryVirtualMemory(
        process: crate::Handle,
        base: *const c_void,
        class: u32,
        information: *mut c_void,
        length: usize,
        returned: *mut usize,
    ) -> i32;
    pub fn NtQuerySystemInformation(
        class: u32,
        information: *mut c_void,
        length: u32,
        return_length: *mut u32,
    ) -> i32;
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
