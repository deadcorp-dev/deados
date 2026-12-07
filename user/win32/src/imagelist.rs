//! Resource-bitmap image lists, retained by COMCTL32 and borrowed by controls.
//! Only uncompressed, 16x16 classic bitmap-strip images are admitted.
use crate::*;
use alloc::vec::Vec;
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
        let Some(p) = find(handle) else {
            return false;
        };
        let list = (*p).as_ref().unwrap();
        let Some(image) = list.pixels.get(index as usize) else {
            return false;
        };
        let mut pixels = *image;
        let mask = list.mask;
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
