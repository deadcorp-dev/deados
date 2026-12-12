//! Certificate store records from wincrypt.h.
use crate::FileTime;
use core::{ffi::c_void, mem::offset_of};

#[repr(C)]
pub struct Blob {
    pub len: u32,
    pub data: *mut u8,
}
#[repr(C)]
pub struct BitBlob {
    pub len: u32,
    pub data: *mut u8,
    pub unused: u32,
}
#[repr(C)]
pub struct Algorithm {
    pub oid: *mut u8,
    pub params: Blob,
}
#[repr(C)]
pub struct PublicKeyInfo {
    pub algorithm: Algorithm,
    pub key: BitBlob,
}
#[repr(C)]
pub struct CertInfo {
    pub version: u32,
    pub serial: Blob,
    pub signature: Algorithm,
    pub issuer: Blob,
    pub before: FileTime,
    pub after: FileTime,
    pub subject: Blob,
    pub public_key: PublicKeyInfo,
    pub issuer_id: BitBlob,
    pub subject_id: BitBlob,
    pub count: u32,
    pub extensions: *mut c_void,
}
#[repr(C)]
pub struct CertContext {
    pub encoding: u32,
    pub encoded: *mut u8,
    pub len: u32,
    pub info: *mut CertInfo,
    pub store: *mut c_void,
}
const _: () = {
    let wide = usize::BITS == 64;
    assert!(size_of::<CertContext>() == if wide { 40 } else { 20 });
    assert!(offset_of!(CertContext, info) == if wide { 24 } else { 12 });
    assert!(size_of::<CertInfo>() == if wide { 208 } else { 112 });
    assert!(offset_of!(CertInfo, public_key) == if wide { 96 } else { 56 });
};
pub type Context = *const CertContext;
pub type Store = *mut c_void;

#[cfg_attr(
    target_arch = "x86",
    link(name = "crypt32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "crypt32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn CertOpenStore(
        provider: *const u8,
        _encoding: u32,
        crypt: usize,
        flags: u32,
        param: *const c_void,
    ) -> Store;
    pub fn CertCloseStore(store: Store, flags: u32) -> i32;
    pub fn CertAddEncodedCertificateToStore(
        store: Store,
        encoding: u32,
        bytes: *const u8,
        len: u32,
        disposition: u32,
        out: *mut Context,
    ) -> i32;
    pub fn CertDuplicateCertificateContext(ctx: Context) -> Context;
    pub fn CertFreeCertificateContext(ctx: Context) -> i32;
    pub fn CertEnumCertificatesInStore(store: Store, prev: Context) -> Context;
    pub fn CertFindCertificateInStore(
        store: Store,
        _encoding: u32,
        flags: u32,
        kind: u32,
        param: *const c_void,
        prev: Context,
    ) -> Context;
    pub fn CertGetCertificateContextProperty(
        ctx: Context,
        id: u32,
        data: *mut c_void,
        len: *mut u32,
    ) -> i32;
}
