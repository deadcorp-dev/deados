//! GUI queue, thread hook and window DC comparison. Pass k to wait for keyboard input.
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

static mut TRACE: usize = 0;
unsafe extern "system" fn filter(code: i32, _: usize, lp: isize) -> isize {
    unsafe {
        if code == 0x4001 {
            TRACE = TRACE * 10 + 1;
            (*(lp as *mut Message)).wparam += 2;
            return 1;
        }
        0
    }
}
unsafe extern "system" fn chain(code: i32, wp: usize, lp: isize) -> isize {
    unsafe {
        TRACE = TRACE * 10 + 2;
        CallNextHookEx(null_mut(), code, wp, lp)
    }
}
unsafe extern "system" fn posted(code: i32, wp: usize, lp: isize) -> isize {
    unsafe {
        if code == 0 && (*(lp as *const Message)).message == 0x8051 {
            TRACE = TRACE * 10 + wp + 3;
            (*(lp as *mut Message)).wparam += 4;
        }
        CallNextHookEx(null_mut(), code, wp, lp)
    }
}
unsafe fn queue(w: Handle) {
    unsafe {
        let tid = GetCurrentThreadId();
        let mut m = Message::new();
        let thread = usize::MAX as Handle;
        let nil = null_mut();
        let a = SetWindowsHookExW(-1, Some(filter), nil, tid);
        let b = SetWindowsHookExW(-1, Some(chain), nil, tid);
        require(!a.is_null() && !b.is_null(), 10);
        let result = CallMsgFilterW(&mut m, 0x4001);
        require(result != 0 && TRACE == 21 && m.wparam == 0, 11);
        require(
            UnhookWindowsHookEx(b) != 0 && UnhookWindowsHookEx(b) == 0,
            12,
        );
        require(
            CallMsgFilterW(&mut m, 0x4001) != 0
                && TRACE == 211
                && UnhookWindowsHookEx(a) != 0
                && CallMsgFilterW(&mut m, 0x4001) == 0,
            13,
        );
        TRACE = 0;
        let h = SetWindowsHookExW(3, Some(posted), nil, tid);
        require(!h.is_null(), 14);
        require(
            PostThreadMessageW(0xfffffffe, 0x8051, 0, 0) == 0 && GetLastError() == 1444,
            15,
        );
        require(
            PostMessageW(w, 0x8050, 74, -4) != 0 && PostThreadMessageW(tid, 0x8051, 12, -6) != 0,
            16,
        );
        require(PeekMessageW(&mut m, w, 0x8051, 0x8051, 1) == 0, 17);
        require(
            PeekMessageW(&mut m, thread, 0x8051, 0x8051, 0) != 0
                && m.window.is_null()
                && m.wparam == 16
                && m.lparam == -6
                && TRACE == 3,
            18,
        );
        require(
            GetMessageW(&mut m, thread, 0x8051, 0x8051) > 0 && m.wparam == 16 && TRACE == 34,
            19,
        );
        require(
            UnhookWindowsHookEx(h) != 0
                && PeekMessageW(&mut m, w, 0x8050, 0x8050, 1) != 0
                && m.window == w
                && m.wparam == 74
                && m.lparam == -4,
            20,
        );
        require(PeekMessageW(&mut m, nil, 0x8050, 0x8051, 1) == 0, 21);
        while PeekMessageW(&mut m, nil, 0, 0, 1) != 0 {
            DispatchMessageW(&m);
        }
        let e = CreateEventW(null(), 0, 0, null());
        require(!e.is_null(), 22);
        require(MsgWaitForMultipleObjectsEx(1, &e, 1, 8, 0) == 258, 23);
        require(PostThreadMessageW(tid, 0x8052, 12, -6) != 0, 24);
        require(MsgWaitForMultipleObjectsEx(1, &e, 0, 8, 0) == 1, 25);
        require(PeekMessageW(&mut m, thread, 0x8052, 0x8052, 0) != 0, 26);
        require(
            MsgWaitForMultipleObjectsEx(0, null(), 0, 8, 0) == 258
                && MsgWaitForMultipleObjectsEx(0, null(), 0, 8, 4) == 0,
            27,
        );
        require(SetEvent(e) != 0, 28);
        let x = MsgWaitForMultipleObjectsEx(1, &e, 0, 8, 4);
        let y = WaitForSingleObject(e, 0);
        // On Windows 26100 MWMO_INPUTAVAILABLE gives existing input priority.
        require(x == 1 && y == 0, 46);
        require(
            MsgWaitForMultipleObjectsEx(1, &e, 0, 8, 5) == 258
                && SetEvent(e) != 0
                && MsgWaitForMultipleObjectsEx(1, &e, 0, 8, 5) == 0
                && WaitForSingleObject(e, 0) == 258,
            29,
        );
        require(
            CloseHandle(e) != 0 && PeekMessageW(&mut m, thread, 0x8052, 0x8052, 1) != 0,
            30,
        );
    }
}
unsafe fn drawing(w: Handle) {
    unsafe {
        let mut r = Rect::default();
        let mut p = Point { x: 9, y: 11 };
        require(
            GetWindowRect(w, &mut r) != 0 && ClientToScreen(w, &mut p) != 0,
            31,
        );
        let dc = GetDCEx(w, null_mut(), 2);
        require(
            !dc.is_null() && SetPixel(dc, 9, 11, 0x123456) == 0x123456 && ReleaseDC(w, dc) != 0,
            32,
        );
        for outer in [GetWindowDC(w), GetDCEx(w, null_mut(), 3)] {
            require(
                !outer.is_null()
                    && GetPixel(outer, p.x - r.left, p.y - r.top) == 0x123456
                    && ReleaseDC(w, outer) != 0,
                33,
            );
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Queue test - press K\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
            background: 6usize as Handle,
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 2);
        let create = |x| {
            CreateWindowExW(
                0,
                name.as_ptr(),
                name.as_ptr(),
                0xcf0000,
                x,
                80,
                320,
                160,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        let w = create(80);
        let second = create(420);
        require(!w.is_null() && !second.is_null(), 3);
        queue(w);
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        ShowWindow(w, 4);
        ShowWindow(w, if interactive { 5 } else { 4 });
        let mut m = Message::new();
        require(ShowWindowAsync(second, 4) != 0, 4);
        require(IsWindowVisible(second) == 0, 47);
        while PeekMessageW(&mut m, null_mut(), 0, 0, 1) != 0 {
            DispatchMessageW(&m);
        }
        require(IsWindowVisible(second) != 0, 5);
        require(ShowWindowAsync(second, 0) != 0, 6);
        while PeekMessageW(&mut m, null_mut(), 0, 0, 1) != 0 {
            DispatchMessageW(&m);
        }
        require(IsWindowVisible(second) == 0, 7);
        drawing(w);
        if interactive {
            ShowWindow(second, 5);
            require(
                GetActiveWindow() == second
                    && SetActiveWindow(w) == second
                    && GetActiveWindow() == w,
                40,
            );
            require(
                BringWindowToTop(second) != 0
                    && GetActiveWindow() == second
                    && BringWindowToTop(w) != 0
                    && GetActiveWindow() == w,
                41,
            );
            require(MsgWaitForMultipleObjectsEx(0, null(), 15000, 1, 4) == 0, 42);
            require(
                GetMessageW(&mut m, w, 0x100, 0x100) > 0 && m.wparam == 75,
                43,
            );
        }
        require(DestroyWindow(second) != 0 && DestroyWindow(w) != 0, 44);
        PostQuitMessage(91);
        require(
            PeekMessageW(&mut m, null_mut(), 0x8000, 0x8001, 1) != 0
                && m.message == 18
                && m.wparam == 91,
            45,
        );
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
