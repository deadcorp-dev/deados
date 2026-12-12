//! GDI text, alignment and enumeration checks. Pass k for guest inspection.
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

static mut SEEN: u32 = 0;
unsafe extern "system" fn family(
    f: *const LogFont,
    m: *const TextMetricW,
    kind: u32,
    param: isize,
) -> i32 {
    unsafe {
        require(
            !f.is_null() && !m.is_null() && (*m).height > 0 && (*m).weight > 0,
            10,
        );
        if param == 1 {
            SEEN += 1;
            return 0;
        }
        require(
            param == 2
                && kind & 4 != 0
                && lstrcmpiW((*f).face.as_ptr(), wide(b"Tahoma\0").as_ptr()) == 0,
            11,
        );
        if (*m).weight == 400 {
            SEEN |= 1;
        }
        if (*m).weight == 700 {
            SEEN |= 2;
        }
        7
    }
}
unsafe fn verify(dc: Handle) {
    unsafe {
        let nil = null_mut();
        require(
            EnumFontsW(dc, null(), Some(family), 1) == 0 && SEEN == 1,
            12,
        );
        SEEN = 0;
        require(
            EnumFontsW(dc, wide(b"Tahoma\0").as_ptr(), Some(family), 2) == 7 && SEEN == 3,
            13,
        );
        let font = CreateFontA(
            -18,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            b"Tahoma\0".as_ptr(),
        );
        let old = SelectObject(dc, font);
        require(!font.is_null() && !old.is_null(), 14);
        let mut m = TextMetricW::default();
        let mut size = Size::default();
        let label = wide(b"DeadOS");
        require(
            GetTextMetricsW(dc, &mut m) != 0
                && m.ascent > 0
                && m.descent > 0
                && m.weight == 700
                && m.ascent + m.descent == m.height
                && m.average_width > 0
                && m.max_width >= m.average_width,
            15,
        );
        require(
            GetTextExtentPoint32W(dc, label.as_ptr(), 6, &mut size) != 0
                && size.height == m.height
                && size.width > 0,
            16,
        );
        require(
            GetFontLanguageInfo(dc) != 0x8000 && GetFontLanguageInfo(nil) == 0x8000,
            17,
        );
        require(SetTextAlign(dc, 6) == 0 && SetTextAlign(dc, 6) == 6, 18);
        let area = Rect {
            left: 10,
            top: 10,
            right: 232,
            bottom: 56,
        };
        require(
            SetBkColor(dc, 0x993311) != u32::MAX
                && SetBkMode(dc, 1) != 0
                && SetTextColor(dc, 0xffffff) != u32::MAX,
            19,
        );
        require(
            ExtTextOutW(dc, 120, 18, 6, &area, label.as_ptr(), 6, null()) != 0
                && GetPixel(dc, 11, 11) == 0x993311
                && GetPixel(dc, 231, 55) == 0x993311,
            20,
        );
        let mut other = area;
        other.top = 60;
        other.bottom = 102;
        SetBkColor(dc, 0x0055aa);
        require(
            ExtTextOutW(dc, 0, 0, 2, &other, null(), 0, null()) != 0
                && GetPixel(dc, 11, 62) == 0x0055aa,
            21,
        );
        require(
            SetTextAlign(dc, 1) == 6 && MoveToEx(dc, 30, 70, nil.cast()) != 0,
            22,
        );
        let dx = [22i32; 6];
        require(
            ExtTextOutW(dc, 0, 0, 4, &other, label.as_ptr(), 6, dx.as_ptr()) != 0,
            23,
        );
        let mut p = Point::default();
        require(
            MoveToEx(dc, 0, 0, &mut p) != 0 && p.x == 162 && p.y == 70,
            24,
        );
        require(
            SetTextAlign(dc, 0) == 1 && SelectObject(dc, old) == font && DeleteObject(font) != 0,
            25,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        let name = wide(b"Font test - press K\0");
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
