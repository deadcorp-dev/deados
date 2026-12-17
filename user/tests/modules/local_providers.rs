//! i686 comparison of the local CryptoAPI, DNS, paths and text shaping.
#![no_std]
#![no_main]
use core::ptr::null_mut;
const _: () = assert!(size_of::<usize>() == 4);
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn ExitProcess(n: u32) -> !;
}

#[link(name = "crypt32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CertOpenStore(p: usize, enc: u32, key: usize, flags: u32, param: usize) -> usize;
    fn CertAddEncodedCertificateToStore(
        s: usize,
        enc: u32,
        p: *const u8,
        len: u32,
        mode: u32,
        out: *mut usize,
    ) -> i32;
    fn CertEnumCertificatesInStore(s: usize, prev: usize) -> usize;
    fn CertDuplicateCertificateContext(p: usize) -> usize;
    fn CertDeleteCertificateFromStore(p: usize) -> i32;
    fn CertFreeCertificateContext(p: usize) -> i32;
    fn CertCloseStore(s: usize, flags: u32) -> i32;
    fn CryptInitOIDFunctionSet(name: *const u8, flags: u32) -> usize;
    fn CryptInstallOIDFunctionAddress(
        module: usize,
        encoding: u32,
        name: *const u8,
        count: u32,
        entries: *const usize,
        flags: u32,
    ) -> i32;
    fn CryptGetOIDFunctionAddress(
        set: usize,
        encoding: u32,
        oid: *const u8,
        flags: u32,
        out: *mut usize,
        h: *mut usize,
    ) -> i32;
    fn CryptFreeOIDFunctionAddress(h: usize, flags: u32) -> i32;
}
#[link(
    name = "advapi32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn CryptAcquireContextW(
        p: *mut usize,
        name: usize,
        provider: usize,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn CryptGenKey(p: usize, alg: u32, flags: u32, key: *mut usize) -> i32;
    fn CryptGetKeyParam(key: usize, id: u32, data: *mut u32, len: *mut u32, flags: u32) -> i32;
    fn CryptDestroyKey(key: usize) -> i32;
    fn CryptReleaseContext(p: usize, flags: u32) -> i32;
    fn InitializeSecurityDescriptor(p: *mut u32, rev: u32) -> i32;
    fn SetSecurityDescriptorGroup(p: *mut u32, group: usize, defaulted: i32) -> i32;
    fn SetSecurityDescriptorOwner(p: *mut u32, owner: usize, defaulted: i32) -> i32;
}
#[link(name = "dnsapi", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn DnsQuery_W(
        name: *const u16,
        kind: u16,
        options: u32,
        servers: usize,
        out: *mut *mut u32,
        reserved: usize,
    ) -> u32;
    fn DnsFree(data: *mut u32, kind: i32);
}
#[link(name = "shlwapi", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn PathCombineA(out: *mut u8, a: *const u8, b: *const u8) -> *mut u8;
    fn PathStripPathA(p: *mut u8);
}
#[link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CreateCompatibleDC(h: usize) -> usize;
    fn DeleteDC(h: usize) -> i32;
}
#[link(name = "usp10", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn ScriptItemize(
        t: *const u16,
        n: i32,
        cap: i32,
        control: usize,
        state: usize,
        items: *mut u32,
        len: *mut i32,
    ) -> u32;
    fn ScriptShape(
        dc: usize,
        c: *mut usize,
        t: *const u16,
        n: i32,
        cap: i32,
        a: *mut u32,
        g: *mut u16,
        l: *mut u16,
        v: *mut u16,
        out: *mut i32,
    ) -> u32;
    fn ScriptFreeCache(c: *mut usize) -> u32;
}
extern "system" fn sample() {}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { ExitProcess(probe()) }
}
unsafe fn probe() -> u32 {
    unsafe {
        let s = CertOpenStore(2, 0, 0, 0, 0);
        let mut ctx = 0;
        check(
            s != 0
                && CertAddEncodedCertificateToStore(
                    s,
                    1,
                    DER.as_ptr(),
                    DER.len() as u32,
                    4,
                    &mut ctx,
                ) != 0
                && ctx != 0,
            1,
        );
        let copy = CertDuplicateCertificateContext(ctx);
        check(copy != 0 && CertDeleteCertificateFromStore(ctx) != 0, 2);
        check(CertEnumCertificatesInStore(s, 0) == 0, 3);
        check(
            *((copy as *const u32).add(2)) == DER.len() as u32
                && CertFreeCertificateContext(copy) != 0
                && CertCloseStore(s, 2) != 0,
            4,
        );
        let name = b"DeadOSTestSet\0".as_ptr();
        let oid = b"1.2.3.4\0".as_ptr();
        let set = CryptInitOIDFunctionSet(name, 0);
        check(set != 0 && set == CryptInitOIDFunctionSet(name, 0), 5);
        let mut h = 0;
        let mut address = 0;
        check(
            CryptGetOIDFunctionAddress(set, 1, oid, 1, &mut address, &mut h) == 0,
            6,
        );
        let entry = [oid as usize, sample as *const () as usize];
        check(
            CryptInstallOIDFunctionAddress(0, 1, name, 1, entry.as_ptr(), 0) != 0,
            7,
        );
        check(
            CryptGetOIDFunctionAddress(set, 1, oid, 1, &mut address, &mut h) != 0
                && address == entry[1],
            8,
        );
        check(CryptFreeOIDFunctionAddress(h, 0) != 0, 9);
        let mut p = 0;
        let mut key = 0;
        check(CryptAcquireContextW(&mut p, 0, 0, 24, 0xf0000000) != 0, 10);
        check(CryptGenKey(p, 0x6801, 128 << 16, &mut key) != 0, 11);
        for (id, expected) in [(7, 0x6801), (8, 0), (9, 128)] {
            let mut value = 33;
            let mut len = 4;
            check(
                CryptGetKeyParam(key, id, &mut value, &mut len, 0) != 0
                    && len == 4
                    && value == expected,
                12 + id - 7,
            );
        }
        check(
            CryptDestroyKey(key) != 0 && CryptReleaseContext(p, 0) != 0,
            15,
        );
        let mut sd = [0u32; 5];
        let sid = [0x101u32, 0x1000000, 0];
        let id = sid.as_ptr() as usize;
        check(
            InitializeSecurityDescriptor(sd.as_mut_ptr(), 1) != 0
                && SetSecurityDescriptorOwner(sd.as_mut_ptr(), id, 1) != 0
                && SetSecurityDescriptorGroup(sd.as_mut_ptr(), id, 1) != 0,
            16,
        );
        check(
            sd[0] == 0x30001 && sd[1] == id as u32 && sd[2] == id as u32,
            17,
        );
        let mut result = null_mut();
        let host = (*b"localhost\0").map(u16::from);
        check(
            DnsQuery_W(host.as_ptr(), 1, 0, 0, &mut result, 0) == 0 && !result.is_null(),
            18,
        );
        check(
            *result.add(2) == 0x40001 && *result.add(6) == 0x0100007f,
            19,
        );
        DnsFree(result, 1);
        let mut path = [0u8; 260];
        check(
            PathCombineA(
                path.as_mut_ptr(),
                b"C:\\a\\b\0".as_ptr(),
                b"..\\c\0".as_ptr(),
            ) == path.as_mut_ptr()
                && &path[..7] == b"C:\\a\\c\0",
            20,
        );
        PathStripPathA(path.as_mut_ptr());
        check(&path[..2] == b"c\0", 21);
        let mut items = [0u32; 8];
        let mut count = 0;
        let text = [65u16, 66];
        check(
            ScriptItemize(text.as_ptr(), 2, 4, 0, 0, items.as_mut_ptr(), &mut count) == 0
                && count == 1
                && items[2] == 2,
            22,
        );
        let dc = CreateCompatibleDC(0);
        let mut cache = 0;
        let mut g = [0u16; 4];
        let mut l = [5u16; 2];
        let mut v = [0u16; 4];
        check(
            dc != 0
                && ScriptShape(
                    dc,
                    &mut cache,
                    text.as_ptr(),
                    2,
                    4,
                    &mut items[1],
                    g.as_mut_ptr(),
                    l.as_mut_ptr(),
                    v.as_mut_ptr(),
                    &mut count,
                ) == 0,
            23,
        );
        check(
            count == 2 && g[0] != g[1] && l == [0, 1] && v[0] & 16 != 0,
            24,
        );
        check(
            ScriptFreeCache(&mut cache) == 0 && cache == 0 && DeleteDC(dc) != 0,
            25,
        );
        0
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
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut core::ffi::c_void, v: i32, n: usize) -> *mut core::ffi::c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(v as u8) }
    }
    p
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
