//! Cross-machine checks for legacy Win32 drawing, callbacks and Automation.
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

use deados_bindings::oleaut32::*;
#[cfg_attr(
    target_arch = "x86",
    link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "gdi32", kind = "raw-dylib"))]
unsafe extern "system" {

    fn TranslateCharsetInfo(src: *const u32, out: *mut [u32; 8], flags: u32) -> i32;
    fn SetPolyFillMode(dc: Handle, mode: i32) -> i32;
    fn Polygon(dc: Handle, points: *const Point, count: i32) -> i32;
    fn CreateEllipticRgn(left: i32, top: i32, right: i32, bottom: i32) -> Handle;
    fn PtInRegion(region: Handle, x: i32, y: i32) -> i32;
    fn SetTextCharacterExtra(dc: Handle, extra: i32) -> i32;

}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "oleaut32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "oleaut32", kind = "raw-dylib"))]
unsafe extern "system" {

    fn SafeArrayCreate(kind: u16, dims: u32, bounds: *const SafeArrayBound) -> *mut SafeArray;
    fn SafeArrayRedim(array: *mut SafeArray, bounds: *const SafeArrayBound) -> i32;
    fn SafeArrayPtrOfIndex(array: *mut SafeArray, index: *const i32, out: *mut *mut c_void) -> i32;

}
#[cfg_attr(
    target_arch = "x86",
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {

    fn GetClipboardFormatNameA(format: u32, text: *mut u8, len: i32) -> i32;
    fn EnumPropsA(
        window: Handle,
        callback: unsafe extern "system" fn(Handle, *mut u8, Handle) -> i32,
    ) -> i32;
    fn GetTabbedTextExtentA(dc: Handle, text: *const u8, len: i32, n: i32, tabs: *const i32)
    -> u32;

}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {

    fn FileTimeToDosDateTime(file: *const u64, date: *mut u16, time: *mut u16) -> i32;

}

unsafe extern "system" fn visit(_: Handle, name: *mut u8, value: Handle) -> i32 {
    if value as usize == 1234 && (name as usize) > 65535 && unsafe { *name } == b'D' {
        return 0;
    }
    1
}

#[repr(C)]
struct SmallListMethods {
    query: usize,
    retain: usize,
    release: unsafe extern "system" fn(Handle) -> u32,
    before_icon: [usize; 7],
    get_icon: unsafe extern "system" fn(Handle, i32, u32, *mut Handle) -> i32,
    before_size: [usize; 5],
    size: unsafe extern "system" fn(Handle, *mut i32, *mut i32) -> i32,
    set_size: usize,
    count: unsafe extern "system" fn(Handle, *mut i32) -> i32,
}
const _: () = assert!(core::mem::offset_of!(SmallListMethods, count) == 18 * size_of::<usize>());
#[repr(C)]
struct FileInfoA {
    icon: Handle,
    index: i32,
    attrs: u32,
    display: [u8; 260],
    kind: [u8; 80],
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "shell32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "shell32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn SHGetImageList(which: i32, iid: *const u8, out: *mut Handle) -> i32;
    fn SHGetFileInfoA(
        path: *const u8,
        attrs: u32,
        out: *mut FileInfoA,
        bytes: u32,
        flags: u32,
    ) -> usize;
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut charset = [0u32; 8];
        require(
            TranslateCharsetInfo(1252usize as _, &mut charset, 2) != 0
                && charset[0] == 0
                && charset[1] == 1252
                && charset[6] & 1 == 1,
            1,
        );
        require(
            TranslateCharsetInfo(99999usize as _, &mut charset, 2) == 0,
            2,
        );
        let (mut date, mut time) = (0, 0);
        require(
            FileTimeToDosDateTime(&125911584010000000, &mut date, &mut time) != 0
                && date == 0x2821
                && time == 1,
            3,
        );
        let format = RegisterClipboardFormatW([68, 101, 97, 100, 77, 105, 120, 0].as_ptr());
        let mut text = [0u8; 10];
        require(
            format >= 0xc000
                && GetClipboardFormatNameA(format, text.as_mut_ptr(), 10) == 7
                && text[0] == 68
                && text[4] == 77
                && text[7] == 0,
            4,
        );
        let win = CreateWindowExW(
            0,
            [83, 84, 65, 84, 73, 67, 0].as_ptr(),
            [0].as_ptr(),
            0,
            0,
            0,
            64,
            64,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        require(!win.is_null(), 5);
        let key = b"DeadProp\0".as_ptr();
        require(SetPropA(win, key, 1234usize as _) != 0, 6);
        require(EnumPropsA(win, visit) == 0, 7);
        require(
            RemovePropA(win, key) as usize == 1234 && DestroyWindow(win) != 0,
            8,
        );
        let screen = GetDC(GetDesktopWindow());
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, 32, 32);
        require(!dc.is_null() && !bitmap.is_null(), 9);
        let old = SelectObject(dc, bitmap);
        let brush = CreateSolidBrush(0x563412);
        let previous = SelectObject(dc, brush);
        require(!old.is_null() && !previous.is_null(), 10);
        let poly = [
            Point { x: 1, y: 1 },
            Point { x: 29, y: 1 },
            Point { x: 1, y: 29 },
        ];
        require(
            SetPolyFillMode(dc, 2) == 1 && SetPolyFillMode(dc, 1) == 2,
            11,
        );
        require(
            Polygon(dc, poly.as_ptr(), 3) != 0 && GetPixel(dc, 5, 5) == 0x563412,
            12,
        );
        let region = CreateEllipticRgn(0, 0, 30, 30);
        require(
            !region.is_null()
                && PtInRegion(region, 15, 15) != 0
                && PtInRegion(region, 0, 0) == 0
                && DeleteObject(region) != 0,
            13,
        );
        let mut before = Size::default();
        let mut after = Size::default();
        let units = [65u16, 66];
        require(
            GetTextExtentPoint32W(dc, units.as_ptr(), 2, &mut before) != 0
                && SetTextCharacterExtra(dc, 3) == 0,
            14,
        );
        require(
            GetTextExtentPoint32W(dc, units.as_ptr(), 2, &mut after) != 0
                && after.width == before.width + 6
                && SetTextCharacterExtra(dc, 0) == 3,
            15,
        );
        let tab = GetTabbedTextExtentA(dc, b"A\tB".as_ptr(), 3, 1, &80);
        require(tab >> 16 > 0 && tab & 65535 > 80, 16);
        require(
            SelectObject(dc, previous) == brush && SelectObject(dc, old) == bitmap,
            17,
        );
        require(
            DeleteObject(bitmap) != 0
                && DeleteObject(brush) != 0
                && DeleteDC(dc) != 0
                && ReleaseDC(GetDesktopWindow(), screen) != 0,
            18,
        );
        let mut bound = SafeArrayBound {
            count: 2,
            lower: -1,
        };
        let array = SafeArrayCreate(3, 1, &bound);
        require(!array.is_null(), 19);
        let mut data = null_mut();
        require(
            SafeArrayPtrOfIndex(array, &-1, &mut data) == 0 && !data.is_null(),
            20,
        );
        data.cast::<i32>().write(88);
        require(
            SafeArrayPtrOfIndex(array, &1, &mut data) as u32 == 0x8002000b,
            21,
        );
        bound.count = 5;
        require(
            SafeArrayAccessData(array, &mut data) == 0
                && SafeArrayRedim(array, &bound) as u32 == 0x8002000d
                && SafeArrayUnaccessData(array) == 0,
            22,
        );
        require(SafeArrayRedim(array, &bound) == 0, 23);
        require(
            SafeArrayPtrOfIndex(array, &-1, &mut data) == 0 && data.cast::<i32>().read() == 88,
            24,
        );
        require(
            SafeArrayPtrOfIndex(array, &3, &mut data) == 0 && data.cast::<i32>().read() == 0,
            25,
        );
        require(SafeArrayDestroy(array) == 0, 26);

        require(ole32::CoInitialize(null_mut()) >= 0, 27);
        let iid = [
            0x26u8, 0x59, 0xeb, 0x46, 0x2e, 0x58, 0x17, 0x40, 0x9f, 0xdf, 0xe8, 0x99, 0x8d, 0xaa,
            0x09, 0x50,
        ];
        let mut list = null_mut();
        require(
            SHGetImageList(1, iid.as_ptr(), &mut list) == 0 && !list.is_null(),
            28,
        );
        let methods = &**list.cast::<*const SmallListMethods>();
        let (mut w, mut h, mut n) = (0, 0, 0);
        require(
            (methods.size)(list, &mut w, &mut h) == 0 && w > 0 && w == h,
            29,
        );
        let mut info: FileInfoA = core::mem::zeroed();
        require(
            SHGetFileInfoA(
                b"DeadFolder\0".as_ptr(),
                16,
                &mut info,
                size_of::<FileInfoA>() as u32,
                0x4011,
            ) != 0,
            30,
        );
        require(
            (methods.count)(list, &mut n) == 0 && info.index >= 0 && info.index < n,
            31,
        );
        let mut icon = null_mut();
        require(
            (methods.get_icon)(list, info.index, 1, &mut icon) == 0 && !icon.is_null(),
            32,
        );
        require(DestroyIcon(icon) != 0, 33);
        (methods.release)(list);
        ole32::CoUninitialize();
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
