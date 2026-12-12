//! Registry and cryptographic provider declarations from winreg.h and wincrypt.h.
use crate::Handle;
use core::ffi::c_void;

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "advapi32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "advapi32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn RegCloseKey(key: Handle) -> i32;
    pub fn RegCreateKeyW(root: Handle, name: *const u16, result: *mut Handle) -> i32;
    pub fn RegCreateKeyExW(
        root: Handle,
        name: *const u16,
        reserved: u32,
        class: *mut u16,
        options: u32,
        access: u32,
        security: *const c_void,
        result: *mut Handle,
        disposition: *mut u32,
    ) -> i32;
    pub fn RegDeleteKeyW(root: Handle, name: *const u16) -> i32;
    pub fn RegDeleteValueW(key: Handle, name: *const u16) -> i32;
    pub fn RegEnumKeyW(key: Handle, index: u32, name: *mut u16, capacity: u32) -> i32;
    pub fn RegOpenKeyW(root: Handle, name: *const u16, result: *mut Handle) -> i32;
    pub fn RegQueryValueExW(
        key: Handle,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> i32;
    pub fn RegSetValueExW(
        key: Handle,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> i32;
    pub fn RegOpenKeyA(root: Handle, name: *const u8, result: *mut Handle) -> i32;
    pub fn RegOpenKeyExW(
        root: Handle,
        name: *const u16,
        options: u32,
        access: u32,
        result: *mut Handle,
    ) -> i32;
    pub fn CryptAcquireContextA(
        result: *mut usize,
        container: *const u8,
        provider: *const u8,
        kind: u32,
        flags: u32,
    ) -> i32;
    pub fn CryptReleaseContext(provider: usize, flags: u32) -> i32;
    pub fn CryptGenRandom(provider: usize, size: u32, bytes: *mut u8) -> i32;
}
