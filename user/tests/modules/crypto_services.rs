#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
use deados_bindings::{advapi32::*, crypt32::*};
unsafe fn provider() {
    unsafe {
        let mut size = 0;
        let mut kind = 0;
        require(
            CryptEnumProvidersW(0, null_mut(), 0, &mut kind, null_mut(), &mut size) != 0
                && size > 2
                && size % 2 == 0,
            1,
        );
        let mut name = [0u16; 256];
        size = 512;
        require(
            CryptEnumProvidersW(0, null_mut(), 0, &mut kind, name.as_mut_ptr(), &mut size) != 0
                && name[0] != 0,
            2,
        );
        let mut p = 0;
        require(
            CryptAcquireContextW(&mut p, null(), null(), 24, 0xf0000000) != 0,
            3,
        );
        size = 4;
        require(
            CryptGetProvParam(p, 16, (&raw mut kind).cast(), &mut size, 0) != 0 && kind == 24,
            4,
        );
        let mut key = 0;
        require(
            CryptGetUserKey(p, 2, &mut key) == 0 && GetLastError() == 0x8009000d,
            5,
        );
        let mut h = 0;
        require(CryptCreateHash(p, 0x800c, 0, 0, &mut h) != 0, 6);
        require(CryptHashData(h, b"abc".as_ptr(), 3, 0) != 0, 7);
        let mut result = [0u8; 32];
        size = 32;
        require(
            CryptGetHashParam(h, 2, result.as_mut_ptr(), &mut size, 0) != 0 && result == SHA,
            8,
        );
        require(CryptDestroyHash(h) != 0, 9);
        require(CryptCreateHash(p, 0x8004, 0, 0, &mut h) != 0, 10);
        require(CryptSetHashParam(h, 2, THUMBPRINT.as_ptr(), 0) != 0, 11);
        require(
            CryptGetHashParam(h, 2, result.as_mut_ptr(), &mut size, 0) != 0
                && result[..20] == THUMBPRINT,
            12,
        );
        require(
            CryptSignHashW(h, 2, null(), 0, null_mut(), &mut size) == 0
                && GetLastError() == 0x80090016,
            13,
        );
        require(CryptDestroyHash(h) != 0, 14);
        // RFC 6229, 128-bit key, first sixteen output bytes.
        let blob = [
            8u8, 2, 0, 0, 1, 104, 0, 0, 16, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14,
            15, 16,
        ];
        require(
            CryptImportKey(p, blob.as_ptr(), 28, 0, 1, &mut key) != 0,
            15,
        );
        size = 32;
        require(
            CryptExportKey(key, 0, 8, 0, result.as_mut_ptr(), &mut size) != 0
                && size == 28
                && result[..28] == blob,
            16,
        );
        let mut cipher = [
            0x9a, 0xc7, 0xcc, 0x9a, 0x60, 0x9d, 0x1e, 0xf7, 0xb2, 0x93, 0x28, 0x99, 0xcd, 0xe4,
            0x1b, 0x97,
        ];
        size = 16;
        require(
            CryptDecrypt(key, 0, 1, 0, cipher.as_mut_ptr(), &mut size) != 0
                && size == 16
                && cipher == [0; 16],
            17,
        );
        require(
            CryptDestroyKey(key) != 0 && CryptReleaseContext(p, 0) != 0,
            18,
        );
        require(CryptDestroyKey(0) == 0 && GetLastError() == 87, 19);
    }
}
unsafe fn cert() {
    unsafe {
        let store = CertOpenStore(2 as _, 0, 0, 0, null());
        require(!store.is_null(), 20);
        require(
            CertEnumCertificatesInStore(store, null()).is_null() && GetLastError() == 0x80092004,
            21,
        );
        require(
            CertAddEncodedCertificateToStore(store, 1, DER.as_ptr(), 4, 4, null_mut()) == 0,
            22,
        );
        require(
            CertAddEncodedCertificateToStore(
                store,
                1,
                DER.as_ptr(),
                DER.len() as u32,
                4,
                null_mut(),
            ) != 0,
            23,
        );
        let ctx = CertEnumCertificatesInStore(store, null());
        require(
            !ctx.is_null() && (*ctx).len as usize == DER.len() && (*ctx).store == store,
            24,
        );
        let info = &*(*ctx).info;
        require(
            info.version == 2
                && info.serial.len == 1
                && *info.serial.data == 42
                && info.public_key.key.len == 65,
            25,
        );
        let held = CertDuplicateCertificateContext(ctx);
        require(
            held == ctx
                && CertEnumCertificatesInStore(store, ctx).is_null()
                && GetLastError() == 0x80092004,
            26,
        );
        let mut n = 0;
        require(
            CertGetCertificateContextProperty(held, 3, null_mut(), &mut n) != 0 && n == 20,
            27,
        );
        let mut buf = [0u8; 20];
        require(
            CertGetCertificateContextProperty(held, 3, buf.as_mut_ptr().cast(), &mut n) != 0
                && buf == THUMBPRINT,
            28,
        );
        let blob = Blob {
            len: n,
            data: buf.as_mut_ptr(),
        };
        let found =
            CertFindCertificateInStore(store, 1, 0, 65536, (&raw const blob).cast(), null());
        require(
            !found.is_null() && CertFreeCertificateContext(found) != 0,
            29,
        );
        require(
            CertCloseStore(store, 2) == 0 && GetLastError() == 0x8009200f,
            30,
        );
        require(
            CertGetCertificateContextProperty(held, 3, null_mut(), &mut n) != 0
                && CertFreeCertificateContext(held) != 0,
            31,
        );
        require(CertFreeCertificateContext(null()) != 0, 32);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        provider();
        cert();
        let name = [68, 101, 97, 100, 79, 83, 84, 101, 115, 116, 0u16];
        let h = RegisterEventSourceW(null(), name.as_ptr());
        require(!h.is_null(), 33);
        // Only the explicit "log" mode writes to the local event sink.
        let mut cmd = GetCommandLineW();
        while cmd.read_volatile() != 0 {
            cmd = cmd.add(1)
        }
        if *cmd.sub(1) == 103 {
            let msg = name.as_ptr();
            require(
                ReportEventW(h, 4, 0, 42, null_mut(), 1, 0, &msg, null_mut()) != 0,
                34,
            );
        }
        require(DeregisterEventSource(h) != 0, 35);
        ExitProcess(0)
    }
}
// Self-signed P-256 test certificate, serial 42, without extensions.
const DER: &[u8] = &[
    48, 130, 1, 24, 48, 129, 191, 160, 3, 2, 1, 2, 2, 1, 42, 48, 10, 6, 8, 42, 134, 72, 206, 61, 4,
    3, 2, 48, 22, 49, 20, 48, 18, 6, 3, 85, 4, 3, 12, 11, 68, 101, 97, 100, 79, 83, 32, 116, 101,
    115, 116, 48, 30, 23, 13, 50, 53, 48, 49, 48, 49, 48, 48, 48, 48, 48, 48, 90, 23, 13, 51, 48,
    48, 49, 48, 49, 48, 48, 48, 48, 48, 48, 90, 48, 22, 49, 20, 48, 18, 6, 3, 85, 4, 3, 12, 11, 68,
    101, 97, 100, 79, 83, 32, 116, 101, 115, 116, 48, 89, 48, 19, 6, 7, 42, 134, 72, 206, 61, 2, 1,
    6, 8, 42, 134, 72, 206, 61, 3, 1, 7, 3, 66, 0, 4, 55, 194, 213, 232, 146, 200, 72, 52, 111, 2,
    68, 16, 97, 207, 208, 94, 11, 200, 204, 164, 86, 170, 233, 93, 8, 86, 254, 199, 143, 248, 109,
    57, 49, 120, 58, 106, 186, 37, 125, 8, 51, 12, 136, 213, 84, 208, 172, 121, 38, 63, 27, 19,
    140, 188, 236, 60, 215, 100, 231, 219, 212, 177, 246, 213, 48, 10, 6, 8, 42, 134, 72, 206, 61,
    4, 3, 2, 3, 72, 0, 48, 69, 2, 33, 0, 242, 17, 102, 148, 220, 8, 133, 13, 50, 193, 231, 203,
    114, 215, 67, 191, 62, 13, 131, 140, 9, 162, 145, 200, 101, 31, 208, 68, 187, 241, 110, 11, 2,
    32, 102, 31, 187, 31, 204, 208, 28, 35, 91, 197, 3, 154, 43, 22, 249, 159, 236, 31, 251, 200,
    206, 234, 113, 95, 56, 134, 73, 236, 248, 110, 238, 18,
];
const THUMBPRINT: [u8; 20] = [
    165, 46, 231, 233, 61, 76, 224, 194, 27, 201, 98, 12, 135, 191, 57, 117, 19, 28, 232, 39,
];
const SHA: [u8; 32] = [
    186, 120, 22, 191, 143, 1, 207, 234, 65, 65, 64, 222, 93, 174, 34, 35, 176, 3, 97, 163, 150,
    23, 122, 156, 180, 16, 255, 97, 242, 0, 21, 173,
];

#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
