//! Bounded process-owned small icon objects. RT_ICON DIBs support the
//! 16x16 indexed and 32bpp classic mask/XOR form; unsupported sizes/formats fail.
use crate::*;
const COUNT: usize = 128;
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
    if bytes.len() >= 40 && matches!(u32_at(12), 0x00040001 | 0x00080001) {
        let depth = (u32_at(12) >> 16) as usize;
        let entries = match u32_at(32) {
            0 => 1 << depth,
            n => n as usize,
        };
        if u32_at(0) != 40
            || u32_at(4) != 16
            || u32_at(8) != 32
            || u32_at(16) != 0
            || entries > 1 << depth
        {
            return None;
        }
        let stride = 16 * depth / 8;
        let start = 40 + 4 * entries;
        let mask = start + stride * 16;
        if bytes.len() < mask + 64 {
            return None;
        }
        let mut pixels = [0; 256];
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i % 16, 15 - i / 16);
            let b = bytes[start + y * stride + x * depth / 8];
            let index = if depth == 8 {
                b
            } else if x % 2 == 0 {
                b >> 4
            } else {
                b & 15
            };
            if index as usize >= entries {
                return None;
            }
            let and = bytes[mask + y * 4 + x / 8] & (0x80 >> (x % 8)) != 0;
            *pixel =
                (u32_at(40 + index as usize * 4) & 0xffffff) | if and { 0x80000000 } else { 0 };
        }
        return Some(pixels);
    }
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
                // Use the same binary-mask rendition as CreateIcon.
                bytes[i + 3] < 128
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
            || !(40..=1392).contains(&size)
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
pub unsafe extern "system" fn GetIconInfo(
    icon: Handle,
    info: *mut deados_bindings::IconInfo,
) -> i32 {
    if info.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let Some(image) = (unsafe { get(icon) }) else {
        unsafe { SetLastError(1402) };
        return 0;
    };
    // CreateBitmap takes top-down, WORD-aligned rows. Keep independent AND
    // and XOR planes so an inverted pixel survives CreateIconIndirect.
    let mut mask = [0u8; 32];
    let mut color = [0u32; 256];
    for (i, &pixel) in image.pixels.iter().enumerate() {
        color[i] = pixel & 0xffffff;
        if pixel & 0x80000000 != 0 {
            mask[i / 8] |= 0x80 >> (i % 8);
        }
    }
    unsafe {
        let mono = CreateBitmap(16, 16, 1, 1, mask.as_ptr());
        if mono == 0 {
            return 0;
        }
        let rgb = CreateBitmap(16, 16, 1, 32, color.as_ptr().cast());
        if rgb == 0 {
            let error = GetLastError();
            DeleteObject(mono);
            SetLastError(error);
            return 0;
        }
        info.write(deados_bindings::IconInfo {
            icon: 1,
            x_hotspot: 8,
            y_hotspot: 8,
            mask: mono as _,
            color: rgb as _,
        });
    }
    1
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
            if w.id != 0 && (w.small_icon == handle || w.large_icon == handle) {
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

// A provider-created caption icon belongs to the window until teardown.
// Application-supplied WM_SETICON and class handles remain borrowed.
pub(super) unsafe fn builtin(window: Handle, art: &deados_branding::program::Art) {
    unsafe {
        if !window_record(window).is_some_and(|w| w.owned_icon == 0 && w.small_icon == 0) {
            return;
        }
        let h = insert(art.pixels(0x80000000));
        if h != 0 {
            window_icon(window, 0x80, 0, h as isize);
            if window_record(window).is_some_and(|w| w.small_icon == h) {
                change_window(window, |w| w.owned_icon = h);
            } else {
                DestroyIcon(h);
            }
        }
    }
}

pub(super) unsafe fn publish(window: Handle, small: Handle, large: Handle, class: &Class) -> bool {
    let image = [small, large, class.small_icon, class.icon]
        .into_iter()
        .filter(|&h| h != 0)
        .find_map(|h| unsafe { get(h) });
    native(
        abi::CAPTION_ICON,
        window as u64,
        image.as_ref().map_or(0, |i| i.pixels.as_ptr() as u64),
        0,
    ) == 1
}

pub(crate) unsafe fn window_icon(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let Some(w) = window_record(window) else {
            SetLastError(1400);
            return 0;
        };
        if message == 0x7f {
            return match wp {
                0 | 2 => w.small_icon as isize,
                1 => w.large_icon as isize,
                _ => 0,
            };
        }
        if wp > 1 {
            SetLastError(50);
            return 0;
        }
        let next = lp as Handle;
        if next != 0 && get(next).is_none() {
            SetLastError(1402);
            return 0;
        }
        let class = &*(&raw const CLASSES).cast::<Class>().add(w.class_index);
        if wp == 1 {
            if w.small_icon == 0
                && w.style & (WS_CAPTION | 0x40000000) == WS_CAPTION
                && !publish(window, 0, next, class)
            {
                SetLastError(50);
                return 0;
            }
            change_window(window, |w| w.large_icon = next);
            return w.large_icon as isize;
        }
        if !publish(window, next, w.large_icon, class) {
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
    let (x, y) = bitmap::mapping(dc).device(x, y);
    if bitmap::local(dc) {
        return bitmap::draw_icon(dc, x, y, &image.pixels);
    }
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
    if !(16..=256).contains(&width) || !(16..=256).contains(&height) || (planes, depth) != (1, 32) {
        unsafe { SetLastError(50) };
        return 0;
    }
    // The classic desktop stores one 16x16, binary-mask rendition. Sample
    // texel centers in the top-down DDB, respecting the WORD mask stride.
    let (width, height) = (width as usize, height as usize);
    let stride = width.div_ceil(16) * 2;
    let color_at = |i| unsafe { xor.cast::<u32>().add(i).read_unaligned() };
    let alpha = (0..width * height).any(|i| color_at(i) >> 24 != 0);
    let mut pixels = [0u32; 256];
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let x = (2 * (i % 16) + 1) * width / 32;
        let y = (2 * (i / 16) + 1) * height / 32;
        let color = color_at(y * width + x);
        *pixel = if alpha {
            if color >> 24 < 128 {
                0x80000000
            } else {
                color & 0xffffff
            }
        } else {
            let mask = unsafe { *and.add(y * stride + x / 8) } & (0x80 >> (x % 8)) != 0;
            color & 0xffffff | if mask { 0x80000000 } else { 0 }
        };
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DrawIcon(dc: Handle, x: i32, y: i32, icon: Handle) -> i32 {
    unsafe { DrawIconEx(dc, x, y, icon, 0, 0, 0, 0, 0x43) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LookupIconIdFromDirectoryEx(
    data: *const u8,
    icon: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> i32 {
    if data.is_null() || width < 0 || height < 0 || flags & !0x43 != 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    // GRPICONDIR and GRPCURSORDIR both use packed 14-byte entries.
    let word = |i: usize| unsafe { data.add(i).cast::<u16>().read_unaligned() };
    if word(0) != 0 || word(2) != if icon != 0 { 1 } else { 2 } {
        unsafe { SetLastError(13) };
        return 0;
    }
    let dimension = |v: i32| if v == 0 && flags & 64 != 0 { 16 } else { v };
    let (w, h) = (dimension(width), dimension(height));
    let mut best = None;
    for i in 0..usize::from(word(4)) {
        let p = 6 + i * 14;
        let (cx, cy) = if icon != 0 {
            let dim = |offset: usize| match unsafe { data.add(offset).read() } {
                0 => 256,
                n => i32::from(n),
            };
            (dim(p), dim(p + 1))
        } else {
            (i32::from(word(p)), i32::from(word(p + 2) / 2))
        };
        let depth = word(p + 6);
        let score = (
            if w == 0 && h == 0 {
                i as u64
            } else {
                u64::from(cx.abs_diff(w)) + u64::from(cy.abs_diff(h))
            },
            depth.abs_diff(if flags & 1 != 0 { 1 } else { 32 }),
        );
        if best.is_none_or(|(prev, _)| score < prev) {
            best = Some((score, word(p + 12)))
        }
    }
    best.map_or(0, |(_, id)| i32::from(id))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyIcon(source: Handle) -> Handle {
    unsafe { CopyImage(source, 1, 0, 0, 0) }
}
