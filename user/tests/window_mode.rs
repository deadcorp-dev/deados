//! Imported USER contracts needed by original dialogs and control instances.
use super::{require, wide};
use win32::*;
static mut SEQUENCE: u64 = 0;
static mut CHILD: Handle = core::ptr::null_mut();
static mut OLD: Option<WindowProc> = None;
static mut DIALOG_DESTROYED: u32 = 0;
static mut REENTERED: bool = false;
static mut INITIAL_FOCUS_SEEN: bool = false;
static mut FOCUS_DIALOG: Handle = core::ptr::null_mut();
static mut BUTTON_PROCEDURE: Option<WindowProc> = None;
static mut CLASS_ATOM: u16 = 0;
#[repr(C)]
struct Creation {
    parameter: *const core::ffi::c_void,
    instance: Handle,
    menu: Handle,
    parent: Handle,
    height: i32,
    width: i32,
    y: i32,
    x: i32,
    style: i32,
    title: *const u16,
    class: *const u16,
    exstyle: u32,
}
static TEMPLATE: win32::dialog::Buffer = win32::dialog::Buffer::new();
unsafe extern "system" fn initial_focus(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
) -> isize {
    unsafe {
        if message == 7 {
            require(
                GetDlgCtrlID(window) == 2 && IsWindowVisible(FOCUS_DIALOG) == 0,
                1130,
            );
            INITIAL_FOCUS_SEEN = true;
            require(EndDialog(FOCUS_DIALOG, 78) != 0, 1131);
        }
        CallWindowProcW(BUTTON_PROCEDURE, window, message, wp, lp)
    }
}
unsafe extern "system" fn initial_dialog(
    window: Handle,
    message: u32,
    wp: usize,
    _: isize,
) -> isize {
    unsafe {
        if message == WM_INITDIALOG {
            FOCUS_DIALOG = window;
            require(GetDlgCtrlID(wp as Handle) == 1, 1132);
            EnableWindow(wp as Handle, 0);
            let button = GetDlgItem(window, 2);
            let previous =
                SetWindowLongPtrW(button, -4, initial_focus as *const () as usize as isize);
            require(previous != 0, 1133);
            BUTTON_PROCEDURE = Some(core::mem::transmute::<isize, WindowProc>(previous));
            return 1;
        }
        if message == WM_PAINT {
            require(INITIAL_FOCUS_SEEN, 1134);
        }
    }
    0
}
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == 0x81 {
            let tag = (lp as *const usize).read() as isize;
            if tag == 6 {
                require(
                    (lp as *const Creation).read().class as usize == CLASS_ATOM as usize,
                    1140,
                );
            }
            require(
                GetWindowLongPtrW(window, -21) == 0 && GetWindowLongPtrW(window, 16) == 0,
                401,
            );
            SetWindowLongPtrW(window, -21, tag);
            SetWindowLongPtrW(window, 16, tag | 0x100000000);
            return isize::from(tag != 9);
        }
        let tag = GetWindowLongPtrW(window, -21);
        if message == WM_CREATE && tag == 8 {
            return -1;
        }
        if message == 0x8001 {
            return 73;
        }
        if message == WM_DESTROY || message == 0x82 {
            require(GetWindowLongPtrW(window, 16) == tag | 0x100000000, 402);
            if tag == 1 && message == WM_DESTROY {
                require(GetWindowLongPtrW(CHILD, -21) == 2, 403);
            }
            SEQUENCE = SEQUENCE * 100 + tag as u64 * 10 + if message == WM_DESTROY { 1 } else { 2 };
            if !REENTERED && (tag == 4 && message == WM_DESTROY || tag == 5 && message == 0x82) {
                REENTERED = true;
                require(DestroyWindow(window) != 0, 404);
                REENTERED = false;
            }
        }
        DefWindowProcW(window, message, wp, lp)
    }
}
unsafe extern "system" fn subclass(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    if message == 0x8001 {
        return 74;
    }
    unsafe { CallWindowProcW(OLD, window, message, wp, lp) }
}
unsafe extern "system" fn dialog_next(window: Handle, message: u32, _: usize, _: isize) -> isize {
    unsafe {
        require(GetWindowLongPtrW(window, 16) == 0x1234567887654321, 405);
        if message == 0x8002 {
            SetWindowLongPtrW(window, 0, 91);
            return 1;
        }
        if message == 0x82 {
            DIALOG_DESTROYED += 1;
        }
    }
    0
}
unsafe extern "system" fn dialog_first(window: Handle, message: u32, _: usize, lp: isize) -> isize {
    if message == WM_INITDIALOG {
        unsafe {
            require(lp == 0x5678 && GetWindowLongPtrW(window, 16) == 0, 406);
            require(
                GetWindowLongPtrW(window, 8) == dialog_first as *const () as usize as isize,
                407,
            );
            SetWindowLongPtrW(window, 16, 0x1234567887654321);
            require(
                SetWindowLongPtrW(window, 8, dialog_next as *const () as usize as isize)
                    == dialog_first as *const () as usize as isize,
                408,
            );
            require(SendMessageW(window, 0x8002, 0, 0) == 91, 409);
            require(EndDialog(window, 77) != 0, 410);
        }
    }
    0
}
pub unsafe fn check() {
    unsafe {
        let null = core::ptr::null_mut();
        let mut class = *w!("ExtraContract");
        let instance = GetModuleHandleW(core::ptr::null());
        let definition = WindowClass {
            size: core::mem::size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 30,
            instance,
            icon: null,
            cursor: null,
            background: null,
            menu_name: core::ptr::null(),
            class_name: class.as_ptr(),
            small_icon: null,
        };
        CLASS_ATOM = RegisterClassExW(&definition);
        require(CLASS_ATOM != 0, 411);
        class[0] = b'X' as u16;
        let create = |parent, tag| {
            CreateWindowExW(
                0,
                w!("ExtraContract").as_ptr(),
                w!("").as_ptr(),
                if parent == null { 0 } else { WS_CHILD },
                0,
                0,
                64,
                32,
                parent,
                null,
                instance,
                tag as *const core::ffi::c_void,
            )
        };
        let parent = create(null, 1usize);
        require(!parent.is_null(), 412);
        let mut too_long = [b'A' as u16; 257];
        too_long[256] = 0;
        let invalid = WindowClass {
            class_name: too_long.as_ptr(),
            ..definition
        };
        SetLastError(0);
        require(
            RegisterClassExW(&invalid) == 0 && GetLastError() == 87,
            1141,
        );
        CHILD = create(parent, 2);
        require(!CHILD.is_null(), 413);
        super::gdi_mode::check(parent, CHILD);
        require(GetWindowLongPtrW(parent, -6) == instance as isize, 414);
        SetLastError(0x1234);
        require(
            SetWindowLongPtrW(parent, 1, 0x1122334455667788) == 0 && GetLastError() == 0x1234,
            415,
        );
        require(
            GetWindowLongPtrW(parent, 1) == 0x1122334455667788 && GetLastError() == 0x1234,
            416,
        );
        SetLastError(0);
        require(
            GetWindowLongPtrW(parent, 23) == 0 && GetLastError() == 1413,
            417,
        );
        require(
            SetWindowLongPtrW(parent, 30, 7) == 0 && GetLastError() == 1413,
            418,
        );
        require(GetWindowLongPtrW(parent, 22) == 0, 419);
        require(
            SetWindowLongPtrW(CHILD, -12, 42) == 0 && GetDlgItem(parent, 42) == CHILD,
            420,
        );
        require(SendMessageW(parent, 0x8001, 0, 0) == 73, 421);
        let previous = SetWindowLongPtrW(parent, -4, subclass as *const () as usize as isize);
        require(previous == procedure as *const () as usize as isize, 422);
        OLD = Some(core::mem::transmute::<isize, WindowProc>(previous));
        require(SendMessageW(parent, 0x8001, 0, 0) == 74, 423);
        require(CallWindowProcW(OLD, parent, 0x8001, 0, 0) == 73, 424);
        require(DestroyWindow(parent) != 0 && SEQUENCE == 11212212, 425);
        let atom_window = CreateWindowExW(
            0,
            CLASS_ATOM as usize as *const u16,
            w!("").as_ptr(),
            0,
            0,
            0,
            64,
            32,
            null,
            null,
            instance,
            6usize as *const core::ffi::c_void,
        );
        require(
            !atom_window.is_null() && DestroyWindow(atom_window) != 0,
            1142,
        );
        require(class[0] == b'X' as u16, 1143);
        require(
            GetWindowLongPtrW(parent, 16) == 0 && GetLastError() == 1400,
            426,
        );
        SEQUENCE = 0;
        require(create(null, 9).is_null() && SEQUENCE == 92, 427);
        SEQUENCE = 0;
        require(create(null, 8).is_null() && SEQUENCE == 8182, 428);
        for (tag, expected) in [(4, 414142), (5, 51525152)] {
            let window = create(null, tag);
            SEQUENCE = 0;
            require(
                !window.is_null() && DestroyWindow(window) != 0 && SEQUENCE == expected,
                432,
            );
        }
        // The reused class gets fresh zero-filled storage on every instance.
        for _ in 0..80 {
            let window = create(null, 3);
            require(!window.is_null(), 429);
            SEQUENCE = 0;
            require(DestroyWindow(window) != 0 && SEQUENCE == 3132, 430);
        }
        let mut template = TEMPLATE.writer();
        template.dialog(
            WS_POPUP | WS_CAPTION | 0x40,
            0,
            [0, 0, 60, 30],
            &[],
            &win32::dialog::Font {
                points: 9,
                weight: 400,
                italic: 0,
                charset: 1,
                face: &w!("Selawik")[..7],
            },
        );
        require(
            DialogBoxIndirectParamW(
                instance,
                template.finish(),
                null,
                Some(dialog_first),
                0x5678,
            ) == 77
                && DIALOG_DESTROYED == 1,
            431,
        );
        let mut template = TEMPLATE.writer();
        template.dialog(
            WS_POPUP | WS_CAPTION | 0x40,
            2,
            [0, 0, 120, 35],
            &[],
            &win32::dialog::Font {
                points: 9,
                weight: 400,
                italic: 0,
                charset: 1,
                face: &w!("System")[..6],
            },
        );
        for id in 1..=2 {
            template.item(&win32::dialog::Item {
                class: 0x80,
                id,
                style: 0x50010000,
                x: 5 + (id as i16 - 1) * 55,
                y: 5,
                cx: 50,
                cy: 14,
                text: &w!("OK")[..2],
            });
        }
        require(
            DialogBoxIndirectParamW(instance, template.finish(), null, Some(initial_dialog), 0)
                == 78
                && INITIAL_FOCUS_SEEN,
            1135,
        );
    }
}
