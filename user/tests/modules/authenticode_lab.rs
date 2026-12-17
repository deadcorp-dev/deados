//! Standalone i686 probe. Place a signed PE named signed.exe and an unsigned
//! same-length file named unsigned.exe beside this program. The lab cache
//! must contain only the signed input. Test values are reported as exit codes.
#![no_std]
#![no_main]
use core::ffi::c_void;
use core::ptr::null_mut;
type H = usize;
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn GetModuleFileNameW(h: H, p: *mut u16, n: u32) -> u32;
    fn ExitProcess(n: u32) -> !;
    fn GetLastError() -> u32;
}
#[link(
    name = "wintrust",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn WinVerifyTrust(w: H, action: *const u32, data: *mut u32) -> i32;
}
#[link(name = "crypt32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CryptQueryObject(
        kind: u32,
        path: *const u16,
        content: u32,
        formats: u32,
        flags: u32,
        enc: *mut u32,
        detected: *mut u32,
        format: *mut u32,
        store: *mut H,
        msg: *mut H,
        ctx: H,
    ) -> i32;
    fn CryptMsgGetParam(msg: H, kind: u32, index: u32, p: *mut u32, len: *mut u32) -> i32;
    fn CryptMsgClose(msg: H) -> i32;
    fn CertFindCertificateInStore(
        store: H,
        encoding: u32,
        flags: u32,
        kind: u32,
        p: *const u32,
        prev: H,
    ) -> H;
    fn CertGetNameStringW(ctx: H, kind: u32, flags: u32, extra: H, out: *mut u16, len: u32) -> u32;
    fn CertFreeCertificateContext(ctx: H) -> i32;
    fn CertCloseStore(store: H, flags: u32) -> i32;
}
const _: () = assert!(size_of::<H>() == 4);
static mut BUFFER: [u32; 16384] = [0; 16384];
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { ExitProcess(probe()) }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn probe() -> u32 {
    unsafe {
        let mut path = [0u16; 300];
        let n = GetModuleFileNameW(0, path.as_mut_ptr(), 260) as usize;
        check(n > 0 && n < 260, 1);
        let start = path[..n]
            .iter()
            .rposition(|&x| x == 92)
            .map_or(0, |i| i + 1);
        let mut file = [16, path.as_ptr() as u32, 0, 0];
        let mut data = [48, 0, 0, 2, 0, 1, file.as_mut_ptr() as u32, 0, 0, 0, 0, 0];
        let mut action = [0x00aac56b, 0x11d0cd44, 0xc000c28c, 0xee95c24f];
        for (i, &c) in b"unsigned.exe\0".iter().enumerate() {
            path[start + i] = c.into()
        }
        check(
            WinVerifyTrust(H::MAX, action.as_ptr(), data.as_mut_ptr()) != 0,
            2,
        );
        for (i, &c) in b"signed.exe\0".iter().enumerate() {
            path[start + i] = c.into()
        }
        action[0] = 0;
        check(
            WinVerifyTrust(H::MAX, action.as_ptr(), data.as_mut_ptr()) != 0,
            3,
        );
        action[0] = 0x00aac56b;
        check(
            WinVerifyTrust(H::MAX, action.as_ptr(), data.as_mut_ptr()) == 0,
            4,
        );
        let (mut encoding, mut kind, mut format, mut store, mut msg) = (0, 0, 0, 0, 0);
        check(
            CryptQueryObject(
                1,
                path.as_ptr(),
                1024,
                2,
                0,
                &mut encoding,
                &mut kind,
                &mut format,
                &mut store,
                &mut msg,
                0,
            ) != 0,
            5,
        );
        check(
            (encoding, kind, format) == (65537, 10, 1) && store != 0 && msg != 0,
            6,
        );
        let mut len = 0;
        check(
            CryptMsgGetParam(msg, 6, 0, null_mut(), &mut len) != 0 && len >= 68 && len <= 65536,
            7,
        );
        let size = len;
        let info = (&raw mut BUFFER).cast::<u32>();
        len -= 1;
        check(
            CryptMsgGetParam(msg, 6, 0, info, &mut len) == 0
                && GetLastError() == 234
                && len == size,
            8,
        );
        check(CryptMsgGetParam(msg, 6, 0, info, &mut len) != 0, 9);
        check(CryptMsgClose(msg) != 0, 10);
        let mut cert = [0u32; 28];
        cert[1] = *info.add(3);
        cert[2] = *info.add(4);
        cert[6] = *info.add(1);
        cert[7] = *info.add(2);
        let ctx = CertFindCertificateInStore(store, encoding, 0, 0xb0000, cert.as_ptr(), 0);
        check(ctx != 0, 11);
        check(CertGetNameStringW(ctx, 4, 0, 0, null_mut(), 0) > 1, 12);
        check(
            CertFreeCertificateContext(ctx) != 0 && CertCloseStore(store, 2) != 0,
            13,
        );
        0
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut c_void, v: i32, n: usize) -> *mut c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(v as u8) }
    }
    p
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
