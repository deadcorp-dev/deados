//! Shared menu contracts from public documentation and the private native oracle.
use super::require;
use core::ptr;
use win32::*;
static mut EVENTS: [u32; 32] = [0; 32];
static mut COUNT: usize = 0;
static mut ACTION: u32 = 0;
static mut COMMAND: usize = 0;
static mut TIMER_FIRED: bool = false;
static mut STEP: u32 = 0;
static mut ROOT_WINDOW: Handle = ptr::null_mut();
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if matches!(message, 0x211 | 0x212 | 0x116 | 0x117 | 0x125 | 0x11f) {
            if COUNT < 32 {
                (&raw mut EVENTS).cast::<u32>().add(COUNT).write(message);
                COUNT += 1;
            }
            if message == 0x11f && lp == 0 {
                require(wp == 0xffff0000, 1230);
            }
        }
        if message == WM_COMMAND {
            COMMAND = wp;
            return 0;
        }
        if message == WM_TIMER {
            if ACTION != 3 {
                KillTimer(window, 1);
            }
            TIMER_FIRED = true;
            match ACTION {
                1 => {
                    require(EndMenu() != 0, 1231);
                }
                2 => {
                    let popup = GetFocus();
                    require(!popup.is_null() && popup != window, 1232);
                    SendMessageW(popup, WM_KEYDOWN, 40, 0);
                    SendMessageW(popup, WM_KEYDOWN, 13, 0);
                }
                3 => {
                    let popup = GetFocus();
                    require(!popup.is_null() && STEP < 4, 1240);
                    match STEP {
                        0 => {
                            ROOT_WINDOW = popup;
                            SendMessageW(popup, WM_KEYDOWN, 40, 0);
                            SendMessageW(popup, WM_KEYDOWN, 39, 0);
                        }
                        1 => {
                            require(popup != ROOT_WINDOW, 1241);
                            SendMessageW(popup, WM_KEYDOWN, 37, 0);
                        }
                        2 => {
                            require(popup == ROOT_WINDOW, 1242);
                            SendMessageW(popup, WM_KEYDOWN, 39, 0);
                        }
                        3 => {
                            require(popup != ROOT_WINDOW, 1243);
                            KillTimer(window, 1);
                            SendMessageW(popup, WM_KEYDOWN, 40, 0);
                            SendMessageW(popup, WM_KEYDOWN, 38, 0);
                            SendMessageW(popup, WM_KEYDOWN, 39, 0);
                            SendMessageW(popup, WM_KEYDOWN, 13, 0);
                        }
                        _ => unreachable!(),
                    }
                    STEP += 1;
                }
                _ => {
                    require(false, 1233);
                }
            }
            return 0;
        }
        DefWindowProcW(window, message, wp, lp)
    }
}
pub unsafe fn check(module: Handle) {
    unsafe {
        for (resource, ids, states) in [
            (102, [201, 0, 202], [0, 0x803, 0]),
            (103, [65537, 65538, u32::MAX], [8, 3, u32::MAX]),
        ] {
            let root = LoadMenuW(module, resource as *const u16);
            require(!root.is_null(), 1200);
            let popup = GetSubMenu(root, 0);
            let count = if resource == 102 { 3 } else { 2 };
            require(
                GetMenuItemCount(root) == 1
                    && GetMenuItemID(root, 0) == u32::MAX
                    && GetMenuItemCount(popup) == count,
                1201,
            );
            for i in 0..count {
                require(
                    GetMenuItemID(popup, i) == ids[i as usize],
                    1250 + (resource as u32 - 102) * 10 + i as u32,
                );
                require(
                    GetMenuState(popup, i as u32, 0x400) == states[i as usize],
                    1270 + (resource as u32 - 102) * 10 + i as u32,
                );
            }
            require(DestroyMenu(root) != 0 && IsMenu(popup) == 0, 1203);
        }
        let parent = CreatePopupMenu();
        let child = CreatePopupMenu();
        require(!parent.is_null() && !child.is_null(), 1204);
        let first = runtime::wide("First");
        let nested = runtime::wide("Nested");
        require(
            AppendMenuW(parent, 0, 10, first.as_ptr()) != 0
                && AppendMenuW(parent, 0x800, 0, ptr::null()) != 0
                && AppendMenuW(child, 0, 20, nested.as_ptr()) != 0
                && AppendMenuW(parent, 0x10, child as usize, nested.as_ptr()) != 0,
            1205,
        );
        require(
            EnableMenuItem(parent, 20, 1) == 0
                && GetMenuState(child, 20, 0) == 1
                && CheckMenuItem(parent, 20, 8) == 0
                && GetMenuState(child, 20, 0) == 9,
            1206,
        );
        require(
            RemoveMenu(parent, 2, 0x400) != 0
                && IsMenu(child) != 0
                && AppendMenuW(parent, 0x10, child as usize, nested.as_ptr()) != 0
                && DeleteMenu(parent, 2, 0x400) != 0
                && IsMenu(child) == 0,
            1207,
        );
        let instance = GetModuleHandleW(ptr::null());
        let name = runtime::wide("MenuProbe");
        let mut class = WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: ptr::null_mut(),
            cursor: ptr::null_mut(),
            background: ptr::null_mut(),
            menu_name: ptr::null(),
            class_name: name.as_ptr(),
            small_icon: ptr::null_mut(),
        };
        // Menu bars are not in the current popup profile: never silently
        // register a class resource that CreateWindowExW would ignore.
        class.menu_name = 102usize as *const u16;
        require(RegisterClassExW(&class) == 0 && GetLastError() == 50, 1248);
        class.menu_name = ptr::null();
        require(RegisterClassExW(&class) != 0, 1208);
        let owner = CreateWindowExW(
            0,
            name.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            100,
            100,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        require(!owner.is_null(), 1209);
        let empty = CreatePopupMenu();
        SetLastError(0);
        require(
            TrackPopupMenu(empty, 0x100, 16, 16, 0, owner, ptr::null()) == 0 && GetLastError() == 2,
            1210,
        );
        require(DestroyMenu(empty) != 0, 1211);
        for flags in [0, 0x100, 0x80, 0x180] {
            COUNT = 0;
            ACTION = 1;
            TIMER_FIRED = false;
            require(SetTimer(owner, 1, 20, None) != 0, 1212);
            SetLastError(0);
            let returned = TrackPopupMenu(parent, flags, 16, 16, 0, owner, ptr::null());
            require(
                TIMER_FIRED
                    && returned == if flags & 0x100 != 0 { 0 } else { 1 }
                    && GetLastError() == 0,
                1213,
            );
            let expected: &[u32] = if flags & 0x80 != 0 {
                &[0x11f]
            } else {
                &[0x211, 0x116, 0x117, 0x125, 0x11f, 0x212]
            };
            require(
                COUNT == expected.len()
                    && core::slice::from_raw_parts((&raw const EVENTS).cast::<u32>(), COUNT)
                        == expected,
                1214,
            );
        }
        ACTION = 2;
        TIMER_FIRED = false;
        require(SetTimer(owner, 1, 20, None) != 0, 1215);
        require(
            TrackPopupMenu(parent, 0x100, 16, 16, 0, owner, ptr::null()) == 10 && TIMER_FIRED,
            1216,
        );
        ACTION = 2;
        COMMAND = 0;
        require(SetTimer(owner, 1, 20, None) != 0, 1217);
        require(
            TrackPopupMenu(parent, 0, 16, 16, 0, owner, ptr::null()) != 0 && COMMAND == 0,
            1218,
        );
        while COMMAND == 0 {
            let mut message = Message::default();
            require(GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0, 1219);
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        require(COMMAND == 10 && GetCapture().is_null(), 1220);
        require(DestroyMenu(parent) != 0, 1221);
        let nested_root = CreatePopupMenu();
        let nested_child = CreatePopupMenu();
        let label = runtime::wide("&Nested");
        require(
            AppendMenuW(nested_root, 1, 1, label.as_ptr()) != 0
                && AppendMenuW(nested_root, 0x800, 0, ptr::null()) != 0
                && AppendMenuW(nested_child, 8, 65537, label.as_ptr()) != 0
                && AppendMenuW(nested_child, 3, 65538, label.as_ptr()) != 0
                && AppendMenuW(nested_root, 0x10, nested_child as usize, label.as_ptr()) != 0,
            1244,
        );
        ACTION = 3;
        STEP = 0;
        require(SetTimer(owner, 1, 20, None) != 0, 1245);
        require(
            TrackPopupMenu(nested_root, 0x100, 16, 16, 0, owner, ptr::null()) == 65537 && STEP == 4,
            1246,
        );
        require(
            DestroyMenu(nested_root) != 0 && IsMenu(nested_child) == 0 && DestroyWindow(owner) != 0,
            1247,
        );
        SetLastError(0);
        require(
            IsMenu(parent) == 0 && GetMenuItemCount(parent) == -1 && GetLastError() == 1401,
            1222,
        );
    }
}
