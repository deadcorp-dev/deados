use super::{H, record};
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetKeyboardState(state: *const u8) -> i32;
    fn GetKeyboardState(state: *mut u8) -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn ToUnicodeEx(
        key: u32,
        scan: u32,
        state: *const u8,
        buffer: *mut u16,
        count: i32,
        flags: u32,
        layout: H,
    ) -> i32;
    fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
    fn MapVirtualKeyExW(code: u32, kind: u32, layout: H) -> u32;
    fn GetKeyboardLayout(tid: u32) -> H;
    fn GetKeyboardLayoutList(n: i32, out: *mut H) -> i32;
    fn GetKeyboardLayoutNameW(name: *mut u16) -> i32;
}
#[link(name = "imm32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ImmGetIMEFileNameW(layout: H, name: *mut u16, length: u32) -> u32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(code: u32);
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
        let layout = GetKeyboardLayout(0);
        let translate = |key, scan, mods: u8, flags, expected: Option<u16>| {
            if layout != 0x04090409 {
                return true;
            }
            let mut keys = [0u8; 256];
            keys[16] = (mods & 1) << 7;
            keys[17] = (mods & 2) << 6;
            keys[18] = (mods & 4) << 5;
            keys[20] = (mods & 8) >> 3;
            let mut out = [88u16, 99];
            let got = ToUnicodeEx(key, scan, keys.as_ptr(), out.as_mut_ptr(), 1, flags, layout);
            out[1] == 99
                && match expected {
                    Some(unit) => got == 1 && out[0] == unit,
                    None => got == 0,
                }
        };
        check!(
            "unicode.case",
            translate(65, 30, 0, 4, Some(97))
                && translate(65, 30, 8, 4, Some(65))
                && translate(65, 30, 9, 4, Some(97))
        );
        check!(
            "unicode.shift",
            translate(0x32, 0, 1, 4, Some(64)) && translate(0xde, 0, 1, 4, Some(34))
        );
        check!(
            "unicode.ctrl",
            translate(76, 0, 2, 4, Some(12)) && translate(50, 0, 3, 4, Some(0))
        );
        check!(
            "unicode.nochar",
            translate(0x10, 0, 0, 4, None) && translate(65, 30, 6, 4, None)
        );
        check!(
            "unicode.release",
            translate(65, 0x801e, 0, 4, None) && translate(65, 0x801e, 0, 6, Some(97))
        );
        let mut original = [0u8; 256];
        let read = GetKeyboardState(original.as_mut_ptr()) != 0;
        let mut changed = original;
        changed[65..69].copy_from_slice(&[0xff, 0x52, 0x80, 1]);
        let mut observed = [0; 256];
        let set = read && SetKeyboardState(changed.as_ptr()) != 0;
        let matched = set
            && GetKeyboardState(observed.as_mut_ptr()) != 0
            && observed[65..69] == [0x81, 0, 0x80, 1];
        let key = GetKeyState(65);
        let restored = set && SetKeyboardState(original.as_ptr()) != 0;
        check!("keyboard.override", matched);
        check!("keyboard.down", key as u16 == 0xff81);
        check!(
            "keyboard.restore",
            restored
                && GetKeyboardState(observed.as_mut_ptr()) != 0
                && observed[65..69] == original[65..69]
        );
        let mut file = [41u16, 42];
        SetLastError(4242);
        check!(
            "ime.size",
            ImmGetIMEFileNameW(layout, file.as_mut_ptr(), 0) == 0
                && file == [41, 42]
                && super::GetLastError() == 4242
        );
        check!(
            "ime.invalid",
            ImmGetIMEFileNameW(0, file.as_mut_ptr(), 2) == 0
                && file == [41, 42]
                && super::GetLastError() == 4242
        );
        check!(
            "ime.us",
            layout != 0x04090409
                || ImmGetIMEFileNameW(layout, file.as_mut_ptr(), 1) == 0
                    && file == [0, 42]
                    && super::GetLastError() == 4242
        );
        let mut name = [0u16; 9];
        let mut layouts = [0; 64];
        let count = GetKeyboardLayoutList(64, layouts.as_mut_ptr());
        check!(
            "key.layout",
            layout != 0
                && GetKeyboardLayoutList(0, core::ptr::null_mut()) >= 1
                && count > 0
                && layouts[..count as usize].contains(&layout)
        );
        check!(
            "key.name",
            GetKeyboardLayoutNameW(name.as_mut_ptr()) != 0 && name[0] != 0 && name[8] == 0
        );
        check!(
            "key.shift",
            MapVirtualKeyW(0x10, 0) == 0x2a
                && MapVirtualKeyW(0x36, 3) == 0xa1
                && MapVirtualKeyW(0x36, 1) == 0x10
        );
        check!(
            "key.control",
            MapVirtualKeyExW(0xe01d, 3, layout) == 0xa3
                && MapVirtualKeyExW(0xa3, 4, layout) == 0xe01d
        );
        check!(
            "key.pause",
            MapVirtualKeyW(0x13, 4) == 0xe11d && MapVirtualKeyW(0xe11d, 3) == 0x13
        );
        check!(
            "key.us",
            layout != 0x04090409
                || MapVirtualKeyW(0x41, 0) == 0x1e
                    && MapVirtualKeyW(0x41, 2) == 65
                    && MapVirtualKeyW(0xbf, 2) == 47
                    && MapVirtualKeyW(0x60, 4) == 0x52
                    && MapVirtualKeyW(0x52, 1) == 0x2d
        );
    }
    failures
}
