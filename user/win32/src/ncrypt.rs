//! No persisted key storage providers are installed. Never issue a key or
//! provider handle, export key material, or report a signature.
use core::ffi::c_void;
const NOT_SUPPORTED: u32 = 0x80090029;
const INVALID_HANDLE: u32 = 0x80090026;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptOpenStorageProvider(
    provider: *mut usize,
    _name: *const u16,
    _flags: u32,
) -> u32 {
    if provider.is_null() {
        return 0x80090027;
    }
    unsafe { provider.write(0) }
    NOT_SUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptCreatePersistedKey(
    _provider: usize,
    _key: *mut usize,
    _algorithm: *const u16,
    _name: *const u16,
    _spec: u32,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptExportKey(
    _key: usize,
    _export: usize,
    _kind: *const u16,
    _params: *mut c_void,
    _out: *mut u8,
    _size: u32,
    _written: *mut u32,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptFinalizeKey(_key: usize, _flags: u32) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptFreeObject(_object: usize) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptGetProperty(
    _object: usize,
    _name: *const u16,
    _out: *mut u8,
    _size: u32,
    _written: *mut u32,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptImportKey(
    _provider: usize,
    _import: usize,
    _kind: *const u16,
    _params: *mut c_void,
    _key: *mut usize,
    _data: *mut u8,
    _size: u32,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptIsAlgSupported(
    _provider: usize,
    _algorithm: *const u16,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptSignHash(
    _key: usize,
    _padding: *mut c_void,
    _hash: *mut u8,
    _len: u32,
    _signature: *mut u8,
    _cap: u32,
    _written: *mut u32,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptSetProperty(
    _object: usize,
    _name: *const u16,
    _input: *const u8,
    _size: u32,
    _flags: u32,
) -> u32 {
    INVALID_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NCryptDeleteKey(_key: usize, _flags: u32) -> u32 {
    INVALID_HANDLE
}
