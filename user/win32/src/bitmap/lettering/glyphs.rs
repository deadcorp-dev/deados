//! Face and glyph queries on the selected session font.
use super::*;
pub(super) fn face_bytes(dc: Handle, font: &abi::FontDetails) -> Result<Vec<u8>, u32> {
    if font.bitmap != 0 {
        return Err(50);
    }
    let index = (0..7)
        .find(|i| {
            details(dc, i + 1).is_some_and(|f| f.name == font.name && f.weight == font.weight)
        })
        .ok_or(50u32)?;
    crate::dwrite::outline_bytes(index).map_err(|_| 50)
}
fn selected<T>(
    dc: Handle,
    f: impl FnOnce(&abi::FontDetails, &deados_truetype::Face<'_>) -> Result<T, u32>,
) -> Result<T, u32> {
    let font = details(dc, 0).ok_or(6u32)?;
    let bytes = face_bytes(dc, &font)?;
    let face = deados_truetype::Face::parse(&bytes).map_err(|_| 13u32)?;
    f(&font, &face)
}
fn scale(font: &abi::FontDetails, face: &deados_truetype::Face<'_>, value: i32) -> i32 {
    let units = i64::from(face.metrics().units_per_em);
    let n = i64::from(value) * i64::from(font.pixels);
    ((n + n.signum() * (units / 2)) / units) as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextFaceW(dc: Handle, n: i32, out: *mut u16) -> i32 {
    let Some(f) = details(dc, 0) else {
        return error(6);
    };
    let count = f.name.iter().position(|&x| x == 0).unwrap_or(32);
    if out.is_null() {
        return count as i32 + 1;
    }
    if n <= 0 {
        return error(87);
    }
    let len = count.min(n as usize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(f.name.as_ptr(), out, len);
        out.add(len).write(0)
    }
    len as i32 + 1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextFaceA(dc: Handle, n: i32, out: *mut u8) -> i32 {
    let mut name = [0u16; 33];
    let size = unsafe { GetTextFaceW(dc, 33, name.as_mut_ptr()) };
    if size == 0 {
        return 0;
    }
    if out.is_null() {
        return size;
    }
    if n <= 0 {
        return error(87);
    }
    let len = (size - 1).min(n - 1);
    unsafe { crate::ansi::copy(&name[..len as usize], out, n as u32) };
    len
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharWidthW(
    dc: Handle,
    first: u32,
    last: u32,
    out: *mut i32,
) -> i32 {
    if out.is_null() || first > last || last > 65535 {
        return error(87);
    }
    for c in first..=last {
        let mut size = Size::default();
        if unsafe { GetTextExtentPoint32W(dc, &(c as u16), 1, &mut size) } == 0 {
            return 0;
        }
        unsafe { out.add((c - first) as usize).write(size.width) }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharWidth32W(
    dc: Handle,
    first: u32,
    last: u32,
    out: *mut i32,
) -> i32 {
    unsafe { GetCharWidthW(dc, first, last, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharWidthA(
    dc: Handle,
    first: u32,
    last: u32,
    out: *mut i32,
) -> i32 {
    if out.is_null() || first > last || last > 255 {
        return error(87);
    }
    for byte in first..=last {
        let c = u32::from(nls::codepage::decode_byte(byte as u8));
        if unsafe { GetCharWidthW(dc, c, c, out.add((byte - first) as usize)) } == 0 {
            return 0;
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharWidth32A(
    dc: Handle,
    first: u32,
    last: u32,
    out: *mut i32,
) -> i32 {
    unsafe { GetCharWidthA(dc, first, last, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetGlyphIndicesW(
    dc: Handle,
    text: *const u16,
    n: i32,
    out: *mut u16,
    flags: u32,
) -> u32 {
    if text.is_null() || out.is_null() || n < 0 || flags & !1 != 0 {
        unsafe { SetLastError(87) };
        return u32::MAX;
    }
    selected(dc, |font, face| {
        let missing = if flags == 1 {
            65535
        } else {
            face.glyph_index(font.default_char.into())
        };
        for i in 0..n as usize {
            let glyph = face.glyph_index(unsafe { text.add(i).read() }.into());
            unsafe { out.add(i).write(if glyph == 0 { missing } else { glyph }) }
        }
        Ok(n as u32)
    })
    .unwrap_or_else(|e| {
        unsafe { SetLastError(e) };
        u32::MAX
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextExtentPointI(
    dc: Handle,
    ids: *const u16,
    n: i32,
    out: *mut Size,
) -> i32 {
    if out.is_null() || n < 0 || n != 0 && ids.is_null() {
        return error(87);
    }
    selected(dc, |font, face| {
        let mut width = 0i32;
        for i in 0..n as usize {
            let id = unsafe { ids.add(i).read() };
            if id >= face.glyph_count() {
                return Err(87);
            }
            width = width
                .checked_add(scale(font, face, face.advance(id).into()))
                .ok_or(534u32)?;
        }
        unsafe {
            out.write(Size {
                width,
                height: font.height,
            })
        }
        Ok(1)
    })
    .unwrap_or_else(error)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharABCWidthsW(
    dc: Handle,
    first: u32,
    last: u32,
    out: *mut [i32; 3],
) -> i32 {
    if first > last || last > 65535 || out.is_null() {
        return error(87);
    }
    selected(dc, |font, face| {
        for c in first..=last {
            let id = face.glyph_index(c);
            let [x, _, right, _] = face.design_bounds(id).map_err(|_| 13u32)?;
            let a = scale(font, face, face.left_bearing(id).into());
            let b = scale(font, face, i32::from(right) - i32::from(x)).max(0);
            let width = scale(font, face, face.advance(id).into());
            unsafe { out.add((c - first) as usize).write([a, b, width - a - b]) }
        }
        Ok(1)
    })
    .unwrap_or_else(error)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFontUnicodeRanges(dc: Handle, out: *mut u32) -> u32 {
    selected(dc, |_, face| {
        let mut ranges = 0usize;
        let mut total = 0;
        let mut first = 0u32;
        let mut len = 0u32;
        for c in 0..=65536 {
            if c < 65535 && !(0xd800..=0xdfff).contains(&c) && face.glyph_index(c) != 0 {
                if len == 0 {
                    first = c
                }
                len += 1;
                total += 1;
            } else if len > 0 {
                if !out.is_null() {
                    unsafe { out.add(4 + ranges).write(first | len << 16) }
                }
                ranges += 1;
                len = 0;
            }
        }
        let bytes = (16 + ranges * 4) as u32;
        if !out.is_null() {
            unsafe {
                out.cast::<[u32; 4]>()
                    .write([bytes, 0, total, ranges as u32])
            }
        }
        Ok(bytes)
    })
    .unwrap_or_else(error)
}
#[repr(C)]
pub struct GlyphMetrics {
    width: u32,
    height: u32,
    origin: Point,
    x: i16,
    y: i16,
}
const _: () = assert!(size_of::<GlyphMetrics>() == 20);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetGlyphOutlineW(
    dc: Handle,
    c: u32,
    format: u32,
    gm: *mut GlyphMetrics,
    _bytes: u32,
    _buf: *mut c_void,
    mat: *const [i32; 4],
) -> u32 {
    if gm.is_null()
        || mat.is_null()
        || format & !128 != 0
        || c > 65535
        || unsafe { mat.read_unaligned() } != [65536, 0, 0, 65536]
    {
        unsafe { SetLastError(50) };
        return u32::MAX;
    }
    selected(dc, |font, face| {
        let id = if format & 128 != 0 {
            c as u16
        } else {
            face.glyph_index(c)
        };
        let [l, b, r, t] = face.design_bounds(id).map_err(|_| 13u32)?;
        let scaled = |n: i16| scale(font, face, n.into());
        let x = i16::try_from(scale(font, face, face.advance(id).into())).map_err(|_| 534u32)?;
        unsafe {
            gm.write(GlyphMetrics {
                width: scaled(r).abs_diff(scaled(l)),
                height: scaled(t).abs_diff(scaled(b)),
                origin: Point {
                    x: scaled(l),
                    y: scaled(t),
                },
                x,
                y: 0,
            })
        }
        Ok(0)
    })
    .unwrap_or_else(|e| {
        unsafe { SetLastError(e) };
        u32::MAX
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetOutlineTextMetricsA(
    _dc: Handle,
    _bytes: u32,
    _out: *mut c_void,
) -> u32 {
    // Neither encoding has an OUTLINETEXTMETRIC provider yet.
    error(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharacterPlacementW(
    _dc: Handle,
    _text: *const u16,
    _count: i32,
    _extent: i32,
    _results: *mut c_void,
    _flags: u32,
) -> u32 {
    error(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetOutlineTextMetricsW(
    _dc: Handle,
    _bytes: u32,
    _out: *mut c_void,
) -> u32 {
    error(50)
}
// No process-private font installation service.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddFontMemResourceEx(
    _data: *const c_void,
    _size: u32,
    _reserved: *mut c_void,
    _count: *mut u32,
) -> Handle {
    error(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveFontMemResourceEx(_h: Handle) -> i32 {
    error(6)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharABCWidthsI(
    dc: Handle,
    first: u32,
    count: u32,
    ids: *const u16,
    out: *mut [i32; 3],
) -> i32 {
    if out.is_null() || count > 65536 {
        return error(87);
    }
    selected(dc, |font, face| {
        for i in 0..count as usize {
            let id = if ids.is_null() {
                first
                    .checked_add(i as u32)
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or(87u32)?
            } else {
                unsafe { ids.add(i).read() }
            };
            if id >= face.glyph_count() {
                return Err(87);
            }
            let [x, _, right, _] = face.design_bounds(id).map_err(|_| 13u32)?;
            let a = scale(font, face, face.left_bearing(id).into());
            let b = scale(font, face, i32::from(right) - i32::from(x)).max(0);
            let width = scale(font, face, face.advance(id).into());
            unsafe { out.add(i).write([a, b, width - a - b]) }
        }
        Ok(1)
    })
    .unwrap_or_else(error)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharABCWidthsFloatW(
    dc: Handle,
    first: u32,
    last: u32,
    out: *mut [f32; 3],
) -> i32 {
    unsafe { abc_float(dc, first, last, out, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharABCWidthsFloatA(
    dc: Handle,
    first: u32,
    last: u32,
    out: *mut [f32; 3],
) -> i32 {
    unsafe { abc_float(dc, first, last, out, true) }
}
unsafe fn abc_float(dc: Handle, first: u32, last: u32, out: *mut [f32; 3], ansi: bool) -> i32 {
    if first > last || last > 65535 || (ansi && last > 255) || out.is_null() {
        return error(87);
    }
    selected(dc, |font, face| {
        let unit = font.pixels as f32 / face.metrics().units_per_em as f32;
        for c in first..=last {
            let code = if ansi { u32::from(nls::codepage::decode_byte(c as u8)) } else { c };
            let id = face.glyph_index(code);
            let [x, _, right, _] = face.design_bounds(id).map_err(|_| 13u32)?;
            let a = face.left_bearing(id) as f32 * unit;
            let b = (right as f32 - x as f32).max(0.) * unit;
            let width = face.advance(id) as f32 * unit;
            unsafe { out.add((c - first) as usize).write([a, b, width - a - b]) }
        }
        Ok(1)
    })
    .unwrap_or_else(error)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveFontResourceExW(
    path: *const u16,
    flags: u32,
    reserved: *mut c_void,
) -> i32 {
    error(
        if path.is_null() || !reserved.is_null() || flags & !0x30 != 0 {
            87
        } else {
            50
        },
    )
}
