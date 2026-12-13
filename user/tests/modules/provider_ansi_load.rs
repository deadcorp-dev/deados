//! ANSI lookup and ownership for the optional application libraries.
use super::{CloseHandle, CreateFileMappingA, GetLastError, H, record};
use core::ptr::null_mut;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFullPathNameA(name: *const u8, n: u32, out: *mut u8, part: *mut *mut u8) -> u32;
    fn OpenFileMappingA(flags: u32, inherit: i32, name: *const u8) -> H;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegOpenKeyExA(root: H, name: *const u8, options: u32, access: u32, out: *mut H) -> u32;
    fn RegQueryValueExA(
        h: H,
        name: *const u8,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegEnumKeyExA(
        h: H,
        index: u32,
        name: *mut u8,
        count: *mut u32,
        reserved: *mut u32,
        class: *mut u8,
        size: *mut u32,
        time: *mut u64,
    ) -> u32;
    fn RegCloseKey(h: H) -> i32;
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut buf = [0u8; 260];
        let path = c"C:\\dir\\..\\probe.txt".as_ptr().cast();
        let mut part = null_mut();
        check!(
            "ansi.full.size",
            GetFullPathNameA(path, 0, null_mut(), null_mut()) == 13
        );
        check!(
            "ansi.full.part",
            GetFullPathNameA(path, 260, buf.as_mut_ptr(), &mut part) == 12
                && &buf[..13] == b"C:\\probe.txt\0"
                && part == buf.as_mut_ptr().add(3)
        );
        let name = c"Local\\DeadOS-ansi-map-582f06ac".as_ptr().cast();
        let first = CreateFileMappingA(H::MAX, 0, 4, 0, 4096, name);
        let copy = OpenFileMappingA(4, 0, name);
        check!("ansi.mapping", first != 0 && copy != 0 && first != copy);
        for h in [first, copy] {
            if h != 0 {
                CloseHandle(h);
            }
        }
        check!(
            "ansi.mapping.gone",
            OpenFileMappingA(4, 0, name) == 0 && GetLastError() == 2
        );
        let mut key = 0;
        let root = 0x80000002u32 as i32 as isize as H;
        let full = c"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"
            .as_ptr()
            .cast();
        let value = c"CurrentBuildNumber".as_ptr().cast();
        let open = RegOpenKeyExA(root, full, 0, 0x20019, &mut key) == 0;
        check!("ansi.key", open && key != 0);
        if open {
            let (mut n, mut kind) = (0, 0);
            check!(
                "ansi.size",
                RegQueryValueExA(key, value, null_mut(), &mut kind, null_mut(), &mut n) == 0
                    && kind == 1
                    && n > 1
                    && n < 260
            );
            let mut short = 1;
            check!(
                "ansi.short",
                RegQueryValueExA(
                    key,
                    value,
                    null_mut(),
                    null_mut(),
                    buf.as_mut_ptr(),
                    &mut short
                ) == 234
                    && short == n
            );
            check!(
                "ansi.read",
                RegQueryValueExA(key, value, null_mut(), null_mut(), buf.as_mut_ptr(), &mut n) == 0
                    && n > 1
                    && buf[n as usize - 1] == 0
                    && buf[0].is_ascii_digit()
            );
            check!("ansi.close", RegCloseKey(key) == 0);
        }
        let open = RegOpenKeyExA(root, c"SOFTWARE".as_ptr().cast(), 0, 0x20019, &mut key) == 0;
        let mut len = 260;
        check!(
            "ansi.enum",
            open && RegEnumKeyExA(
                key,
                0,
                buf.as_mut_ptr(),
                &mut len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut()
            ) == 0
                && len > 0
                && len < 260
                && buf[len as usize] == 0
        );
        if open {
            RegCloseKey(key);
        }
    }
    failures
}
