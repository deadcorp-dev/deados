//! Exercise streaming CNG hashes across provider close and buffer errors.
use super::{H, record};
use core::ptr::{null, null_mut};
#[link(name = "bcrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        out: *mut H,
        name: *const u16,
        implementation: *const u16,
        flags: u32,
    ) -> u32;
    fn BCryptCloseAlgorithmProvider(algorithm: H, flags: u32) -> u32;
    fn BCryptGetProperty(
        h: H,
        key: *const u16,
        out: *mut u8,
        len: u32,
        size: *mut u32,
        flags: u32,
    ) -> u32;
    fn BCryptCreateHash(
        h: H,
        out: *mut H,
        obj: *mut u8,
        n: u32,
        key: *const u8,
        k: u32,
        flags: u32,
    ) -> u32;
    fn BCryptHashData(h: H, p: *const u8, n: u32, flags: u32) -> u32;
    fn BCryptFinishHash(h: H, p: *mut u8, n: u32, flags: u32) -> u32;
    fn BCryptDestroyHash(h: H) -> u32;
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    let mut check = |label, ok: bool| {
        record(label, ok as u32);
        failures += u32::from(!ok);
    };
    unsafe {
        let (mut h, mut digest) = (0, 0);
        let algorithm = [83u16, 72, 65, 50, 53, 54, 0];
        let mut key = [0u16; 18];
        for (u, c) in key.iter_mut().zip("HashDigestLength".encode_utf16()) {
            *u = c
        }
        check(
            "sha256.open",
            BCryptOpenAlgorithmProvider(&mut h, algorithm.as_ptr(), null(), 0) == 0 && h != 0,
        );
        let mut len = 0u32;
        let mut size = 0;
        check(
            "sha256.length",
            BCryptGetProperty(h, key.as_ptr(), (&raw mut len).cast(), 4, &mut size, 0) == 0
                && len == 32
                && size == 4,
        );
        check(
            "sha256.create",
            BCryptCreateHash(h, &mut digest, null_mut(), 0, null(), 0, 0) == 0 && digest != 0,
        );
        check("sha256.close", BCryptCloseAlgorithmProvider(h, 0) == 0);
        check(
            "sha256.update",
            BCryptHashData(digest, b"a".as_ptr(), 1, 0) == 0
                && BCryptHashData(digest, b"bc".as_ptr(), 2, 0) == 0,
        );
        let mut out = [0u8; 32];
        check(
            "sha256.short",
            BCryptFinishHash(digest, out.as_mut_ptr(), 31, 0) != 0,
        );
        check(
            "sha256.finish",
            BCryptFinishHash(digest, out.as_mut_ptr(), 32, 0) == 0
                && out
                    == [
                        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde,
                        0x5d, 0xae, 0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c,
                        0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
                    ],
        );
        check("sha256.destroy", BCryptDestroyHash(digest) == 0);
    }
    failures
}
