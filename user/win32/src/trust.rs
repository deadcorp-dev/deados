//! No native chain policy or catalog trust provider. Lab images may
//! include a short-lived Windows verification cache for a single policy.
#[cfg(feature = "authenticode-lab")]
mod cache;
use crate::{Handle, SetLastError};
use core::{ffi::c_void, ptr};

fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WinVerifyTrust(
    _window: Handle,
    _action: *const c_void,
    _data: *mut c_void,
) -> i32 {
    #[cfg(feature = "authenticode-lab")]
    {
        match unsafe { cache::check(_action, _data) } {
            Ok(()) => 0,
            Err(status) => status as i32,
        }
    }
    #[cfg(not(feature = "authenticode-lab"))]
    {
        0x800b0001u32 as i32 // TRUST_E_PROVIDER_UNKNOWN
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertVerifyCertificateChainPolicy(
    _policy: *const u8,
    _chain: *const c_void,
    _params: *const c_void,
    _status: *mut c_void,
) -> i32 {
    fail(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATAdminAcquireContext2(
    out: *mut Handle,
    _subsystem: *const c_void,
    _algorithm: *const u16,
    _policy: *const c_void,
    flags: u32,
) -> i32 {
    if out.is_null() || flags != 0 {
        return fail(87);
    }
    unsafe {
        out.write(0);
    }
    fail(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATAdminCalcHashFromFileHandle2(
    _: Handle,
    _file: Handle,
    _size: *mut u32,
    _hash: *mut u8,
    _flags: u32,
) -> i32 {
    fail(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATAdminEnumCatalogFromHash(
    _: Handle,
    _hash: *const u8,
    _size: u32,
    _flags: u32,
    _previous: *mut Handle,
) -> Handle {
    fail(6);
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATAdminReleaseCatalogContext(
    _: Handle,
    _catalog: Handle,
    _flags: u32,
) -> i32 {
    fail(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATCatalogInfoFromContext(
    _: Handle,
    _info: *mut c_void,
    _flags: u32,
) -> i32 {
    fail(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATAdminReleaseContext(_: Handle, _flags: u32) -> i32 {
    fail(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WTHelperGetProvCertFromChain(
    _signer: *mut c_void,
    _index: u32,
) -> *mut c_void {
    ptr::null_mut()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WTHelperGetProvSignerFromChain(
    _data: *mut c_void,
    _index: u32,
    _counter: i32,
    _counter_index: u32,
) -> *mut c_void {
    ptr::null_mut()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WTHelperProvDataFromStateData(_state: Handle) -> *mut c_void {
    ptr::null_mut()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATAdminAcquireContext(
    out: *mut Handle,
    subsystem: *const c_void,
    flags: u32,
) -> i32 {
    unsafe { CryptCATAdminAcquireContext2(out, subsystem, ptr::null(), ptr::null(), flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCATAdminCalcHashFromFileHandle(
    file: Handle,
    size: *mut u32,
    _out: *mut u8,
    flags: u32,
) -> i32 {
    if size.is_null() || flags != 0 {
        return fail(87);
    }
    if file == 0 || file == usize::MAX {
        return fail(6);
    }
    fail(50)
}
