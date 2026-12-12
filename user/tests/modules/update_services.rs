//! USER painting, system menus and parenting checks. Pass k for guest inspection.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut a = [0; N];
    let mut i = 0;
    while i < N {
        a[i] = s[i] as u16;
        i += 1;
    }
    a
}
static mut ERASES: u32 = 0;
static mut COUNT: u32 = 0;
static mut BOUNDS: Rect = Rect {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};
unsafe extern "system" fn paint(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x14 {
            ERASES += 1;
            require(ERASES < 8, 43);
            GetUpdateRect(w, null_mut(), 1);
            return 1;
        }
        if msg != 15 {
            return DefWindowProcW(w, msg, wp, lp);
        }
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(w, &mut ps);
        require(!dc.is_null() && GetUpdateRect(w, null_mut(), 0) == 0, 40);
        COUNT += 1;
        BOUNDS = ps.paint;
        let b = CreateSolidBrush(if COUNT == 1 { 0x904411 } else { 0x1188cc });
        require(
            !b.is_null() && FillRect(dc, &ps.paint, b) != 0 && DeleteObject(b) != 0,
            41,
        );
        require(EndPaint(w, &ps) != 0, 42);
        0
    }
}
unsafe fn verify(w: Handle, instance: Handle, name: *const u16, interactive: bool) {
    unsafe {
        let nil = null_mut();
        let d = GetDesktopWindow();
        let mut r = Rect::default();
        require(
            !d.is_null()
                && d == GetDesktopWindow()
                && IsWindow(d) != 0
                && GetClientRect(d, &mut r) != 0
                && r.right >= GetSystemMetrics(0)
                && r.bottom >= GetSystemMetrics(1),
            10,
        );
        let id = GetCurrentThreadId();
        require(
            ReplyMessage(7) == 0
                && AttachThreadInput(id, id, 1) == 0
                && AttachThreadInput(id, 0, 1) == 0,
            11,
        );
        if interactive {
            require(MessageBeep(u32::MAX) != 0, 12);
        }
        let menu = GetSystemMenu(w, 0);
        require(
            IsMenu(menu) != 0
                && menu == GetSystemMenu(w, 0)
                && GetMenuItemCount(menu) >= 6
                && GetMenuState(menu, 0xf060, 0) != u32::MAX,
            13,
        );
        require(
            EnableMenuItem(menu, 0xf060, 1) != u32::MAX && GetMenuState(menu, 0xf060, 0) & 3 != 0,
            14,
        );
        require(
            GetSystemMenu(w, 1).is_null()
                && IsMenu(menu) == 0
                && GetMenuState(GetSystemMenu(w, 0), 0xf060, 0) & 3 == 0,
            15,
        );
        let child = |x| {
            CreateWindowExW(
                0,
                name,
                null(),
                0x40000000,
                x,
                10,
                40,
                22,
                w,
                nil,
                instance,
                null(),
            )
        };
        let one = child(12);
        let two = child(80);
        let mut before = Rect::default();
        require(
            !one.is_null() && !two.is_null() && GetWindowRect(one, &mut before) != 0,
            16,
        );
        require(
            SetParent(one, two) == w && GetParent(one) == two && IsChild(two, one) != 0,
            17,
        );
        require(
            GetWindowRect(one, &mut r) != 0
                && r.left == before.left + 80
                && r.top == before.top + 10,
            18,
        );
        require(SetParent(two, one).is_null() && GetParent(two) == w, 19);
        require(
            SetParent(one, w) == two
                && DestroyWindow(two) != 0
                && IsWindow(one) != 0
                && DestroyWindow(one) != 0,
            20,
        );
        let a = Rect {
            left: 12,
            top: 12,
            right: 116,
            bottom: 90,
        };
        let b = Rect {
            left: 135,
            top: 12,
            right: 238,
            bottom: 90,
        };
        let region = CreateRectRgn(0, 0, 1, 1);
        require(
            ValidateRect(w, null()) != 0
                && GetUpdateRect(w, &mut r, 0) == 0
                && GetUpdateRgn(w, region, 0) == 1,
            21,
        );
        ERASES = 0;
        require(
            InvalidateRect(w, &b, 1) != 0 && GetUpdateRect(w, null_mut(), 1) != 0 && ERASES == 1,
            30,
        );
        require(
            GetUpdateRect(w, null_mut(), 1) != 0 && ERASES == 1 && ValidateRect(w, null()) != 0,
            31,
        );
        COUNT = 0;
        require(
            InvalidateRect(w, &a, 0) != 0
                && InvalidateRect(w, &b, 0) != 0
                && GetUpdateRgn(w, region, 0) == 3,
            22,
        );
        require(
            GetUpdateRect(w, &mut r, 0) != 0
                && r.left == 12
                && r.right == 238
                && ValidateRect(w, &b) != 0,
            23,
        );
        require(
            GetUpdateRgn(w, region, 0) == 2
                && GetUpdateRect(w, &mut r, 0) != 0
                && r.left == 12
                && r.right == 116,
            24,
        );
        require(
            UpdateWindow(w) != 0
                && COUNT == 1
                && BOUNDS.left == 12
                && BOUNDS.right == 116
                && GetUpdateRect(w, null_mut(), 0) == 0,
            25,
        );
        require(
            UpdateWindow(w) != 0
                && COUNT == 1
                && RedrawWindow(w, &b, nil, 0x105) != 0
                && COUNT == 2
                && BOUNDS.left == 135
                && BOUNDS.right == 238,
            26,
        );
        require(
            RedrawWindow(w, null(), region, 1) != 0
                && GetUpdateRect(w, &mut r, 0) != 0
                && r.left == 12
                && r.right == 116,
            27,
        );
        require(
            ValidateRect(w, null()) != 0 && DeleteObject(region) != 0,
            28,
        );
        let mut msg = Message::new();
        require(PeekMessageW(&mut msg, w, 15, 15, 0) == 0, 29);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Update test - press K\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(paint),
            background: 6usize as Handle,
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 2);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0xcf0000,
            80,
            80,
            320,
            160,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!w.is_null(), 3);
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        ShowWindow(w, 4);
        ShowWindow(w, if interactive { 5 } else { 4 });
        let mut m = Message::new();
        while PeekMessageW(&mut m, null_mut(), 0, 0, 1) != 0 {
            DispatchMessageW(&m);
        }
        verify(w, instance, name.as_ptr(), interactive);
        let menu = GetSystemMenu(w, 0);
        if interactive {
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                if m.message == 0x100 && m.wparam == 75 {
                    break;
                }
                DispatchMessageW(&m);
            }
        }
        require(DestroyWindow(w) != 0 && IsMenu(menu) == 0, 6);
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
