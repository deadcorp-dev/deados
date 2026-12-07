//! Standard Shell32 ordinal entry and explicit DeadOS options use the same UI.
use super::require;
use core::ptr;
use win32::shell32::{RunDialogOptions, RunFileDlg, SHRunDialogW};
use win32::*;
static mut MODE: u32 = 0;
static mut TICKS: u32 = 0;
static mut NOTIFICATIONS: u32 = 0;
static mut DIALOG: Handle = ptr::null_mut();
#[repr(C)]
struct Validate {
    window: Handle,
    id: usize,
    code: u32,
    file: *const u16,
    directory: *const u16,
    show: i32,
}
unsafe fn equals(pointer: *const u16, text: &str) -> bool {
    if pointer.is_null() {
        return false;
    }
    unsafe {
        text.encode_utf16()
            .chain([0])
            .enumerate()
            .all(|(i, u)| pointer.add(i).read() == u)
    }
}
unsafe fn text(window: Handle, expected: &str) -> bool {
    let mut buffer = [0; 128];
    unsafe {
        let n = GetWindowTextW(window, buffer.as_mut_ptr(), 128);
        n >= 0
            && buffer[..n as usize]
                .iter()
                .copied()
                .eq(expected.encode_utf16())
    }
}
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == 0x4e {
            let value = &*(lp as *const Validate);
            require(
                value.window == DIALOG
                    && value.id == 0
                    && value.code == (-510i32) as u32
                    && value.show == 1,
                1320,
            );
            require(
                equals(value.file, "C:\\Windows\\System32\\winver.exe")
                    && equals(value.directory, "C:\\Windows\\System32"),
                1321,
            );
            NOTIFICATIONS += 1;
            return if NOTIFICATIONS == 1 { 2 } else { 1 };
        }
        if message == WM_TIMER {
            TICKS += 1;
            require(TICKS < 4, 1322);
            let mut dialog = GetFocus();
            while !dialog.is_null() && GetWindowLongPtrW(dialog, -16) as u32 & WS_CHILD != 0 {
                dialog = GetWindowLongPtrW(dialog, -8) as Handle;
            }
            require(
                !dialog.is_null()
                    && dialog != window
                    && GetWindowLongPtrW(dialog, -8) as Handle == window,
                1323,
            );
            DIALOG = dialog;
            require(
                IsWindowVisible(GetDlgItem(dialog, 101)) == 0 && text(dialog, "Run service probe"),
                1324,
            );
            if MODE == 1 {
                require(
                    GetWindowTextLengthW(GetDlgItem(dialog, 100)) == 0
                        && IsWindowVisible(GetDlgItem(dialog, 102)) != 0,
                    1325,
                );
                KillTimer(window, 1);
                SendMessageW(dialog, WM_COMMAND, 2, 0);
            } else {
                require(
                    IsWindowVisible(GetDlgItem(dialog, 102)) == 0
                        && text(GetDlgItem(dialog, 102), "Shared description"),
                    1326,
                );
                if TICKS == 1 {
                    require(
                        text(GetDlgItem(dialog, 100), "%WINDIR%\\System32\\winver.exe"),
                        1327,
                    );
                }
                SendMessageW(dialog, WM_COMMAND, 1, 0);
                if NOTIFICATIONS == 2 {
                    KillTimer(window, 1);
                }
            }
            return 0;
        }
        DefWindowProcW(window, message, wp, lp)
    }
}
pub unsafe fn check() {
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let name = runtime::wide("ShellRunProbe");
        let class = WindowClass {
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
        require(RegisterClassExW(&class) != 0, 1300);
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
        require(!owner.is_null(), 1301);
        let title = runtime::wide("Run service probe");
        let description = runtime::wide("Shared description");
        MODE = 1;
        TICKS = 0;
        require(SetTimer(owner, 1, 20, None) != 0, 1302);
        // This declaration produces a real import by ordinal 61.
        RunFileDlg(
            owner,
            ptr::null_mut(),
            ptr::null(),
            title.as_ptr(),
            description.as_ptr(),
            3,
        );
        require(TICKS == 1, 1303);
        let initial = runtime::wide("%WINDIR%\\System32\\winver.exe");
        let mut options = RunDialogOptions {
            size: size_of::<RunDialogOptions>() as u32,
            flags: 15,
            owner,
            icon: ptr::null_mut(),
            directory: ptr::null(),
            title: title.as_ptr(),
            description: description.as_ptr(),
            initial_command: initial.as_ptr(),
        };
        MODE = 2;
        TICKS = 0;
        NOTIFICATIONS = 0;
        require(SetTimer(owner, 1, 20, None) != 0, 1304);
        require(
            SHRunDialogW(&options) == 0 && TICKS == 2 && NOTIFICATIONS == 2,
            1305,
        );
        options.size = 0;
        require(SHRunDialogW(&options) == -1 && GetLastError() == 87, 1306);
        options.size = size_of::<RunDialogOptions>() as u32;
        options.flags = 0x80000000;
        require(SHRunDialogW(&options) == -1 && GetLastError() == 50, 1307);
        options.flags = 0;
        options.owner = 0xdeadusize as Handle;
        require(SHRunDialogW(&options) == -1 && GetLastError() == 6, 1308);
        require(DestroyWindow(owner) != 0, 1309);
    }
}
