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

/// UNICODE_STRING and OBJECT_ATTRIBUTES in the caller's pointer width.
#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *const u16,
}
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root_directory: crate::Handle,
    pub object_name: *const UnicodeString,
    pub attributes: u32,
    pub security_descriptor: *const c_void,
    pub security_quality_of_service: *const c_void,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(core::mem::size_of::<UnicodeString>() == 16);
    assert!(core::mem::offset_of!(UnicodeString, buffer) == 8);
    assert!(core::mem::size_of::<ObjectAttributes>() == 48);
    assert!(core::mem::offset_of!(ObjectAttributes, object_name) == 16);
    assert!(core::mem::offset_of!(ObjectAttributes, security_descriptor) == 32);
};
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::size_of::<UnicodeString>() == 8);
    assert!(core::mem::offset_of!(UnicodeString, buffer) == 4);
    assert!(core::mem::size_of::<ObjectAttributes>() == 24);
    assert!(core::mem::offset_of!(ObjectAttributes, object_name) == 8);
    assert!(core::mem::offset_of!(ObjectAttributes, security_descriptor) == 16);
};

/// IO_STATUS_BLOCK (status/pointer union, then Information) and
/// FILE_STANDARD_INFORMATION.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IoStatusBlock {
    pub status: i32,
    pub information: usize,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileStandardInformation {
    pub allocation_size: i64,
    pub end_of_file: i64,
    pub number_of_links: u32,
    pub delete_pending: u8,
    pub directory: u8,
    pub padding: [u8; 2],
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    core::mem::size_of::<IoStatusBlock>() == 8 && core::mem::offset_of!(IoStatusBlock, information) == 4
);
const _: () = {
    #[cfg(target_pointer_width = "64")]
    assert!(core::mem::size_of::<IoStatusBlock>() == 16);
    #[cfg(target_pointer_width = "64")]
    assert!(core::mem::offset_of!(IoStatusBlock, information) == 8);
    assert!(core::mem::size_of::<FileStandardInformation>() == 24);
    assert!(core::mem::offset_of!(FileStandardInformation, number_of_links) == 16);
    assert!(core::mem::offset_of!(FileStandardInformation, directory) == 21);
};

/// Native AMD64 section query classes (NtQuerySection).
pub const SECTION_BASIC_INFORMATION_CLASS: u32 = 0;
pub const SECTION_IMAGE_INFORMATION_CLASS: u32 = 1;
pub const SECTION_RELOCATION_INFORMATION_CLASS: u32 = 2;
pub const SECTION_ORIGINAL_BASE_INFORMATION_CLASS: u32 = 3;

/// SECTION_BASIC_INFORMATION. The ABI padding is not a returned field.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct SectionBasicInformation {
    pub base_address: u64,
    pub allocation_attributes: u32,
    pub padding: u32,
    pub maximum_size: i64,
}

/// SECTION_IMAGE_INFORMATION, x64 Windows NT 10 (build 26100 symbols).
/// The flag byte contains the native image-information bit fields.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct SectionImageInformation {
    pub transfer_address: u64,
    pub zero_bits: u32,
    pub padding: u32,
    pub maximum_stack_size: u64,
    pub committed_stack_size: u64,
    pub subsystem_type: u32,
    pub subsystem_minor_version: u16,
    pub subsystem_major_version: u16,
    pub os_major_version: u16,
    pub os_minor_version: u16,
    pub image_characteristics: u16,
    pub dll_characteristics: u16,
    pub machine: u16,
    pub image_contains_code: u8,
    pub image_flags: u8,
    pub loader_flags: u32,
    pub image_file_size: u32,
    pub checksum: u32,
}
const _: () = {
    assert!(core::mem::size_of::<SectionBasicInformation>() == 24);
    assert!(core::mem::align_of::<SectionBasicInformation>() == 8);
    assert!(core::mem::offset_of!(SectionBasicInformation, allocation_attributes) == 8);
    assert!(core::mem::offset_of!(SectionBasicInformation, maximum_size) == 16);
    assert!(core::mem::size_of::<SectionImageInformation>() == 64);
    assert!(core::mem::align_of::<SectionImageInformation>() == 8);
    assert!(core::mem::offset_of!(SectionImageInformation, maximum_stack_size) == 16);
    assert!(core::mem::offset_of!(SectionImageInformation, committed_stack_size) == 24);
    assert!(core::mem::offset_of!(SectionImageInformation, subsystem_type) == 32);
    assert!(core::mem::offset_of!(SectionImageInformation, subsystem_minor_version) == 36);
    assert!(core::mem::offset_of!(SectionImageInformation, os_major_version) == 40);
    assert!(core::mem::offset_of!(SectionImageInformation, image_characteristics) == 44);
    assert!(core::mem::offset_of!(SectionImageInformation, machine) == 48);
    assert!(core::mem::offset_of!(SectionImageInformation, image_flags) == 51);
    assert!(core::mem::offset_of!(SectionImageInformation, loader_flags) == 52);
    assert!(core::mem::offset_of!(SectionImageInformation, image_file_size) == 56);
    assert!(core::mem::offset_of!(SectionImageInformation, checksum) == 60);
};

#[cfg_attr(target_arch = "x86", link(name = "ntdll", kind = "raw-dylib", import_name_type = "undecorated"))]
#[cfg_attr(not(target_arch = "x86"), link(name = "ntdll", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn NtSetInformationFile(
        file: crate::Handle,
        io: *mut IoStatusBlock,
        input: *const c_void,
        length: u32,
        class: u32,
    ) -> i32;
    pub fn NtQueryInformationFile(
        file: crate::Handle,
        io: *mut IoStatusBlock,
        output: *mut c_void,
        length: u32,
        class: u32,
    ) -> i32;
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
    pub fn NtQuerySection(
        section: crate::Handle,
        class: u32,
        information: *mut c_void,
        length: usize,
        returned: *mut usize,
    ) -> i32;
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
    pub fn NtContinue(context: *mut crate::Context, alert: u8) -> i32;
    pub fn NtRaiseException(
        record: *mut crate::ExceptionRecord,
        context: *mut crate::Context,
        first_chance: u8,
    ) -> i32;
    pub fn RtlRestoreContext(
        context: *mut crate::Context,
        record: *mut crate::ExceptionRecord,
    ) -> !;
    #[cfg(target_arch = "x86_64")]
    pub fn RtlUnwindEx(
        target_frame: *mut core::ffi::c_void,
        target_ip: *mut core::ffi::c_void,
        record: *mut crate::ExceptionRecord,
        return_value: *mut core::ffi::c_void,
        context: *mut crate::Context,
        history: *mut core::ffi::c_void,
    ) -> !;
    pub fn RtlCaptureContext(context: *mut crate::Context);
    #[cfg(target_arch = "x86_64")]
    pub fn RtlLookupFunctionEntry(
        pc: u64,
        image_base: *mut u64,
        history: *mut core::ffi::c_void,
    ) -> *mut crate::RuntimeFunction;
    #[cfg(target_arch = "x86_64")]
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
    pub fn RtlVerifyVersionInfo(
        information: *const crate::OsVersionInfoEx,
        type_mask: u32,
        condition_mask: u64,
    ) -> i32;
    pub fn RtlAdjustPrivilege(privilege: u32, enable: u8, thread: u8, previous: *mut u8) -> i32;
    pub fn NtShutdownSystem(action: u32) -> i32;
}

/// SE_SHUTDOWN_PRIVILEGE, and NtShutdownSystem's SHUTDOWN_ACTION values.
pub const SE_SHUTDOWN_PRIVILEGE: u32 = 19;
pub const SHUTDOWN_REBOOT: u32 = 1;
pub const SHUTDOWN_POWER_OFF: u32 = 2;

// Code generation calls these for buffer zeroing and copies, and there is no
// CRT. Declaring them here imports them from ntdll for every program.
#[cfg_attr(target_arch = "x86", link(name = "ntdll", kind = "raw-dylib", import_name_type = "undecorated"))]
#[cfg_attr(not(target_arch = "x86"), link(name = "ntdll", kind = "raw-dylib"))]
unsafe extern "C" {
    pub fn memset(destination: *mut c_void, value: i32, count: usize) -> *mut c_void;
    pub fn memcpy(destination: *mut c_void, source: *const c_void, count: usize) -> *mut c_void;
    pub fn memmove(destination: *mut c_void, source: *const c_void, count: usize) -> *mut c_void;
    pub fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32;
    pub fn wcslen(input: *const u16) -> usize;
}
