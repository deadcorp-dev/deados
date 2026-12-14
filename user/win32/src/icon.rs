//! Bounded process-owned small icon objects. RT_ICON DIBs support the
//! 16x16 32bpp classic mask/XOR form; unsupported sizes/formats fail.
use crate::*;
const COUNT: usize = 16;
#[derive(Clone, Copy)]
struct Icon {
    handle: Handle,
    pixels: abi::CaptionIcon,
}
static mut ICONS: [Option<Icon>; COUNT] = [None; COUNT];
static mut NEXT: usize = 0x51000000;

unsafe fn get(handle: Handle) -> Option<Icon> {
    for i in 0..COUNT {
        if let Some(icon) = unsafe { (&raw const ICONS).cast::<Option<Icon>>().add(i).read() } {
            if icon.handle == handle {
                return Some(icon);
            }
        }
    }
    None
}

pub(super) unsafe fn pixels(handle: Handle) -> Option<abi::CaptionIcon> {
    unsafe { get(handle) }.map(|icon| icon.pixels)
}

pub(super) unsafe fn same(handle: Handle, pixels: &abi::CaptionIcon) -> bool {
    unsafe { get(handle) }.is_some_and(|image| image.pixels == *pixels)
}

pub(super) fn parse(bytes: &[u8]) -> Option<abi::CaptionIcon> {
    let u32_at = |i: usize| u32::from_le_bytes(bytes.get(i..i + 4).unwrap().try_into().unwrap());
    if bytes.len() != 40 + 16 * 16 * 4 + 16 * 4
        || u32_at(0) != 40
        || u32_at(4) != 16
        || u32_at(8) != 32
        || u32_at(12) != 0x00200001
        || u32_at(16) != 0
        || u32_at(32) != 0
    {
        return None;
    }
    let alpha = (0..256).any(|i| bytes[40 + i * 4 + 3] != 0);
    let mut pixels = [0u32; 256];
    for y in 0..16 {
        let flip = 15 - y;
        for x in 0..16 {
            let i = 40 + (flip * 16 + x) * 4;
            let color = u32_at(i) & 0xffffff;
            let and = if alpha {
                match bytes[i + 3] {
                    0 => true,
                    255 => false,
                    _ => return None,
                }
            } else {
                bytes[40 + 1024 + flip * 4 + x / 8] & (0x80 >> (x % 8)) != 0
            };
            pixels[y * 16 + x] = if alpha && and {
                0x80000000
            } else {
                color | if and { 0x80000000 } else { 0 }
            };
        }
    }
    Some(pixels)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateIconFromResourceEx(
    bits: *mut u8,
    size: u32,
    icon: i32,
    version: u32,
    width: i32,
    height: i32,
    flags: u32,
) -> Handle {
    unsafe {
        if bits.is_null()
            || icon == 0
            || version != 0x30000
            || !matches!(width, 0 | 16)
            || !matches!(height, 0 | 16)
            || flags != 0
            || size != 1128
        {
            SetLastError(50);
            return 0;
        }
        let Some(pixels) = parse(core::slice::from_raw_parts(bits, size as usize)) else {
            SetLastError(50);
            return 0;
        };
        insert(pixels)
    }
}

pub(super) unsafe fn insert(pixels: abi::CaptionIcon) -> Handle {
    unsafe {
        for i in 0..COUNT {
            let slot = (&raw mut ICONS).cast::<Option<Icon>>().add(i);
            if (*slot).is_none() {
                let handle = NEXT;
                NEXT = NEXT.checked_add(1).unwrap_or(0x51000000);
                crate::queue::LOCAL_USER.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                slot.write(Some(Icon { handle, pixels }));
                return handle;
            }
        }
        SetLastError(8);
        0
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyIcon(handle: Handle) -> i32 {
    if handle != 0 && unsafe { pointer::shared_icon(handle) } {
        unsafe { SetLastError(170) };
        return 0;
    }
    unsafe {
        for i in 0..WINDOW_CAPACITY {
            let w = crate::local_window(i);
            if w.id != 0 && w.small_icon == handle {
                SetLastError(170);
                return 0;
            }
        }
        for i in 0..COUNT {
            let slot = (&raw mut ICONS).cast::<Option<Icon>>().add(i);
            if (*slot).is_some_and(|icon| icon.handle == handle) {
                slot.write(None);
                crate::queue::LOCAL_USER.fetch_sub(1, core::sync::atomic::Ordering::Relaxed);
                return 1;
            }
        }
        SetLastError(1402);
        0
    }
}

pub(crate) unsafe fn window_icon(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let Some(w) = window_record(window) else {
            SetLastError(1400);
            return 0;
        };
        if message == 0x7f {
            return if matches!(wp, 0 | 2) {
                w.small_icon as isize
            } else {
                0
            };
        }
        if wp != 0 {
            SetLastError(50);
            return 0;
        }
        let icon = if lp == 0 {
            None
        } else {
            let Some(value) = get(lp as Handle) else {
                SetLastError(1402);
                return 0;
            };
            Some(value)
        };
        if native(
            abi::CAPTION_ICON,
            window as u64,
            icon.as_ref().map_or(0, |i| i.pixels.as_ptr() as u64),
            0,
        ) != 1
        {
            SetLastError(50);
            return 0;
        }
        change_window(window, |w| w.small_icon = lp as Handle);
        w.small_icon as isize
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawIconEx(
    dc: Handle,
    x: i32,
    y: i32,
    icon: Handle,
    width: i32,
    height: i32,
    step: u32,
    brush: Handle,
    flags: u32,
) -> i32 {
    if !matches!(width, 0 | 16)
        || !matches!(height, 0 | 16)
        || step != 0
        || brush != 0
        || flags & !0x40 != 3
    {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some(image) = (unsafe { get(icon) }) else {
        unsafe { SetLastError(1402) };
        return 0;
    };
    i32::from(
        native(
            abi::DRAW_ICON,
            dc as u64,
            drawing::coordinates(x, y),
            image.pixels.as_ptr() as u64,
        ) == 1,
    )
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateIcon(
    _: Handle,
    width: i32,
    height: i32,
    planes: u8,
    depth: u8,
    and: *const u8,
    xor: *const u8,
) -> Handle {
    if and.is_null() || xor.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if (width, height, planes, depth) != (16, 16, 1, 32) {
        unsafe { SetLastError(50) };
        return 0;
    }
    let mut pixels = [0u32; 256];
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let color = unsafe { xor.cast::<u32>().add(i).read_unaligned() };
        let mask = unsafe { *and.add(i / 8) } & (0x80 >> (i % 8)) != 0;
        *pixel = color & 0xffffff | if mask { 0x80000000 } else { 0 };
    }
    unsafe { insert(pixels) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateIconFromResource(
    bits: *mut u8,
    size: u32,
    icon: i32,
    version: u32,
) -> Handle {
    unsafe { CreateIconFromResourceEx(bits, size, icon, version, 0, 0, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyImage(
    source: Handle,
    kind: u32,
    w: i32,
    h: i32,
    flags: u32,
) -> Handle {
    if kind != 1 || !matches!(w, 0 | 16) || !matches!(h, 0 | 16) || flags != 0 {
        unsafe { crate::SetLastError(50) };
        return 0;
    }
    let Some(image) = (unsafe { pixels(source) }) else {
        unsafe { crate::SetLastError(6) };
        return 0;
    };
    unsafe { insert(image) }
}
