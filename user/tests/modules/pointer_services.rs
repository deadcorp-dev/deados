//! Cursor and notification checks. Pass k only inside the guest to move the pointer.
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

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let nil = null_mut();
        let instance = GetModuleHandleW(null());
        let arrow = LoadCursorW(nil, 32512usize as _);
        let cross = LoadCursorW(nil, 32515usize as _);
        require(
            !arrow.is_null()
                && !cross.is_null()
                && arrow != cross
                && LoadCursorW(nil, 32512usize as _) == arrow,
            10,
        );
        require(LoadCursorW(instance, 1234usize as _).is_null(), 11);
        let cursor = LoadImageW(nil, 32644usize as _, 2, 0, 0, 0x40);
        require(cursor.is_null() && GetLastError() == 1814, 12);
        let cursor = LoadImageW(nil, 32644usize as _, 2, 0, 0, 0x8040);
        require(!cursor.is_null(), 40);
        let mem = CreateCompatibleDC(nil);
        let mask = CreateCompatibleBitmap(mem, 16, 16);
        let mut pixels = null_mut();
        let color = CreateDIBSection(
            mem,
            &BitmapInfoHeader::top_down_32(16, 16),
            0,
            &mut pixels,
            nil,
            0,
        );
        require(!mask.is_null() && !color.is_null() && !pixels.is_null(), 41);
        for i in 0..256 {
            pixels
                .cast::<u32>()
                .add(i)
                .write(if i % 17 == 0 { 0xffffffff } else { 0xff000000 });
        }
        let custom = CreateIconIndirect(&IconInfo {
            icon: 0,
            x_hotspot: 2,
            y_hotspot: 2,
            mask,
            color,
        });
        require(
            !custom.is_null()
                && DeleteObject(color) != 0
                && DeleteObject(mask) != 0
                && DeleteDC(mem) != 0,
            42,
        );
        require(DestroyCursor(custom) != 0 && DestroyCursor(custom) == 0, 43);
        let icon = LoadIconW(nil, 32512usize as _);
        require(
            !icon.is_null() && icon == LoadIconW(nil, 32512usize as _),
            13,
        );
        let small = LoadImageW(nil, 32512usize as _, 1, 16, 16, 0x8000);
        require(!small.is_null(), 14);
        let count = ShowCursor(0);
        require(ShowCursor(1) == count + 1, 15);
        let name = wide(b"Mouse tracking - press K\0");
        let class = WndClassW {
            class_name: name.as_ptr(),
            instance,
            procedure: Some(DefWindowProcW),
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
            340,
            150,
            nil,
            nil,
            instance,
            null(),
        );
        require(!w.is_null(), 3);
        let mut end = GetCommandLineW();
        while end.read_volatile() != 0 {
            end = end.add(1)
        }
        let interactive = *end.sub(1) == 107;
        let mut event = MouseTracking {
            size: 0,
            flags: 2,
            window: w,
            hover_time: 100,
        };
        require(TrackMouseEvent(&mut event) == 0, 16);
        let mut flash = FlashWindowInfo {
            size: size_of::<FlashWindowInfo>() as u32,
            window: w,
            flags: 0,
            count: 0,
            timeout: 0,
        };
        require(FlashWindowEx(&flash) == 0, 17);
        if interactive {
            ShowWindow(w, 5);
            let mut m = Message::new();
            while PeekMessageW(&mut m, nil, 0, 0, 1) != 0 {
                DispatchMessageW(&m);
            }
            let mut p = Point::default();
            require(
                SetCursorPos(226, 155) != 0
                    && GetCursorPos(&mut p) != 0
                    && p.x == 226
                    && p.y == 155,
                20,
            );
            SetCursor(arrow);
            require(
                SetCursor(cross) == arrow && SetCursor(nil) == cross && SetCursor(cross).is_null(),
                21,
            );
            event.size = size_of::<MouseTracking>() as u32;
            event.flags = 3;
            require(TrackMouseEvent(&mut event) != 0, 22);
            event.flags = 0x40000000;
            require(
                TrackMouseEvent(&mut event) != 0 && event.flags == 3 && event.window == w,
                23,
            );
            Sleep(200);
            require(PeekMessageW(&mut m, w, 0x2a1, 0x2a1, 1) != 0, 24);
            require(
                SetCursorPos(540, 320) != 0 && PeekMessageW(&mut m, w, 0x2a3, 0x2a3, 1) != 0,
                25,
            );
            require(SetCursorPos(226, 155) != 0, 26);
            event.flags = 2;
            require(TrackMouseEvent(&mut event) != 0, 27);
            event.flags = 0x80000002;
            require(TrackMouseEvent(&mut event) != 0, 28);
            event.flags = 0x40000000;
            require(TrackMouseEvent(&mut event) != 0 && event.flags == 0, 29);
            let dc = GetDC(w);
            require(
                DrawIconEx(dc, 16, 20, small, 16, 16, 0, nil, 3) != 0 && ReleaseDC(w, dc) != 0,
                30,
            );
            flash.flags = 1;
            flash.count = 2;
            flash.timeout = 150;
            FlashWindowEx(&flash);
            require(GetActiveWindow() == w, 31);
            while GetMessageW(&mut m, nil, 0, 0) > 0 {
                if m.message == 0x100 && m.wparam == 75 {
                    break;
                }
                DispatchMessageW(&m);
            }
            flash.flags = 0;
            FlashWindowEx(&flash);
            SetCursor(arrow);
        }
        require(DestroyWindow(w) != 0, 32);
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
