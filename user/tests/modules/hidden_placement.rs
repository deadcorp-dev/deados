//! Layout before showing a popup and its child control.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering};
use win32::{
    ClientToScreen, CreateWindowExW, DefWindowProcW, DestroyWindow, ExitProcess, GetActiveWindow,
    GetFocus, GetForegroundWindow, GetLastError, GetModuleHandleW, GetWindowRect, Handle, IsWindow,
    IsWindowVisible, Point, Rect, RegisterClassW, SetFocus, SetWindowPos, WndClassW,
};

static CHANGES: AtomicU32 = AtomicU32::new(0);
const SHOW_NO_ACTIVATE: u32 = 0x653;

unsafe extern "system" fn observe(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    if message == 0x47 && CHANGES.fetch_add(1, Ordering::Relaxed) == 0 {
        // Re-enter once. A duplicate notification here would otherwise
        // allow a layout callback to recurse until it exhausted the stack.
        unsafe {
            check(
                SetWindowPos(window, null_mut(), 0, 0, 0, 0, SHOW_NO_ACTIVATE) != 0,
                30,
            );
        }
    }
    unsafe { DefWindowProcW(window, message, wp, lp) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let class = [83u16, 84, 65, 84, 73, 67, 0]; // STATIC
    let button = [66u16, 85, 84, 84, 79, 78, 0]; // BUTTON
    const SWP_NOZORDER: u32 = 4;
    unsafe {
        let popup = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x80c80000,
            0,
            0,
            100,
            80,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        check(!popup.is_null(), 1);
        let child = CreateWindowExW(
            0,
            button.as_ptr(),
            null(),
            0x50010001,
            0,
            0,
            20,
            20,
            popup,
            1 as _,
            null_mut(),
            null(),
        );
        check(!child.is_null(), 2);
        check(GetActiveWindow().is_null() && GetFocus().is_null(), 16);
        check(
            IsWindowVisible(popup) == 0 && IsWindowVisible(child) == 0,
            3,
        );

        check(
            SetWindowPos(popup, null_mut(), 350, 317, 324, 134, SWP_NOZORDER) != 0,
            4,
        );
        let mut r = Rect::default();
        check(GetWindowRect(popup, &mut r) != 0, 5);
        check(
            (r.left, r.top, r.right, r.bottom) == (350, 317, 674, 451),
            6,
        );
        check(GetActiveWindow() == popup && GetFocus() == popup, 7);

        check(
            SetWindowPos(child, null_mut(), 152, 75, 75, 23, SWP_NOZORDER) != 0,
            8,
        );
        let mut p = Point { x: 152, y: 75 };
        check(ClientToScreen(popup, &mut p) != 0, 9);
        check(GetWindowRect(child, &mut r) != 0, 10);
        check(
            (r.left, r.top, r.right, r.bottom) == (p.x, p.y, p.x + 75, p.y + 23),
            11,
        );
        check(GetActiveWindow() == popup && GetFocus() == popup, 12);
        check(
            IsWindowVisible(popup) == 0 && IsWindowVisible(child) == 0,
            13,
        );
        check(GetForegroundWindow() != popup, 17);
        check(SetFocus(null_mut()) == popup, 18);
        check(GetFocus().is_null() && GetActiveWindow() == popup, 19);
        check(DestroyWindow(popup) != 0 && IsWindow(child) == 0, 14);
        check(
            SetWindowPos(child, null_mut(), 0, 0, 10, 10, SWP_NOZORDER) == 0,
            15,
        );
        check(GetLastError() == 1400, 20);
        check(GetActiveWindow().is_null() && GetFocus().is_null(), 21);

        // A separate popup shown at HWND_TOP without activation.
        let name = [80u16, 111, 115, 0];
        let class = WndClassW {
            procedure: Some(observe),
            instance: GetModuleHandleW(null()),
            class_name: name.as_ptr(),
            ..Default::default()
        };
        check(RegisterClassW(&class) != 0, 28);
        let other = CreateWindowExW(
            0,
            name.as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            16,
            16,
            null_mut(),
            null_mut(),
            class.instance,
            null(),
        );
        check(!other.is_null(), 22);
        CHANGES.store(0, Ordering::Relaxed);
        for _ in 0..3 {
            check(
                SetWindowPos(other, null_mut(), 0, 0, 0, 0, SHOW_NO_ACTIVATE) != 0,
                23,
            );
        }
        check(CHANGES.load(Ordering::Relaxed) == 1, 29);
        check(
            IsWindowVisible(other) != 0 && GetForegroundWindow() != other,
            24,
        );
        check(GetActiveWindow().is_null() && GetFocus().is_null(), 25);
        check(
            GetWindowRect(other, &mut r) != 0 && (r.right - r.left, r.bottom - r.top) == (16, 16),
            26,
        );
        check(DestroyWindow(other) != 0 && IsWindow(other) == 0, 27);
        ExitProcess(0)
    }
}
