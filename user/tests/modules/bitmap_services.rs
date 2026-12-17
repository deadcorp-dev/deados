//! GDI bitmap and indirect icon comparison. Pass k for guest inspection.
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

#[repr(C)]
struct Indexed {
    header: BitmapInfoHeader,
    palette: [RgbQuad; 2],
}
unsafe fn object(h: Handle) -> Bitmap {
    let mut b = Bitmap::default();
    let size = size_of::<Bitmap>() as i32;
    require(
        unsafe { GetObjectW(h, size, (&raw mut b).cast()) } == size,
        8,
    );
    b
}
unsafe fn verify(dc: Handle) {
    unsafe {
        let mem = CreateCompatibleDC(dc);
        let target = CreateCompatibleDC(null_mut());
        require(!mem.is_null() && !target.is_null(), 9);
        let stock = GetCurrentObject(mem, 7);
        let b = object(stock);
        require(b.width == 1 && b.height == 1 && b.bits_pixel == 1, 10);
        require(
            GetDeviceCaps(mem, 12) == 32 && GetDeviceCaps(dc, 14) == 1 && GetDeviceCaps(dc, 8) > 0,
            11,
        );
        let mask = CreateCompatibleBitmap(mem, 16, 16);
        require(!mask.is_null() && object(mask).bits_pixel == 1, 12);
        let mut indexed = Indexed {
            header: BitmapInfoHeader::top_down_32(16, 16),
            palette: [RgbQuad::default(); 2],
        };
        indexed.header.bit_count = 1;
        indexed.palette[1].red = 255;
        let mut ptr = null_mut();
        let mono = CreateDIBSection(dc, &indexed.header, 0, &mut ptr, null_mut(), 0);
        require(
            !mono.is_null() && !ptr.is_null() && SelectObject(mem, mono) == stock,
            13,
        );
        let mut table = RgbQuad::default();
        require(
            GetDIBColorTable(mem, 1, 1, &mut table) == 1
                && table.red == 255
                && table.green == 0
                && table.blue == 0,
            14,
        );
        require(
            SelectObject(mem, stock) == mono && DeleteObject(mono) != 0,
            15,
        );
        let header = BitmapInfoHeader::top_down_32(16, 16);
        let color = CreateDIBSection(dc, &header, 0, &mut ptr, null_mut(), 0);
        require(!color.is_null() && !ptr.is_null(), 16);
        let b = object(color);
        require(
            b.bits == ptr
                && b.width == 16
                && b.height == 16
                && b.width_bytes == 64
                && b.bits_pixel == 32,
            17,
        );
        let pixels = ptr.cast::<u32>();
        for i in 0..256 {
            pixels
                .add(i)
                .write(if i % 16 < 8 { 0x00ee4422 } else { 0x001166cc });
        }
        let target_bitmap = CreateCompatibleBitmap(dc, 32, 32);
        require(
            !target_bitmap.is_null() && object(target_bitmap).bits_pixel == 32,
            18,
        );
        let old = SelectObject(target, target_bitmap);
        require(
            !old.is_null()
                && SelectObject(mem, color) == stock
                && SelectObject(target, color).is_null(),
            19,
        );
        require(
            GetPixel(mem, 1, 1) == 0x2244ee && GetPixel(mem, 13, 9) == 0xcc6611,
            20,
        );
        require(
            SetPixel(mem, 5, 6, 0x3344aa) == 0x3344aa && GetPixel(mem, 5, 6) == 0x3344aa,
            21,
        );
        require(
            SetStretchBltMode(target, 3) == 1 && SetStretchBltMode(target, 3) == 3,
            22,
        );
        require(
            StretchBlt(target, 0, 0, 32, 32, mem, 0, 0, 16, 16, 0xcc0020) != 0
                && GetPixel(target, 11, 13) == 0x3344aa
                && GetPixel(target, 31, 20) == 0xcc6611,
            23,
        );
        require(
            BitBlt(target, 4, 0, 16, 16, mem, 0, 0, 0xcc0020) != 0
                && GetPixel(target, 9, 6) == 0x3344aa,
            24,
        );
        require(
            BitBlt(target, 0, 1, 20, 20, target, 0, 0, 0xcc0020) != 0
                && GetPixel(target, 9, 7) == 0x3344aa,
            25,
        );
        require(
            SetStretchBltMode(dc, 3) > 0
                && StretchBlt(dc, 20, 14, 144, 72, target, 0, 0, 32, 32, 0xcc0020) != 0
                && GetPixel(dc, 160, 40) == 0xcc6611,
            26,
        );
        require(
            SelectObject(target, old) == target_bitmap && SelectObject(mem, stock) == color,
            27,
        );
        static mut PIXELS: [u32; 1024] = [0; 1024];
        let buffer = &mut *(&raw mut PIXELS);
        let mut info = BitmapInfoHeader::top_down_32(32, 32);
        require(
            GetDIBits(
                dc,
                target_bitmap,
                0,
                32,
                buffer.as_mut_ptr().cast(),
                &mut info,
                0,
            ) == 32
                && buffer[7 * 32 + 9] & 0xffffff == 0xaa4433,
            28,
        );
        buffer.fill(0x00994433);
        info.height = 32;
        buffer[0] = 0x00aabbcc;
        require(
            SetDIBits(dc, target_bitmap, 0, 32, buffer.as_ptr().cast(), &info, 0) == 32
                && SelectObject(target, target_bitmap) == old
                && GetPixel(target, 0, 31) == 0xccbbaa
                && GetPixel(target, 0, 0) == 0x334499,
            29,
        );
        require(
            SelectObject(target, old) == target_bitmap && DeleteObject(target_bitmap) != 0,
            30,
        );
        let mut mask_bits = [0u32; 16];

        indexed.palette[1] = RgbQuad {
            red: 255,
            green: 255,
            blue: 255,
            reserved: 0,
        };
        require(
            SetDIBits(
                dc,
                mask,
                0,
                16,
                mask_bits.as_mut_ptr().cast(),
                &indexed.header,
                0,
            ) == 16,
            31,
        );
        let spec = IconInfo {
            icon: 1,
            mask,
            color,
            ..Default::default()
        };
        let image = CreateIconIndirect(&spec);
        require(
            !image.is_null() && DeleteObject(mask) != 0 && DeleteObject(color) != 0,
            32,
        );
        require(
            DrawIconEx(dc, 180, 24, image, 16, 16, 0, null_mut(), 3) != 0
                && GetPixel(dc, 193, 25) == 0xcc6611
                && DestroyIcon(image) != 0,
            33,
        );
        require(
            DeleteDC(mem) != 0 && DeleteDC(target) != 0 && DeleteDC(target) == 0,
            34,
        );
    }
}

unsafe extern "system" fn upload(_: *mut c_void) -> u32 {
    unsafe {
        // Keep the worker's DC and bitmap entirely separate from the window DC.
        let dc = CreateCompatibleDC(null_mut());
        let header = BitmapInfoHeader::top_down_32(800, 600);
        let mut pixels = null_mut();
        let image = CreateDIBSection(dc, &header, 0, &mut pixels, null_mut(), 0);
        require(!dc.is_null() && !image.is_null() && !pixels.is_null(), 35);
        let old = SelectObject(dc, image);
        require(!old.is_null(), 36);
        for _ in 0..6 {
            require(BitBlt(dc, 0, 0, 800, 600, dc, 0, 0, 0xcc0020) != 0, 37);
        }
        require(
            SelectObject(dc, old) == image && DeleteObject(image) != 0 && DeleteDC(dc) != 0,
            38,
        );
    }
    0
}

unsafe fn concurrent_paint(window: Handle) {
    unsafe {
        let worker = CreateThread(null(), 0, Some(upload), null_mut(), 0, null_mut());
        require(!worker.is_null(), 39);
        loop {
            let mut paint: PaintStruct = core::mem::zeroed();
            require(!BeginPaint(window, &mut paint).is_null(), 40);
            require(EndPaint(window, &paint) != 0, 41);
            let status = WaitForSingleObject(worker, 1);
            if status == 0 {
                break;
            }
            require(status == 258, 42);
        }
        let mut exit = 1;
        require(
            GetExitCodeThread(worker, &mut exit) != 0 && exit == 0 && CloseHandle(worker) != 0,
            43,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Bitmap test - press K\0");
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
        let dc = GetDC(w);
        require(!dc.is_null(), 4);
        verify(dc);
        require(ReleaseDC(w, dc) != 0, 5);
        concurrent_paint(w);
        if interactive {
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                if m.message == 0x100 && m.wparam == 75 {
                    break;
                }
                DispatchMessageW(&m);
            }
        }
        require(DestroyWindow(w) != 0, 6);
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
