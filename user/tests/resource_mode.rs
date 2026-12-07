//! Resource contracts checked against the authored DLL on native Windows.
use super::require;
use win32::*;

fn id(value: usize) -> *const u16 {
    value as *const u16
}
unsafe extern "system" fn dialog(window: Handle, message: u32, _: usize, _: isize) -> isize {
    if message == 0x110 {
        require(!unsafe { GetDlgItem(window, 1) }.is_null(), 930);
        require(unsafe { EndDialog(window, 37) } != 0, 931);
        return 1;
    }
    0
}

pub unsafe fn check() {
    unsafe {
        let name = runtime::wide("resource_fixture.dll");
        let module = LoadLibraryExW(name.as_ptr(), core::ptr::null_mut(), 0);
        require(!module.is_null(), 900);
        let mut buffer = [0xccccu16; 32];
        SetLastError(0);
        require(
            LoadStringW(module, 1, buffer.as_mut_ptr(), 32) == 7
                && buffer[..8] == [78, 101, 117, 116, 114, 97, 108, 0]
                && GetLastError() == 0,
            901,
        );
        buffer.fill(0xcccc);
        require(
            LoadStringW(module, 1, buffer.as_mut_ptr(), 3) == 2
                && buffer[..4] == [78, 101, 0, 0xcccc],
            902,
        );
        require(
            LoadStringW(module, 1, buffer.as_mut_ptr(), 1) == 0 && buffer[0] == 0,
            903,
        );
        require(
            LoadStringW(module, 2, buffer.as_mut_ptr(), 32) == 3 && buffer[..4] == [65, 0, 66, 0],
            904,
        );
        require(
            LoadStringW(module, 17, buffer.as_mut_ptr(), 32) == 12
                && buffer[..13]
                    .iter()
                    .copied()
                    .eq("Second block\0".encode_utf16()),
            905,
        );
        require(
            LoadStringW(module, 99, buffer.as_mut_ptr(), 32) == 0
                && buffer[0] == 0
                && GetLastError() == 1814,
            906,
        );
        let mut pointer = core::ptr::null::<u16>();
        require(
            LoadStringW(module, 1, (&raw mut pointer).cast(), 0) == 7
                && core::slice::from_raw_parts(pointer, 7) == [78, 101, 117, 116, 114, 97, 108],
            907,
        );

        for language in [0, 0x409, 0x40c, 0x411] {
            require(
                !FindResourceExW(module, id(6), id(1), language).is_null(),
                908,
            );
        }
        require(
            FindResourceExW(module, id(1000), id(1), 0).is_null() && GetLastError() == 1813,
            909,
        );
        require(
            FindResourceExW(module, id(6), id(1000), 0).is_null() && GetLastError() == 1814,
            910,
        );
        require(
            FindResourceExW(module, id(10), id(201), 0x411).is_null() && GetLastError() == 1815,
            911,
        );
        for (resource, language, expected) in [
            (201, 0, 0x40c),
            (201, 0x40c, 0x40c),
            (202, 0x411, 0x411),
            (202, 0x811, 0x11),
            (202, 0, 0x11),
        ] {
            let found = FindResourceExW(module, id(10), id(resource), language);
            require(!found.is_null() && SizeofResource(module, found) == 2, 912);
            let loaded = LoadResource(module, found);
            let locked = LockResource(loaded);
            require(
                locked == loaded.cast() && locked.cast::<u16>().read_unaligned() == expected,
                913,
            );
        }
        for text in ["MixedCase", "mixedcase", "MIXEDCASE"] {
            let text = runtime::wide(text);
            let found = FindResourceExW(module, id(10), text.as_ptr(), 0);
            require(!found.is_null() && SizeofResource(module, found) == 4, 914);
            let data = LockResource(LoadResource(module, found));
            require(
                core::slice::from_raw_parts(data.cast::<u8>(), 4) == [0x34, 0x12, 0x78, 0x56],
                915,
            );
        }
        let numeric_name = runtime::wide("#101");
        let numeric_type = runtime::wide("#5");
        require(
            !FindResourceW(module, numeric_name.as_ptr(), numeric_type.as_ptr()).is_null(),
            916,
        );
        require(
            DialogBoxParamW(module, id(101), core::ptr::null_mut(), Some(dialog), 0) == 37,
            917,
        );
        super::menu_mode::check(module);
        require(
            FreeLibrary(module) != 0 && GetModuleHandleW(name.as_ptr()).is_null(),
            918,
        );
    }
}
