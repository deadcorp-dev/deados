//! Compare original-size resource bitmaps with the RGB8, RLE8 and RGB24 fixtures.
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

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let module = GetModuleHandleW(null());
        let dc = CreateCompatibleDC(null_mut());
        require(!dc.is_null() && !module.is_null(), 1);
        for id in 101..=103usize {
            let b = LoadImageW(module, id as _, 0, 0, 0, 0);
            require(!b.is_null(), 2 + (id - 101) as u32);
            let mut info: Bitmap = core::mem::zeroed();
            let bytes = core::mem::size_of::<Bitmap>() as i32;
            require(
                GetObjectW(b, bytes, (&raw mut info).cast()) == bytes
                    && info.width == 3
                    && info.height == 2
                    && info.bits.is_null(),
                5,
            );
            let old = SelectObject(dc, b);
            require(!old.is_null(), 6);
            for y in 0..2 {
                for x in 0..3 {
                    require(
                        GetPixel(dc, x, y) == if x + 2 * y == 2 { 0xff0000 } else { 255 },
                        7 + (id - 101) as u32,
                    );
                }
            }
            require(SelectObject(dc, old) == b && DeleteObject(b) != 0, 10);
        }
        require(
            LoadImageW(module, 104 as _, 0, 0, 0, 0).is_null() && DeleteDC(dc) != 0,
            11,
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
