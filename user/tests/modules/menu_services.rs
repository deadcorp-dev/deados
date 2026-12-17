//! USER32 menu and key-state comparison. A trailing k enables guest input checks.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

const SENTINEL: u32 = 0x711;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const POS: u32 = 0x400;
const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}
fn info(mask: u32) -> MenuItemInfo {
    MenuItemInfo {
        size: size_of::<MenuItemInfo>() as u32,
        mask,
        ..Default::default()
    }
}
unsafe fn popup_set() {
    unsafe {
        // Keep enough distinct menus alive to cross a six-bit slot boundary.
        let mut menus = [null_mut(); 96];
        for (i, menu) in menus.iter_mut().enumerate() {
            *menu = CreatePopupMenu();
            require(!menu.is_null(), 91);
            let mut item = info(0x42);
            item.id = i as u32 + 1;
            item.text = b"Caf\xe9\0".as_ptr().cast_mut().cast();
            require(InsertMenuItemA(*menu, 0, 1, &item) != 0, 92);
        }
        for (i, menu) in menus.into_iter().enumerate() {
            let mut bytes = [0xaa; 6];
            let mut item = info(0x42);
            item.text = bytes.as_mut_ptr().cast();
            item.count = 5;
            require(
                GetMenuItemInfoA(menu, 0, 1, &mut item) != 0
                    && item.id == i as u32 + 1
                    && item.count == 4
                    && bytes == *b"Caf\xe9\0\xaa",
                93,
            );
            item.mask = 0x40;
            item.text = b"New\0".as_ptr().cast_mut().cast();
            require(SetMenuItemInfoA(menu, 0, 1, &item) != 0, 94);
            require(
                GetMenuStringA(menu, 0, bytes.as_mut_ptr(), 3, POS) == 2
                    && bytes[..4] == *b"Ne\0\xe9",
                95,
            );
            require(DestroyMenu(menu) != 0 && IsMenu(menu) == 0, 96);
        }
    }
}

unsafe fn contents() {
    unsafe {
        let menu = CreatePopupMenu();
        let child = CreatePopupMenu();
        require(!menu.is_null() && !child.is_null(), 10);
        require(
            InsertMenuW(menu, u32::MAX, POS, 11, wide(b"First\0").as_ptr()) != 0,
            11,
        );
        require(InsertMenuA(menu, 11, 0, 10, b"Caf\xe9\0".as_ptr()) != 0, 12);
        require(
            InsertMenuW(menu, 99, POS | 0x800, 12, null()) != 0 && GetMenuItemCount(menu) == 3,
            13,
        );
        let mut out = [0xaaaa; 9];
        require(GetMenuStringW(menu, 10, null_mut(), 0, 0) == 4, 14);
        require(
            GetMenuStringW(menu, 0, out.as_mut_ptr(), 5, POS) == 4
                && out[..5] == [67, 97, 102, 233, 0],
            15,
        );
        require(
            GetMenuStringW(menu, 11, out.as_mut_ptr(), 3, 0) == 2 && out[..4] == [70, 105, 0, 233],
            16,
        );
        require(
            GetMenuStringW(menu, 144, out.as_mut_ptr(), 9, 0) == 0
                && GetLastError() == 1456
                && out[0] == 0,
            17,
        );
        let mut i = info(0x1ef);
        i.text = out.as_mut_ptr();
        i.count = 9;
        require(
            GetMenuItemInfoW(menu, 2, 1, &mut i) != 0
                && i.kind == 0x800
                && i.state == 3
                && i.id == 12
                && i.count == 0,
            18,
        );
        let mut x = info(0x163);
        let mut plan = wide(b"Plan\0");
        x.text = plan.as_mut_ptr();
        x.count = 1;
        x.id = 22;
        x.data = usize::MAX - 33;
        x.state = 8;
        require(InsertMenuItemW(child, 0, 1, &x) != 0, 19);
        require(
            InsertMenuW(menu, 11, 0x10, child as usize, wide(b"List\0").as_ptr()) != 0,
            20,
        );
        require(
            GetSubMenu(menu, 1) == child && GetMenuItemID(menu, 1) == u32::MAX,
            21,
        );
        let mut query = info(0x1ef);
        require(
            GetMenuItemInfoW(menu, 22, 0, &mut query) != 0
                && query.id == 22
                && query.state == 8
                && query.data == x.data
                && query.count == 4,
            22,
        );
        query.count = 3;
        query.text = out.as_mut_ptr();
        require(
            GetMenuItemInfoW(menu, 22, 0, &mut query) != 0
                && query.count == 2
                && out[..3] == [80, 108, 0],
            23,
        );
        let mut update = info(3);
        update.id = 23;
        update.state = 1;
        require(
            SetMenuItemInfoW(menu, 22, 0, &update) != 0 && GetMenuItemID(child, 0) == 23,
            24,
        );
        query.count = 9;
        require(
            GetMenuItemInfoW(child, 0, 1, &mut query) != 0
                && query.state == 1
                && query.data == x.data
                && out[..5] == wide(b"Plan\0"),
            25,
        );
        update.mask = 0x50;
        require(
            SetMenuItemInfoW(menu, 23, 0, &update) == 0
                && GetLastError() == 87
                && GetMenuItemID(child, 0) == 23,
            26,
        );
        query.size = core::mem::offset_of!(MenuItemInfo, bitmap) as u32;
        query.mask = 0x12;
        query.count = 9;
        require(
            GetMenuItemInfoW(child, 0, 1, &mut query) != 0 && query.id == 23 && query.count == 4,
            27,
        );
        query.size = 4;
        require(
            GetMenuItemInfoW(menu, 0, 1, &mut query) == 0 && GetLastError() == 87,
            28,
        );
        require(
            ModifyMenuW(menu, 23, 0, 24, wide(b"Ready\0").as_ptr()) != 0
                && GetMenuItemID(child, 0) == 24,
            29,
        );
        require(
            ModifyMenuW(menu, 55, POS, 12, null()) == 0 && GetLastError() == 1456,
            30,
        );
        require(RemoveMenu(menu, 1, POS) != 0 && IsMenu(child) != 0, 31);
        let mut sub = info(0x46);
        sub.submenu = child;
        sub.id = 45;
        let mut title = wide(b"Sub\0");
        sub.text = title.as_mut_ptr();
        require(InsertMenuItemW(menu, 1, 1, &sub) != 0, 32);
        let mut replacement = info(4);
        replacement.submenu = CreatePopupMenu();
        require(
            SetMenuItemInfoW(menu, 1, 1, &replacement) != 0
                && IsMenu(child) == 0
                && GetSubMenu(menu, 1) == replacement.submenu,
            33,
        );
        require(
            ModifyMenuW(menu, 1, POS, 44, wide(b"Changed\0").as_ptr()) != 0
                && GetSubMenu(menu, 1) == replacement.submenu
                && IsMenu(replacement.submenu) != 0,
            34,
        );
        let mut r = Rect {
            left: 1,
            ..Default::default()
        };
        SetLastError(SENTINEL);
        require(
            GetMenuItemRect(null_mut(), menu, 0, &mut r) == 0
                && r == Rect::default()
                && GetLastError() == SENTINEL,
            35,
        );
        require(
            DestroyMenu(menu) != 0 && IsMenu(menu) == 0 && IsMenu(replacement.submenu) == 0,
            36,
        );
        require(
            GetMenuItemInfoW(menu, 0, 1, &mut info(1)) == 0 && GetLastError() == 87,
            37,
        );
        require(
            LoadMenuA(GetModuleHandleW(null()), 222usize as *const u8).is_null(),
            38,
        );
        for (resource, expected) in [(101usize as *const u8, 81), (b"SAMPLE\0".as_ptr(), 82)] {
            let resource_menu = LoadMenuA(GetModuleHandleW(null()), resource);
            require(
                !resource_menu.is_null()
                    && GetMenuItemID(resource_menu, 0) == expected
                    && DestroyMenu(resource_menu) != 0,
                expected,
            );
        }
    }
}
static mut GEOMETRY: bool = false;
unsafe extern "system" fn procedure(w: Handle, m: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if m == 0x2c && lp != 0 {
            let item = &mut *(lp as *mut MeasureItem);
            if item.control_type == 1 && item.item_id == 197 {
                item.width = 68;
                item.height = 14;
                return 1;
            }
        }
        if m == 0x11f && lp != 0 && wp & 65535 == 77 {
            let mut r = Rect::default();
            GEOMETRY = GetMenuItemRect(null_mut(), lp as Handle, 0, &mut r) != 0
                && r.right > r.left
                && r.bottom > r.top;
        }
        DefWindowProcW(w, m, wp, lp)
    }
}
unsafe fn window(interactive: bool) {
    unsafe {
        let name = wide(b"Menu controls\0");
        let instance = GetModuleHandleW(null());
        let mut class: WindowClass = core::mem::zeroed();
        class.size = size_of::<WindowClass>() as u32;
        class.instance = instance;
        class.procedure = Some(procedure);
        class.class_name = name.as_ptr();
        class.background = 6usize as Handle;
        require(RegisterClassExW(&class) != 0, 50);
        let menu = CreateMenu();
        let popup = CreatePopupMenu();
        require(
            InsertMenuW(
                menu,
                0,
                POS | 0x10,
                popup as usize,
                wide(b"&File\0").as_ptr(),
            ) != 0,
            51,
        );
        require(
            InsertMenuW(popup, 0, POS, 77, wide(b"Open\0").as_ptr()) != 0
                && InsertMenuW(popup, 1, POS | 1, 78, wide(b"Options\0").as_ptr()) != 0,
            52,
        );
        require(InsertMenuW(menu, 1, POS | 0x100, 197, null()) != 0, 100);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0xcf0000,
            80,
            80,
            380,
            210,
            null_mut(),
            menu,
            instance,
            null(),
        );
        require(!w.is_null(), 53);
        if interactive {
            ShowWindow(w, 5);
            SetFocus(w);
        }
        require(DrawMenuBar(w) != 0, 54);
        let mut r = Rect::default();
        let mut bounds = Rect::default();
        require(
            GetMenuItemRect(w, menu, 0, &mut r) != 0 && GetWindowRect(w, &mut bounds) != 0,
            55,
        );
        require(
            r.left >= bounds.left
                && r.top >= bounds.top
                && r.right > r.left
                && r.bottom > r.top
                && r.right <= bounds.right,
            56,
        );
        let mut owner_rect = Rect::default();
        require(
            GetMenuItemRect(w, menu, 1, &mut owner_rect) != 0
                && owner_rect.left >= r.right
                && owner_rect.right - owner_rect.left > 68,
            101,
        );
        // A private transport record is larger than MSG on I386.
        #[repr(C)]
        struct Guarded {
            message: Message,
            guard: [u8; 32],
        }
        let mut storage = Guarded {
            message: Message::new(),
            guard: [0xa5; 32],
        };
        let cookie = usize::MAX - 19;
        require(PostMessageW(w, 0x8061, cookie, -7) != 0, 64);
        loop {
            let msg = &mut storage.message;
            require(GetMessageW(msg, null_mut(), 0, 0) > 0, 65);
            require(storage.guard == [0xa5; 32], 66);
            if msg.message == 0x8061 {
                require(
                    msg.window == w && msg.wparam == cookie && msg.lparam == -7,
                    67,
                );
                break;
            }
            DispatchMessageW(msg);
        }
        if interactive {
            let mut msg = Message::new();
            let (mut down, mut up, mut translated) = (false, false, false);
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.wparam == 75 && matches!(msg.message, 0x100 | 0x101) {
                    let mut keys = [0; 256];
                    require(GetKeyboardState(keys.as_mut_ptr()) != 0, 57);
                    if msg.message == 0x100 {
                        require(
                            keys[75] & 128 != 0
                                && GetKeyState(75) < 0
                                && GetAsyncKeyState(75) & 1 != 0,
                            58,
                        );
                        down = true;
                    } else {
                        require(down && keys[75] & 128 == 0 && GetKeyState(75) >= 0, 59);
                        up = true;
                    }
                }
                if msg.message == 0x102 && msg.wparam == 107 {
                    translated = true;
                }
                if up && translated {
                    require(
                        TrackPopupMenu(popup, 0x100, r.left, r.bottom, 0, w, null()) == 77,
                        60,
                    );
                    require(GEOMETRY, 61);
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            require(down && up && translated && GEOMETRY, 62);
        }
        require(
            DestroyWindow(w) != 0 && IsMenu(menu) == 0 && IsMenu(popup) == 0,
            63,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut keys = [0x55; 258];
        require(
            GetKeyboardState(keys.as_mut_ptr().add(1)) != 0 && keys[0] == 0x55 && keys[257] == 0x55,
            40,
        );
        require(
            keys[21] & 0x81
                == ((GetKeyState(20) as u16 >> 8) as u8 & 0x80 | (GetKeyState(20) as u8 & 1)),
            41,
        );
        require(
            GetKeyboardState(null_mut()) == 0 && GetLastError() == 998,
            42,
        );
        require(GetAsyncKeyState(256) == 0, 43);
        popup_set();
        contents();
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1);
        }
        window(*end.sub(1) == 107);
        ExitProcess(0)
    }
}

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
