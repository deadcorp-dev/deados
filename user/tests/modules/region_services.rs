//! GDI region and USER window clipping comparison. Pass k for guest input.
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
unsafe fn paint(w: Handle) {
    unsafe {
        let dc = GetDC(w);
        let color = 0x663311;
        let brush = CreateBrushIndirect(&LogBrush {
            style: 0,
            color,
            hatch: 0,
        });
        require(!dc.is_null() && !brush.is_null(), 10);
        let mut out = LogBrush::default();
        let size = size_of::<LogBrush>() as i32;
        require(
            GetObjectW(brush, 0, null_mut()) == size
                && GetObjectW(brush, size, (&raw mut out).cast()) == size
                && out.style == 0
                && out.color == color,
            11,
        );
        let a = CreateRectRgn(10, 10, 110, 66);
        let b = CreateRectRgnIndirect(&Rect {
            left: 30,
            top: 25,
            right: 90,
            bottom: 50,
        });
        let c = CreateRectRgn(0, 0, 0, 0);
        require(
            !a.is_null() && !b.is_null() && !c.is_null() && OffsetRgn(c, 1, 1) == 1,
            12,
        );
        require(
            CombineRgn(c, a, b, 1) == 2 && CombineRgn(c, c, a, 2) == 2,
            13,
        );
        require(CombineRgn(c, a, b, 4) == 3 && OffsetRgn(c, 2, 2) == 3, 14);
        require(
            SetPixel(dc, 53, 32, 0xffffff) == 0xffffff
                && FillRgn(dc, c, brush) != 0
                && GetPixel(dc, 15, 15) == color
                && GetPixel(dc, 53, 32) == 0xffffff,
            15,
        );
        require(
            CombineRgn(c, a, a, 3) == 1 && CombineRgn(c, a, null_mut(), 5) == 2,
            16,
        );
        let poly = [
            Point { x: 120, y: 10 },
            Point { x: 200, y: 10 },
            Point { x: 160, y: 65 },
            Point { x: 150, y: 21 },
            Point { x: 170, y: 21 },
            Point { x: 160, y: 40 },
        ];
        let counts = [3, 3];
        for mode in [1, 2] {
            let shape = CreatePolyPolygonRgn(poly.as_ptr(), counts.as_ptr(), 2, mode);
            require(!shape.is_null() && OffsetRgn(shape, 0, 0) == 3, 17);
            require(
                SetPixel(dc, 160, 29, 0xffffff) == 0xffffff
                    && FillRgn(dc, shape, brush) != 0
                    && GetPixel(dc, 160, 15) == color
                    && GetPixel(dc, 160, 29) == if mode == 1 { 0xffffff } else { color },
                18,
            );
            require(DeleteObject(shape) != 0, 19);
        }
        for h in [a, b, c, brush] {
            require(DeleteObject(h) != 0, 20)
        }
        require(ReleaseDC(w, dc) != 0, 21);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Region test\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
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
            320,
            160,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!w.is_null(), 3);
        let output = CreateRectRgn(0, 0, 0, 0);
        let region = CreateRectRgn(0, 0, 230, 110);
        require(
            GetWindowRgn(w, output) == 0
                && SetWindowRgn(w, region, 1) != 0
                && GetWindowRgn(w, output) == 2,
            4,
        );
        let copy = CreateRectRgn(0, 0, 230, 110);
        require(
            CombineRgn(output, output, copy, 3) == 1 && DeleteObject(copy) != 0,
            5,
        );
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        ShowWindow(w, 4);
        ShowWindow(w, if interactive { 5 } else { 4 });
        let mut msg = Message::new();
        if interactive {
            SetFocus(w);
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&msg);
                if msg.window == w && msg.message == 15 {
                    break;
                }
            }
            require(
                WindowFromPoint(Point { x: 110, y: 120 }) == w
                    && WindowFromPoint(Point { x: 345, y: 120 }) != w,
                6,
            );
        }
        paint(w);
        if interactive {
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == 0x100 && msg.wparam == 75 {
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
        require(
            SetWindowRgn(w, null_mut(), 1) != 0 && GetWindowRgn(w, output) == 0,
            7,
        );
        require(DeleteObject(output) != 0 && DestroyWindow(w) != 0, 8);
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
