//! USER32 window, monitor and dialog comparison. A trailing k enables guest input.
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
unsafe fn geometry() {
    unsafe {
        let mut r = Rect::default();
        let mut s = Rect::default();
        require(
            SetRect(&mut r, -4, 2, 12, 10) != 0
                && CopyRect(&mut s, &r) != 0
                && EqualRect(&r, &s) != 0,
            10,
        );
        require(
            PtInRect(&r, Point { x: -4, y: 2 }) != 0 && PtInRect(&r, Point { x: 12, y: 2 }) == 0,
            11,
        );
        require(
            OffsetRect(&mut r, 6, -1) != 0
                && InflateRect(&mut r, 1, 3) != 0
                && r == Rect {
                    left: 1,
                    top: -2,
                    right: 19,
                    bottom: 12,
                }
                && EqualRect(&r, &s) == 0,
            12,
        );
        let mon = MonitorFromPoint(Point::default(), 0);
        require(!mon.is_null() && MonitorFromRect(&r, 0) == mon, 13);
        let off = Point {
            x: 100000,
            y: 100000,
        };
        require(
            MonitorFromPoint(off, 0).is_null() && MonitorFromPoint(off, 1) == mon,
            14,
        );
        let mut w = MonitorInfoExW::default();
        w.info.size = size_of::<MonitorInfoExW>() as u32;
        let mut a = MonitorInfoExA::default();
        a.info.size = size_of::<MonitorInfoExA>() as u32;
        require(
            GetMonitorInfoW(mon, &mut w.info) != 0 && GetMonitorInfoA(mon, &mut a.info) != 0,
            15,
        );
        require(
            w.info.flags == 1
                && w.info.monitor == a.info.monitor
                && w.info.work == a.info.work
                && w.info.work.bottom <= w.info.monitor.bottom
                && w.device[0] != 0
                && w.device[0] == a.device[0] as u16,
            16,
        );
        require(
            GetMonitorInfoW(null_mut(), &mut w.info) == 0 && GetLastError() == 1461,
            17,
        );
        w.info.size = 39;
        require(GetMonitorInfoW(mon, &mut w.info) == 0, 18);
    }
}
unsafe fn strings() {
    unsafe {
        let name = wide(b"DeadOS.UserTest.Registered.42\0");
        let id = RegisterWindowMessageW(name.as_ptr());
        require(
            (0xc000..=0xffff).contains(&id)
                && RegisterWindowMessageA(b"deados.usertest.registered.42\0".as_ptr()) == id
                && RegisterClipboardFormatW(name.as_ptr()) == id,
            20,
        );
        require(RegisterWindowMessageW(wide(b"#135\0").as_ptr()) == 135, 21);
        let mut bytes = *b"a\xe9\0z!";
        let p = bytes.as_mut_ptr();
        require(
            CharNextA(p) == p.add(1)
                && CharPrevA(p, p.add(1)) == p
                && CharNextA(p.add(2)) == p.add(2),
            22,
        );
        require(CharUpperBuffA(p, 4) == 4 && &bytes == b"A\xc9\0Z!", 23);
        let mut units = [97, 0x301, 0x302, 98, 0, 233, 0];
        let p = units.as_mut_ptr();
        require(
            CharNextW(p) == p.add(3) && CharPrevW(p, p.add(3)) == p && CharPrevW(p, p) == p,
            24,
        );
        require(
            CharUpperBuffW(p, 6) == 6 && units[5] == 201 && units[3] == 66,
            25,
        );
        require(
            CharLowerBuffW(p, 6) == 6
                && units[5] == 233
                && CharUpperW(p) == p
                && units[0] == 65
                && units[5] == 233
                && CharUpperW(97usize as _) as usize == 65,
            26,
        );
        let mut buf = [0xaa; 8];
        require(
            LoadStringA(GetModuleHandleW(null()), 77, buf.as_mut_ptr(), 5) == 4
                && &buf[..6] == b"Dial\0\xaa",
            27,
        );
    }
}
unsafe extern "system" fn count_child(_: Handle, data: isize) -> i32 {
    unsafe {
        *(data as *mut i32) += 1;
    }
    1
}
unsafe extern "system" fn find_window(w: Handle, data: isize) -> i32 {
    let target = data as *mut Handle;
    if unsafe { target.read() } == w {
        unsafe { target.write(null_mut()) };
    }
    1
}
unsafe fn controls(w: Handle, instance: Handle, interactive: bool) {
    unsafe {
        let text = CreateWindowExW(
            0,
            wide(b"Static\0").as_ptr(),
            wide(b"Amount\0").as_ptr(),
            0x50000000,
            16,
            16,
            200,
            24,
            w,
            41usize as Handle,
            instance,
            null(),
        );
        let button = CreateWindowExW(
            0,
            wide(b"Button\0").as_ptr(),
            wide(b"Include tax\0").as_ptr(),
            0x50000003,
            16,
            52,
            170,
            28,
            w,
            42usize as Handle,
            instance,
            null(),
        );
        require(!text.is_null() && !button.is_null(), 40);
        require(
            IsChild(w, button) != 0
                && IsChild(w, w) == 0
                && GetParent(text) == w
                && GetAncestor(button, 1) == w
                && GetAncestor(button, 2) == w,
            41,
        );
        let p = Point { x: 17, y: 53 };
        require(
            ChildWindowFromPoint(w, p) == button && IsWindowEnabled(button) != 0,
            42,
        );
        EnableWindow(button, 0);
        require(
            IsWindowEnabled(button) == 0 && ChildWindowFromPointEx(w, p, 2) == w,
            43,
        );
        EnableWindow(button, 1);
        let mut origin = Point::default();
        let mut pt = p;
        require(
            ClientToScreen(w, &mut origin) != 0
                && ClientToScreen(w, &mut pt) != 0
                && pt.x == origin.x + 17
                && pt.y == origin.y + 53,
            44,
        );
        let mut coords = [Point::default(), Point { x: 2, y: 3 }];
        require(
            MapWindowPoints(button, w, coords.as_mut_ptr(), 2) == (52 << 16) | 16
                && coords[1] == Point { x: 18, y: 55 },
            45,
        );
        require(
            ScreenToClient(button, &mut pt) != 0 && pt == Point { x: 1, y: 1 },
            46,
        );
        let mut count = 0i32;
        EnumChildWindows(w, Some(count_child), (&raw mut count) as isize);
        let mut target = w;
        require(
            count == 2
                && EnumThreadWindows(
                    GetCurrentThreadId(),
                    Some(find_window),
                    (&raw mut target) as isize,
                ) != 0
                && target.is_null(),
            47,
        );
        require(
            CheckDlgButton(w, 42, 1) != 0
                && IsDlgButtonChecked(w, 42) == 1
                && SendDlgItemMessageA(w, 42, 0xf0, 0, 0) == 1,
            48,
        );
        SendDlgItemMessageW(w, 42, 0xf1, 0, 0);
        require(IsDlgButtonChecked(w, 42) == 0, 49);
        let mut u = [0xaaaa; 24];
        let mut a = [0xaa; 24];
        require(
            SetDlgItemTextA(w, 41, b"Caf\xe9\0".as_ptr()) != 0
                && GetDlgItemTextW(w, 41, u.as_mut_ptr(), 5) == 4
                && u[..6] == [67, 97, 102, 233, 0, 0xaaaa],
            50,
        );
        require(
            GetDlgItemTextA(w, 41, a.as_mut_ptr(), 4) == 3 && &a[..5] == b"Caf\0\xaa",
            51,
        );
        require(
            SetWindowTextA(text, b"Caf\xe9\0".as_ptr()) != 0
                && GetWindowTextA(text, a.as_mut_ptr(), 5) == 4
                && &a[..5] == b"Caf\xe9\0",
            52,
        );
        require(
            SendMessageA(text, 0xc, 0, b"Text\0".as_ptr() as isize) != 0
                && SendMessageA(text, 0xd, 6, a.as_mut_ptr() as isize) == 4
                && &a[..5] == b"Text\0",
            53,
        );
        let mut ok = 0;
        require(
            SetDlgItemInt(w, 41, u32::MAX, 0) != 0
                && GetDlgItemInt(w, 41, &mut ok, 0) == u32::MAX
                && ok != 0,
            54,
        );
        require(
            SetDlgItemInt(w, 41, (-42i32) as u32, 1) != 0
                && GetDlgItemInt(w, 41, &mut ok, 1) as i32 == -42
                && ok != 0,
            55,
        );
        require(
            SetDlgItemTextW(w, 41, wide(b"  712x\0").as_ptr()) != 0
                && GetDlgItemInt(w, 41, &mut ok, 0) == 712
                && ok == 0,
            56,
        );
        require(
            SetDlgItemTextA(w, 41, b"4294967296\0".as_ptr()) != 0
                && GetDlgItemInt(w, 41, &mut ok, 0) == 0
                && ok == 0,
            57,
        );
        require(
            SetDlgItemTextW(w, 99, wide(b"missing\0").as_ptr()) == 0 && GetLastError() == 1421,
            58,
        );
        if interactive {
            SetDlgItemTextA(w, 41, b"Amount: 42\0".as_ptr());
            CheckDlgButton(w, 42, 1);
            ShowWindow(w, 5);
            SetFocus(w);
            require(GetActiveWindow() == w, 61);
            let mut msg = Message::new();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 75 {
                    require(
                        GetMessagePos()
                            == (msg.point.x as u16 as u32 | ((msg.point.y as u32) << 16)),
                        62,
                    );
                    let mut hit = p;
                    require(
                        ClientToScreen(w, &mut hit) != 0 && WindowFromPoint(hit) == button,
                        63,
                    );
                    break;
                }
                DispatchMessageW(&msg);
            }
            require(
                MessageBoxA(w, b"Amount: 42\0".as_ptr(), b"Summary\0".as_ptr(), 0) == 1,
                64,
            );
        }
        require(
            DestroyWindow(w) != 0
                && IsWindow(w) == 0
                && IsWindow(button) == 0
                && IsChild(w, text) == 0,
            65,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        geometry();
        strings();
        let name = wide(b"UserServices\0");
        let instance = GetModuleHandleW(null());
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
            window_extra: 8,
            background: 6usize as Handle,
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 30);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            wide(b"Order details\0").as_ptr(),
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
        require(
            !w.is_null() && IsWindow(w) != 0 && IsWindowUnicode(w) != 0,
            31,
        );
        require(
            MonitorFromWindow(w, 0) == MonitorFromPoint(Point::default(), 0),
            32,
        );
        let mut a = [0xaa; 16];
        let mut u = [0xaaaa; 16];
        require(
            GetClassNameW(w, u.as_mut_ptr(), 16) == 12
                && u[..13] == name
                && GetClassNameA(w, a.as_mut_ptr(), 5) == 4
                && &a[..6] == b"User\0\xaa",
            33,
        );
        require(
            SetWindowLongW(w, 4, 0x12345678) == 0
                && SetWindowLongA(w, 0, -1) == 0
                && GetWindowLongW(w, 4) == 0x12345678
                && GetWindowLongW(w, 0) == -1,
            34,
        );
        SetLastError(0);
        require(GetWindowLongW(w, 5) == 0 && GetLastError() == 1413, 35);
        require(GetCursorPos(&mut Point::default()) != 0, 36);
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1);
        }
        controls(w, instance, *end.sub(1) == 107);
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
