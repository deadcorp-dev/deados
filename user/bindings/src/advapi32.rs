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
    pub fn GetUserNameA(name: *mut u8, count: *mut u32) -> i32;
    pub fn GetUserNameW(name: *mut u16, count: *mut u32) -> i32;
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
    pub fn CryptAcquireContextW(
        result: *mut usize,
        container: *const u16,
        provider: *const u16,
        kind: u32,
        flags: u32,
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
    pub fn CryptEnumProvidersW(
        index: u32,
        reserved: *mut u32,
        flags: u32,
        kind: *mut u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
    pub fn CryptGetProvParam(
        provider: usize,
        param: u32,
        data: *mut u8,
        len: *mut u32,
        flags: u32,
    ) -> i32;
    pub fn CryptGetUserKey(provider: usize, spec: u32, key: *mut usize) -> i32;
    pub fn CryptCreateHash(
        provider: usize,
        algorithm: u32,
        key: usize,
        flags: u32,
        out: *mut usize,
    ) -> i32;
    pub fn CryptHashData(hash: usize, bytes: *const u8, len: u32, flags: u32) -> i32;
    pub fn CryptGetHashParam(
        hash: usize,
        param: u32,
        data: *mut u8,
        len: *mut u32,
        flags: u32,
    ) -> i32;
    pub fn CryptSetHashParam(hash: usize, param: u32, data: *const u8, flags: u32) -> i32;
    pub fn CryptSignHashW(
        hash: usize,
        spec: u32,
        description: *const u16,
        flags: u32,
        _signature: *mut u8,
        size: *mut u32,
    ) -> i32;
    pub fn CryptDestroyHash(hash: usize) -> i32;
    pub fn CryptImportKey(
        provider: usize,
        bytes: *const u8,
        len: u32,
        public: usize,
        flags: u32,
        out: *mut usize,
    ) -> i32;
    pub fn CryptExportKey(
        key: usize,
        export: usize,
        kind: u32,
        flags: u32,
        data: *mut u8,
        len: *mut u32,
    ) -> i32;
    pub fn CryptDecrypt(
        key: usize,
        hash: usize,
        last: i32,
        flags: u32,
        data: *mut u8,
        len: *mut u32,
    ) -> i32;
    pub fn CryptDestroyKey(key: usize) -> i32;
    pub fn RegisterEventSourceW(server: *const u16, name: *const u16) -> *mut c_void;
    pub fn DeregisterEventSource(source: *mut c_void) -> i32;
    pub fn ReportEventW(
        source: *mut c_void,
        kind: u16,
        category: u16,
        id: u32,
        sid: *mut c_void,
        count: u16,
        size: u32,
        strings: *const *const u16,
        _data: *mut c_void,
    ) -> i32;
}
