//! USER32 and GDI32 DC, property and local send comparison. Pass k for guest input.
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
unsafe extern "system" fn finished(_: Handle, message: u32, data: usize, result: isize) {
    if message == 0x8041 {
        unsafe { (data as *mut isize).write(result) }
    }
}
unsafe extern "system" fn proc(w: Handle, message: u32, wp: usize, lp: isize) -> isize {
    if message == 0x8041 {
        return (wp as isize).wrapping_add(lp);
    }
    if message == 0x8042 {
        unsafe { (lp as *mut usize).write(wp) };
        return 0;
    }
    unsafe { DefWindowProcW(w, message, wp, lp) }
}
unsafe fn messages(w: Handle) {
    unsafe {
        let mut value = 0usize;
        require(
            SendNotifyMessageW(w, 0x8042, 345, (&raw mut value) as isize) != 0 && value == 345,
            10,
        );
        require(
            SendMessageTimeoutW(w, 0x8041, 13, -16, 2, 100, &mut value) != 0
                && value == (-3isize) as usize,
            11,
        );
        let mut result = 0isize;
        require(
            SendMessageCallbackW(w, 0x8041, 5, 7, Some(finished), (&raw mut result) as usize) != 0
                && result == 12,
            12,
        );
        require(
            SendNotifyMessageW(w, 12, 0, wide(b"Rejected\0").as_ptr() as isize) == 0
                && GetLastError() == 1159,
            13,
        );
        let name = wide(b"DeadOS.Test.Data.Painted\0");
        let key = b"deados.test.data.painted\0";
        let cookie = (usize::MAX - 77) as Handle;
        require(
            SetPropA(w, key.as_ptr(), cookie) != 0 && GetPropW(w, name.as_ptr()) == cookie,
            14,
        );
        require(
            SetPropW(w, name.as_ptr(), w) != 0
                && RemovePropA(w, key.as_ptr()) == w
                && GetPropW(w, name.as_ptr()).is_null(),
            15,
        );
        let atom = 234usize as *const u16;
        require(
            SetPropW(w, atom, cookie) != 0 && RemovePropW(w, atom) == cookie,
            16,
        );
        require(SetPropW(w, name.as_ptr(), cookie) != 0, 17);
    }
}
unsafe fn draw(w: Handle) {
    unsafe {
        let dc = GetDC(w);
        require(!dc.is_null(), 20);
        let color = 0x663311;
        require(GetNearestColor(dc, color) == color, 21);
        require(
            SetPixel(dc, 5, 5, color) == color && GetPixel(dc, 5, 5) == color,
            22,
        );
        require(
            GetPixel(dc, -1, 0) == u32::MAX && SetPixel(dc, -1, 0, color) == u32::MAX,
            23,
        );
        let mut r = Rect {
            left: 10,
            top: 10,
            right: 230,
            bottom: 72,
        };
        require(
            DrawFocusRect(dc, &r) != 0 && DrawFocusRect(dc, &r) != 0 && GetPixel(dc, 5, 5) == color,
            24,
        );
        let mut a = Size::default();
        let mut u = Size::default();
        let s = b"Single line\0";
        require(
            GetTextExtentPoint32A(dc, s.as_ptr(), 11, &mut a) != 0
                && GetTextExtentPoint32W(dc, wide(s).as_ptr(), 11, &mut u) != 0
                && a == u
                && a.width > 0,
            25,
        );
        require(SetRectEmpty(&mut r) != 0 && r == Rect::default(), 26);
        require(
            DrawTextA(dc, s.as_ptr(), -1, &mut r, 0x420) > 0
                && r.right == a.width
                && r.bottom == a.height,
            27,
        );
        SetRect(&mut r, 40, 19, 216, 60);
        require(DrawTextA(dc, s.as_ptr(), 11, &mut r, 0x20) > 0, 28);
        let mut dib = [0u32; 282];
        dib[..5].copy_from_slice(&[40, 16, 32, 0x00200001, 0]);
        dib[10..266].fill(0xff204080);
        let icon = CreateIconFromResourceEx(dib.as_mut_ptr().cast(), 1128, 1, 0x30000, 16, 16, 0);
        require(!icon.is_null(), 29);
        require(
            DrawIconEx(dc, 16, 18, icon, 16, 16, 0, null_mut(), 3) != 0
                && GetPixel(dc, 18, 20) == 0x804020,
            30,
        );
        require(
            DestroyIcon(icon) != 0 && DrawIconEx(dc, 16, 18, icon, 16, 16, 0, null_mut(), 3) == 0,
            31,
        );
        SetRect(&mut r, 10, 10, 210, 47);
        require(DrawFocusRect(dc, &r) != 0, 32);
        require(ReleaseDC(w, dc) != 0, 33);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Drawing test\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(proc),
            background: 6usize as Handle,
            ..Default::default()
        };
        require(RegisterClassW(&class) != 0, 2);
        let w = CreateWindowExW(
            8,
            name.as_ptr(),
            name.as_ptr(),
            0xcf0000,
            80,
            80,
            260,
            125,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!w.is_null(), 3);
        messages(w);
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        ShowWindow(w, 4);
        ShowWindow(w, if interactive { 5 } else { 4 });
        if interactive {
            SetFocus(w);
        }
        let mut msg = Message::new();
        if interactive {
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&msg);
                if msg.window == w && msg.message == 15 {
                    break;
                }
            }
        }
        draw(w);
        if interactive {
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 75 {
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
        require(
            DestroyWindow(w) != 0
                && GetPropW(w, wide(b"DeadOS.Test.Data.Painted\0").as_ptr()).is_null(),
            34,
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
