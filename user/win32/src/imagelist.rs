//! Bitmap image lists, retained by COMCTL32 and borrowed by controls.
//! Classic 16x16 images copied from a resource or GDI bitmap strip.
use crate::*;
use alloc::vec::Vec;
pub(crate) mod system;
struct Images {
    handle: Handle,
    pixels: Vec<[u32; 256]>,
    mask: Option<u32>,
}
static mut LISTS: [Option<Images>; 16] = [const { None }; 16];
static mut NEXT: Handle = 0x5000_0000;
unsafe fn find(handle: Handle) -> Option<*mut Option<Images>> {
    for i in 0..16 {
        let p = unsafe { (&raw mut LISTS).cast::<Option<Images>>().add(i) };
        if unsafe { (*p).as_ref().is_some_and(|l| l.handle == handle) } {
            return Some(p);
        }
    }
    None
}
fn decode(bytes: &[u8], mask: u32) -> Option<(Vec<[u32; 256]>, Option<u32>)> {
    let dword = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let word = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    if dword(0)? != 40 || word(12)? != 1 || dword(16)? != 0 {
        return None;
    }
    let w = usize::try_from(dword(4)?).ok()?;
    let h = dword(8)? as i32;
    let bpp = usize::from(word(14)?);
    if w == 0 || w > 16 * 64 || w % 16 != 0 || h.unsigned_abs() != 16 || !matches!(bpp, 24 | 32) {
        return None;
    }
    let stride = (w * (bpp / 8) + 3) & !3;
    let source = bytes.get(40..40 + stride * 16)?;
    let mut images = Vec::new();
    images.try_reserve_exact(w / 16).ok()?;
    for index in 0..w / 16 {
        let mut pixels = [0; 256];
        for y in 0..16 {
            for x in 0..16 {
                let at = (if h > 0 { 15 - y } else { y }) * stride + (index * 16 + x) * (bpp / 8);
                pixels[y * 16 + x] = u32::from(source[at])
                    | u32::from(source[at + 1]) << 8
                    | u32::from(source[at + 2]) << 16;
            }
        }
        images.push(pixels);
    }
    // COLORREF is R,G,B order; retain DIB pixels as B,G,R.
    let rgb = if mask == 0xffff_ffff {
        None
    } else {
        Some(if mask == 0xff00_0000 {
            images[0][0]
        } else {
            ((mask & 0xff) << 16) | (mask & 0xff00) | ((mask >> 16) & 0xff)
        })
    };
    Some((images, rgb))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_LoadImageW(
    instance: Handle,
    name: *const u16,
    cx: i32,
    grow: i32,
    mask: u32,
    kind: u32,
    flags: u32,
) -> Handle {
    unsafe {
        if cx != 16 || grow < 0 || kind != 0 || flags & !0x2000 != 0 {
            SetLastError(50);
            return 0;
        }
        let resource = FindResourceExW(instance, 2usize as *const u16, name, 0);
        if resource == 0 {
            return 0;
        }
        let size = SizeofResource(instance, resource) as usize;
        let data = LoadResource(instance, resource);
        if size == 0 || data == 0 {
            return 0;
        }
        let bytes = core::slice::from_raw_parts(data as *const u8, size);
        let Some((pixels, mask)) = decode(bytes, mask) else {
            SetLastError(13);
            return 0;
        };
        install(pixels, mask)
    }
}
unsafe fn install(pixels: Vec<[u32; 256]>, mask: Option<u32>) -> Handle {
    unsafe {
        let Some(p) = (0..16)
            .map(|i| (&raw mut LISTS).cast::<Option<Images>>().add(i))
            .find(|p| (**p).is_none())
        else {
            SetLastError(8);
            return 0;
        };
        let handle = NEXT;
        NEXT = match NEXT.checked_add(1) {
            Some(n) => n,
            None => {
                SetLastError(8);
                return 0;
            }
        };
        p.write(Some(Images {
            handle,
            pixels,
            mask,
        }));
        handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_Destroy(handle: Handle) -> i32 {
    let Some(p) = (unsafe { find(handle) }) else {
        return 0;
    };
    unsafe {
        *p = None;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_GetImageCount(handle: Handle) -> i32 {
    if handle == system::handle() { return system::COUNT; }
    unsafe { find(handle).map_or(0, |p| (*p).as_ref().unwrap().pixels.len() as i32) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_Draw(
    handle: Handle,
    index: i32,
    dc: Handle,
    x: i32,
    y: i32,
    style: u32,
) -> i32 {
    if style != 0 && style != 1 || index < 0 || index >= unsafe { ImageList_GetImageCount(handle) }
    {
        return 0;
    }
    // Loaded lists have the default CLR_NONE background; both admitted styles
    // therefore use the mask without changing the destination underneath it.
    i32::from(unsafe { draw(handle, index, dc, x, y, None) })
}
pub(crate) unsafe fn draw(
    handle: Handle,
    index: i32,
    dc: Handle,
    x: i32,
    y: i32,
    background: Option<i32>,
) -> bool {
    unsafe {
        let Some((mut pixels, mask)) = image(handle, index) else {
            return false;
        };
        // Even an entirely masked image must reject an invalid DC.
        if GetCurrentObject(dc, 6) == 0 {
            return false;
        }
        if let Some(mask) = mask {
            if let Some(background) = background {
                let bg = GetSysColor(background);
                let bg = ((bg & 0xff) << 16) | (bg & 0xff00) | ((bg >> 16) & 0xff);
                for pixel in &mut pixels {
                    if *pixel == mask {
                        *pixel = bg;
                    }
                }
            } else {
                // Submit only opaque horizontal runs. The shared GDI owner
                // applies DC clipping; masked pixels are never uploaded.
                for row in 0..16 {
                    let line = &pixels[row * 16..(row + 1) * 16];
                    let mut at = 0;
                    while at < 16 {
                        if line[at] == mask {
                            at += 1;
                            continue;
                        }
                        let start = at;
                        while at < 16 && line[at] != mask {
                            at += 1;
                        }
                        let (Some(dx), Some(dy)) =
                            (x.checked_add(start as i32), y.checked_add(row as i32))
                        else {
                            return false;
                        };
                        if dib(dc, dx, dy, at - start, 1, &line[start..at]) == 0 {
                            return false;
                        }
                    }
                }
                return true;
            }
        }
        dib(dc, x, y, 16, 16, &pixels) != 0
    }
}

// A sentinel outside RGB distinguishes transparent mask bits from
// opaque pixels of the same colour. Resource lists use colour keys.
const TRANSPARENT: u32 = 0x1000000;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_Create(
    cx: i32,
    cy: i32,
    flags: u32,
    initial: i32,
    grow: i32,
) -> Handle {
    if initial < 0 || grow < 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if (cx, cy) != (16, 16) || initial > 64 || !matches!(flags & !1, 0 | 4 | 8 | 16 | 24 | 32 | 254)
    {
        unsafe { SetLastError(50) };
        return 0;
    }
    let mut pixels = Vec::new();
    if pixels.try_reserve_exact(initial as usize).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    unsafe { install(pixels, (flags & 1 != 0).then_some(TRANSPARENT)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_Add(handle: Handle, bitmap: Handle, mask: Handle) -> i32 {
    unsafe { append_strip(handle, bitmap, mask, None) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_AddMasked(handle: Handle, bitmap: Handle, key: u32) -> i32 {
    unsafe { append_strip(handle, bitmap, 0, Some(key)) }
}

unsafe fn append_strip(handle: Handle, bitmap: Handle, mask: Handle, key: Option<u32>) -> i32 {
    let Some(p) = (unsafe { find(handle) }) else {
        unsafe { SetLastError(6) };
        return -1;
    };
    let list = unsafe { (*p).as_mut().unwrap() };
    if list.mask.is_some_and(|key| key != TRANSPARENT) {
        unsafe { SetLastError(50) };
        return -1;
    }
    let Some(mut images) = bitmap::image_strip(bitmap, if list.mask.is_some() { mask } else { 0 })
    else {
        return -1;
    };
    if let Some(key) = key
        && list.mask.is_some()
        && !images.is_empty()
    {
        let rgb = if key == 0xff000000 { images[0][0] } else { key.swap_bytes() >> 8 };
        for pixel in images.iter_mut().flatten() {
            if *pixel == rgb {
                *pixel = TRANSPARENT;
            }
        }
    }
    let first = list.pixels.len();
    if first + images.len() > 64 || list.pixels.try_reserve(images.len()).is_err() {
        unsafe { SetLastError(8) };
        return -1;
    }
    list.pixels.extend(images);
    first as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_GetIconSize(
    handle: Handle,
    width: *mut i32,
    height: *mut i32,
) -> i32 {
    if handle != system::handle() && unsafe { find(handle) }.is_none() || width.is_null() || height.is_null() {
        return 0;
    }
    unsafe {
        width.write(16);
        height.write(16);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_DrawEx(
    handle: Handle,
    index: i32,
    dc: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    background: u32,
    _blend: u32,
    style: u32,
) -> i32 {
    if !matches!(width, 0 | 16)
        || !matches!(height, 0 | 16)
        || (style & 1 == 0 && !matches!(background, 0xffffffff | 0xff000000))
    {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { ImageList_Draw(handle, index, dc, x, y, style) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_ReplaceIcon(
    handle: Handle,
    index: i32,
    icon: Handle,
) -> i32 {
    let (Some(slot), Some(mut pixels)) = (unsafe { find(handle) }, unsafe {
        crate::icon::pixels(icon)
    }) else {
        unsafe { SetLastError(6) };
        return -1;
    };
    let list = unsafe { (*slot).as_mut().unwrap() };
    if index < -1 || index >= list.pixels.len() as i32 {
        unsafe { SetLastError(87) };
        return -1;
    }
    if list.mask.is_some_and(|mask| mask != TRANSPARENT) {
        unsafe { SetLastError(50) };
        return -1;
    }
    for color in &mut pixels {
        if *color & 0x80000000 != 0 {
            if *color != 0x80000000 {
                unsafe { SetLastError(50) };
                return -1;
            }
            *color = list.mask.unwrap_or(0);
        }
    }
    if index == -1 {
        if list.pixels.len() >= 64 || list.pixels.try_reserve(1).is_err() {
            unsafe { SetLastError(8) };
            return -1;
        }
        list.pixels.push(pixels);
        list.pixels.len() as i32 - 1
    } else {
        list.pixels[index as usize] = pixels;
        index
    }
}

unsafe fn image(handle: Handle, index: i32) -> Option<([u32; 256], Option<u32>)> {
    if handle == system::handle() {
        return Some((system::pixels(index)?, Some(TRANSPARENT)));
    }
    let list = unsafe { (*find(handle)?).as_ref()? };
    Some((*list.pixels.get(index as usize)?, list.mask))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_SetImageCount(handle: Handle, count: u32) -> i32 {
    let Some(slot) = (unsafe { find(handle) }) else {
        return 0;
    };
    let list = unsafe { (*slot).as_mut().unwrap() };
    let n = count as usize;
    if n > 64
        || list
            .pixels
            .try_reserve(n.saturating_sub(list.pixels.len()))
            .is_err()
    {
        unsafe { SetLastError(8) };
        return 0;
    }
    list.pixels.resize(n, [list.mask.unwrap_or(0); 256]);
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_Remove(handle: Handle, index: i32) -> i32 {
    let Some(slot) = (unsafe { find(handle) }) else {
        return 0;
    };
    let list = unsafe { (*slot).as_mut().unwrap() };
    if index == -1 {
        list.pixels.clear()
    } else if (index as usize) < list.pixels.len() {
        list.pixels.remove(index as usize);
    } else {
        return 0;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_Replace(
    handle: Handle,
    index: i32,
    bitmap: Handle,
    mask: Handle,
) -> i32 {
    let Some(slot) = (unsafe { find(handle) }) else {
        return 0;
    };
    let list = unsafe { (*slot).as_mut().unwrap() };
    let Some(dest) = list.pixels.get_mut(index as usize) else {
        return 0;
    };
    if list.mask.is_some_and(|m| m != TRANSPARENT) {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some(strip) = bitmap::image_strip(bitmap, if list.mask.is_some() { mask } else { 0 })
    else {
        return 0;
    };
    if strip.len() != 1 {
        return 0;
    }
    *dest = strip[0];
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_Copy(
    dst: Handle,
    to: i32,
    src: Handle,
    from: i32,
    flags: u32,
) -> i32 {
    if flags > 1 || dst == system::handle() || flags == 1 && src == system::handle() {
        return 0;
    }
    unsafe {
        let (Some((a, mask)), Some((b, other))) = (image(src, from), image(dst, to)) else {
            return 0;
        };
        if mask != other {
            SetLastError(50);
            return 0;
        }
        (*find(dst).unwrap()).as_mut().unwrap().pixels[to as usize] = a;
        if flags == 1 {
            (*find(src).unwrap()).as_mut().unwrap().pixels[from as usize] = b
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_GetIcon(handle: Handle, index: i32, style: u32) -> Handle {
    if style > 1 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some((mut pixels, mask)) = (unsafe { image(handle, index) }) else {
        return 0;
    };
    for p in &mut pixels {
        if Some(*p) == mask {
            *p = 0x80000000
        }
    }
    unsafe { icon::insert(pixels) }
}
#[repr(C)]
pub struct ImageDraw {
    size: u32,
    list: Handle,
    index: i32,
    dc: Handle,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    sx: i32,
    sy: i32,
    bg: u32,
    fg: u32,
    style: u32,
    rop: u32,
    state: u32,
    frame: u32,
    effect: u32,
}
const _: () = {
    let wide = cfg!(target_pointer_width = "64");
    assert!(size_of::<ImageDraw>() == if wide { 88 } else { 68 });
    assert!(core::mem::offset_of!(ImageDraw, state) == if wide { 72 } else { 56 });
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_DrawIndirect(p: *const ImageDraw) -> i32 {
    if p.is_null() {
        return 0;
    }
    unsafe {
        let size = (*p).size as usize;
        if size != size_of::<ImageDraw>() && size != core::mem::offset_of!(ImageDraw, state) {
            SetLastError(87);
            return 0;
        }
        if (*p).sx != 0 || (*p).sy != 0 || size == size_of::<ImageDraw>() && (*p).state != 0 {
            SetLastError(50);
            return 0;
        }
        ImageList_DrawEx(
            (*p).list,
            (*p).index,
            (*p).dc,
            (*p).x,
            (*p).y,
            (*p).w,
            (*p).h,
            (*p).bg,
            (*p).fg,
            (*p).style,
        )
    }
}

// Keep a private copy for the duration of a drag. A window DC is acquired
// only while capturing or restoring its affected pixels.
struct Drag {
    icon: Handle,
    hot: Point,
    window: Handle,
    at: Point,
    saved: Option<[u32; 256]>,
}
static mut DRAG: Option<Drag> = None;
unsafe fn show_drag(d: &mut Drag, show: bool) -> bool {
    if d.window == 0 {
        return false;
    }
    if show == d.saved.is_some() {
        return true;
    }
    unsafe {
        let dc = GetWindowDC(d.window);
        if dc == 0 {
            return false;
        }
        let result = (|| {
            let mut pixels = [0; 256];
            for (i, p) in pixels.iter_mut().enumerate() {
                let x = d.at.x + (i % 16) as i32;
                let y = d.at.y + (i / 16) as i32;
                if let Some(old) = &d.saved {
                    if SetPixel(dc, x, y, old[i]) == u32::MAX {
                        return false;
                    }
                } else {
                    *p = GetPixel(dc, x, y);
                    if *p == u32::MAX {
                        return false;
                    }
                }
            }
            if show {
                if icon::DrawIcon(dc, d.at.x, d.at.y, d.icon) == 0 {
                    return false;
                }
                d.saved = Some(pixels)
            } else {
                d.saved = None
            }
            true
        })();
        ReleaseDC(d.window, dc);
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_BeginDrag(list: Handle, index: i32, x: i32, y: i32) -> i32 {
    unsafe {
        if (&raw const DRAG).as_ref().unwrap().is_some() {
            return 0;
        }
        let icon = ImageList_GetIcon(list, index, 1);
        if icon == 0 {
            return 0;
        }
        DRAG = Some(Drag {
            icon,
            hot: Point { x, y },
            window: 0,
            at: Point::default(),
            saved: None,
        });
        1
    }
}
unsafe fn reposition(d: &mut Drag, x: i32, y: i32, show: bool) -> bool {
    let (Some(x), Some(y)) = (x.checked_sub(d.hot.x), y.checked_sub(d.hot.y)) else {
        return false;
    };
    if x > i32::MAX - 16 || y > i32::MAX - 16 {
        return false;
    }
    if d.saved.is_some() && !unsafe { show_drag(d, false) } {
        return false;
    }
    d.at = Point { x, y };
    !show || unsafe { show_drag(d, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_DragEnter(window: Handle, x: i32, y: i32) -> i32 {
    unsafe {
        let Some(d) = (*(&raw mut DRAG)).as_mut() else {
            return 0;
        };
        if d.window != 0 || window == 0 {
            SetLastError(50);
            return 0;
        }
        d.window = window;
        if !reposition(d, x, y, true) {
            d.window = 0;
            return 0;
        }
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_DragMove(x: i32, y: i32) -> i32 {
    unsafe {
        let Some(d) = (*(&raw mut DRAG)).as_mut() else {
            return 0;
        };
        let show = d.saved.is_some();
        i32::from(d.window != 0 && reposition(d, x, y, show))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_DragShowNolock(show: i32) -> i32 {
    unsafe {
        i32::from(
            (*(&raw mut DRAG))
                .as_mut()
                .is_some_and(|d| show_drag(d, show != 0)),
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_DragLeave(window: Handle) -> i32 {
    unsafe {
        let Some(d) = (*(&raw mut DRAG)).as_mut() else {
            return 0;
        };
        if window != d.window || !show_drag(d, false) {
            return 0;
        }
        d.window = 0;
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImageList_EndDrag() {
    unsafe {
        if let Some(mut d) = (*(&raw mut DRAG)).take() {
            show_drag(&mut d, false);
            DestroyIcon(d.icon);
        }
    }
}
