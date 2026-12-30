//! Public GDI text records are derived from the session's loaded faces.
use super::*;
mod glyphs;
mod shaping;
use deados_bindings::{LogFont, TextMetricW};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFontA(
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u32,
    underline: u32,
    strikeout: u32,
    charset: u32,
    output_precision: u32,
    clip_precision: u32,
    quality: u32,
    pitch_family: u32,
    face: *const u8,
) -> Handle {
    let mut name = [0u16; 32];
    if !face.is_null() {
        for i in 0..31 {
            let byte = unsafe { face.add(i).read() };
            if byte == 0 {
                break;
            }
            name[i] = nls::codepage::decode_byte(byte);
        }
    }
    unsafe {
        CreateFontW(
            height,
            width,
            escapement,
            orientation,
            weight,
            italic,
            underline,
            strikeout,
            charset,
            output_precision,
            clip_precision,
            quality,
            pitch_family,
            name.as_ptr(),
        )
    }
}

fn details(dc: Handle, entry: u32) -> Option<abi::FontDetails> {
    let font = if dc == 0 {
        0
    } else {
        unsafe { GetCurrentObject(dc, 6) }
    };
    if font == 0 {
        return None;
    }
    let mut result = abi::FontDetails::default();
    (native(
        abi::FONT_DETAILS,
        font as u64,
        entry as u64,
        (&raw mut result) as u64,
    ) == 1)
        .then_some(result)
}
fn metrics_for(f: &abi::FontDetails) -> TextMetricW {
    TextMetricW {
        height: f.height,
        ascent: f.ascent,
        descent: f.height - f.ascent,
        internal_leading: (f.height - f.pixels).max(0),
        external_leading: f.line_gap,
        average_width: f.average,
        max_width: f.maximum,
        weight: f.weight,
        aspect_x: 96,
        aspect_y: 96,
        first_char: f.first,
        last_char: f.last,
        default_char: f.default_char,
        break_char: f.break_char,
        pitch_and_family: f.pitch,
        ..Default::default()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextMetricsW(
    dc: Handle,
    metrics: *mut deados_bindings::TextMetricW,
) -> i32 {
    if metrics.is_null() {
        return error(87);
    }
    let Some(f) = details(dc, 0) else {
        return error(6);
    };
    let mut value = metrics_for(&f);
    let font = unsafe { GetCurrentObject(dc, 6) };
    if logical_font(font).is_some_and(|request| request.underline != 0) {
        value.underlined = 0xff;
    }
    unsafe { metrics.write(value) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFontLanguageInfo(dc: Handle) -> u32 {
    let Some(f) = details(dc, 0) else {
        unsafe { SetLastError(6) };
        return 0x8000;
    };
    // The installed Latin renderer does not perform shaping or reordering.
    // More than 256 glyphs cannot all be addressed via the single-byte ACP.
    if f.glyphs > 256 { 0x40000 } else { 0 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumFontsW(
    dc: Handle,
    face: *const u16,
    callback: Option<deados_bindings::FontEnumProcW>,
    param: isize,
) -> i32 {
    let Some(callback) = callback else {
        return error(87);
    };
    if !valid(dc) {
        return error(6);
    }
    let mut previous = [0; 32];
    let mut result = 1;
    for entry in 1..=8 {
        let Some(f) = details(dc, entry) else {
            return error(6);
        };
        if face.is_null() {
            if previous == f.name {
                continue;
            }
            previous = f.name;
        } else if unsafe { lstrcmpiW(face, f.name.as_ptr()) } != 0 {
            continue;
        }
        let metric = metrics_for(&f);
        let mut logical = LogFont::new(f.height, f.weight, "");
        logical.face = f.name;
        logical.width = f.average;
        logical.pitch_and_family = if f.pitch & 1 != 0 { 2 } else { 1 };
        let kind = if f.bitmap != 0 { 1 } else { 4 };
        result = unsafe { callback(&logical, &metric, kind, param) };
        if result == 0 {
            break;
        }
    }
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetTextAlign(dc: Handle, flags: u32) -> u32 {
    if flags & !31 != 0 || flags & 6 == 4 || flags & 24 == 16 || !valid(dc) {
        unsafe { SetLastError(87) };
        return u32::MAX;
    }
    access(|t| Ok(core::mem::replace(&mut t.style(dc)?.align, flags)))
}

fn put(dc: Handle, packet: abi::Text, clip: Option<&[Rect]>) -> bool {
    if local(dc) {
        return memory_text(dc, packet, clip);
    }
    if let Some(clip) = clip {
        clip.iter().all(|rect| {
            let item = abi::ClippedText {
                text: packet,
                clip: *rect,
            };
            native(abi::TEXT_CLIPPED, dc as u64, (&raw const item) as u64, 0) == 1
        })
    } else {
        native(abi::TEXT, dc as u64, (&raw const packet) as u64, 0) != u64::MAX
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtTextOutW(
    dc: Handle,
    x: i32,
    y: i32,
    options: u32,
    rect: *const Rect,
    text: *const u16,
    count: u32,
    spacing: *const i32,
) -> i32 {
    if options & !6 != 0
        || count > 512
        || (count != 0 && text.is_null())
        || (options != 0 && rect.is_null())
    {
        return error(87);
    }
    let explicit = if options != 0 {
        Some(unsafe { rect.read() })
    } else {
        None
    };
    let mut map = Mapping::default();
    let mut align = 0;
    let mut position = Point::default();
    let mut clip = None;
    let success: bool = access(|t| {
        if let Some(style) = t.styles.iter().find(|s| s.dc == dc) {
            map = style.mapping;
            align = style.align;
            position = style.position;
            if let Some(bands) = style.clip.as_ref() {
                clip = Some(regions::combine(bands, &[], 5)?);
            }
        }
        Ok(true)
    });
    if !success {
        return 0;
    }
    if let Some(area) = explicit {
        if options & 2 != 0 {
            let color = if local(dc) {
                memory_color(dc, true, None) as u64
            } else {
                native(abi::DC_BACKGROUND, dc as u64, 0, 0)
            };
            if color == u64::MAX {
                return error(6);
            }
            let brush = unsafe { CreateSolidBrush(color as u32) };
            if brush == 0 {
                return 0;
            }
            let filled = unsafe { FillRect(dc, &area, brush) };
            unsafe {
                DeleteObject(brush);
            }
            if filled == 0 {
                return 0;
            }
        }
        if options & 4 != 0 {
            let area = map.rect(area);
            let r = if area.left < area.right && area.top < area.bottom {
                core::slice::from_ref(&area)
            } else {
                &[]
            };
            let bands = if let Some(current) = clip.as_ref() {
                regions::combine(current, r, 1)
            } else {
                regions::combine(r, &[], 5)
            };
            clip = Some(match bands {
                Ok(b) => b,
                Err(e) => return error(e),
            });
        }
    }
    if count == 0 {
        return i32::from(valid(dc));
    }
    let update = align & 1 != 0;
    let (mut x, mut y) = if update {
        (position.x, position.y)
    } else {
        (x, y)
    };
    let mut advances = [0; 512];
    let spacing = if spacing.is_null() && extra_spacing(dc) != 0 {
        for (i, dx) in advances[..count as usize].iter_mut().enumerate() {
            let mut size = Size::default();
            if unsafe { GetTextExtentPoint32W(dc, text.add(i), 1, &mut size) } == 0 {
                return 0;
            }
            *dx = size.width;
        }
        advances.as_ptr()
    } else {
        spacing
    };
    let mut advance = 0i32;
    if align != 0 {
        let mut size = Size::default();
        if unsafe { GetTextExtentPoint32W(dc, text, count as i32, &mut size) } == 0 {
            return 0;
        }
        if spacing.is_null() {
            advance = size.width;
        } else {
            for i in 0..count as usize {
                let Some(v) = advance.checked_add(unsafe { spacing.add(i).read() }) else {
                    return error(87);
                };
                advance = v;
            }
        }
        let dx = match align & 6 {
            2 => advance,
            6 => advance / 2,
            _ => 0,
        };
        let dy = match align & 24 {
            8 => size.height,
            24 => match details(dc, 0) {
                Some(f) => f.ascent,
                None => return error(6),
            },
            _ => 0,
        };
        let (Some(left), Some(top)) = (x.checked_sub(dx), y.checked_sub(dy)) else {
            return error(87);
        };
        x = left;
        y = top;
    }
    let (x, y) = map.device(x, y);
    let mut packet = abi::Text {
        x,
        y,
        text: text as u64,
        units: count,
        reserved: 0,
    };
    if spacing.is_null() {
        if !put(dc, packet, clip.as_deref()) {
            return 0;
        }
    } else {
        packet.units = 1;
        for i in 0..count as usize {
            packet.text = unsafe { text.add(i) } as u64;
            if !put(dc, packet, clip.as_deref()) {
                return 0;
            }
            let Some(next) = packet.x.checked_add(unsafe { spacing.add(i).read() }) else {
                return error(87);
            };
            packet.x = next;
        }
    }
    if update {
        let Some(end) = position.x.checked_add(advance) else {
            return error(87);
        };
        return access(|t| {
            t.style(dc)?.position.x = end;
            Ok(1)
        });
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFontData(
    dc: Handle,
    table: u32,
    offset: u32,
    buffer: *mut c_void,
    count: u32,
) -> u32 {
    let Some(font) = details(dc, 0) else {
        return u32::MAX;
    };
    let Ok(bytes) = glyphs::face_bytes(dc, &font) else {
        return u32::MAX;
    };
    let data = if table == 0 {
        bytes.as_slice()
    } else {
        let Ok(face) = deados_truetype::Face::parse(&bytes) else {
            return u32::MAX;
        };
        let Ok(Some(data)) = face.table(&table.to_le_bytes()) else {
            return u32::MAX;
        };
        data
    };
    let Some(src) = data.get(offset as usize..) else {
        return u32::MAX;
    };
    if buffer.is_null() || count == 0 {
        return src.len() as u32;
    }
    let size = src.len().min(count as usize);
    unsafe {
        core::ptr::copy_nonoverlapping(src.as_ptr(), buffer.cast(), size);
    }
    size as u32
}

// The FONTENUMPROC parameters point to the leading members of
// ENUMLOGFONTEXW and NEWTEXTMETRICEXW when invoked by EnumFontFamiliesExW.
#[repr(C)]
struct Family {
    font: LogFont,
    full: [u16; 64],
    style: [u16; 32],
    script: [u16; 32],
}
#[repr(C)]
struct ExtendedMetrics {
    metric: TextMetricW,
    flags: u32,
    em: u32,
    cell: u32,
    average: u32,
    signature: [u32; 6],
}
const _: () = {
    assert!(size_of::<Family>() == 348 && core::mem::offset_of!(Family, full) == 92);
    assert!(
        size_of::<ExtendedMetrics>() == 100
            && core::mem::offset_of!(ExtendedMetrics, signature) == 76
    );
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumFontFamiliesExW(
    dc: Handle,
    filter: *const LogFont,
    callback: Option<deados_bindings::FontEnumProcW>,
    param: isize,
    flags: u32,
) -> i32 {
    let Some(callback) = callback else {
        return error(87);
    };
    if filter.is_null() || flags != 0 {
        return error(87);
    }
    let mut face = unsafe { (*filter).face };
    face[31] = 0;
    let charset = unsafe { (*filter).charset };
    if !valid(dc) {
        return error(6);
    }
    let mut result = 1;
    // The current GDI catalog exposes the Latin charset.
    if !matches!(charset, 0 | 1) {
        return result;
    }
    for index in 1..=16 {
        let Some(f) = details(dc, index) else {
            if index > 8 { break; }
            return error(6);
        };
        if face[0] != 0 && unsafe { lstrcmpiW(face.as_ptr(), f.name.as_ptr()) } != 0 {
            continue;
        }
        let mut entry = Family {
            font: LogFont::new(f.height, f.weight, ""),
            full: [0; 64],
            style: [0; 32],
            script: [0; 32],
        };
        entry.font.face = f.name;
        entry.font.width = f.average;
        entry.font.charset = 0;
        entry.font.pitch_and_family = if f.pitch & 1 != 0 { 2 } else { 1 };
        entry.full[..32].copy_from_slice(&f.name);
        let bold = f.weight >= 700;
        let style = if bold { "Bold" } else { "Regular" };
        for (unit, c) in entry.style.iter_mut().zip(style.encode_utf16()) {
            *unit = c;
        }
        for (unit, c) in entry.script.iter_mut().zip("Western".encode_utf16()) {
            *unit = c;
        }
        if bold {
            let n = f.name.iter().position(|&x| x == 0).unwrap_or(32);
            for (unit, c) in entry.full[n..].iter_mut().zip(" Bold".encode_utf16()) {
                *unit = c;
            }
        }
        let metric = ExtendedMetrics {
            metric: metrics_for(&f),
            flags: if bold { 32 } else { 64 },
            em: f.pixels as u32,
            cell: f.height as u32,
            average: f.average as u32,
            signature: [1, 0, 0, 0, 1, 0],
        };
        result = unsafe {
            callback(
                &entry.font,
                &metric.metric,
                if f.bitmap != 0 { 1 } else { 4 },
                param,
            )
        };
        if result == 0 {
            break;
        }
    }
    result
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FontA {
    fields: [i32; 5],
    attributes: [u8; 8],
    face: [u8; 32],
}
impl FontA {
    pub(crate) fn from_logical(input: &abi::LogicalFont) -> Self {
        let mut font = Self { fields: [0; 5], attributes: [0; 8], face: [0; 32] };
        // LOGFONTA and LOGFONTW share the prefix ending at lfFaceName.
        unsafe { core::ptr::copy_nonoverlapping(core::ptr::from_ref(input).cast::<u8>(), (&raw mut font).cast(), 28) };
        for (byte, ch) in font.face.iter_mut().zip(input.face) {
            if ch == 0 { break; }
            *byte = crate::nls::codepage::encode_scalar(char::from_u32(ch as u32).unwrap_or('?'));
        }
        font
    }
}
#[repr(C)]
pub struct MetricsA {
    fields: [i32; 11],
    chars: [u8; 4],
    attributes: [u8; 5],
}
const _: () = {
    assert!(size_of::<FontA>() == 60 && core::mem::offset_of!(FontA, face) == 28);
    assert!(core::mem::offset_of!(abi::LogicalFont, face) == 28);
    assert!(size_of::<MetricsA>() == 56 && core::mem::offset_of!(MetricsA, chars) == 44);
    assert!(core::mem::offset_of!(TextMetricW, first_char) == 44);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFontIndirectA(input: *const FontA) -> Handle {
    let Some(font) = (unsafe { input.as_ref() }) else {
        return error(87);
    };
    let mut wide = abi::LogicalFont::default();
    unsafe { core::ptr::copy_nonoverlapping(input.cast::<u8>(), (&raw mut wide).cast::<u8>(), 28) }
    for (out, &b) in wide.face.iter_mut().zip(font.face.iter()) {
        if b == 0 {
            break;
        }
        *out = crate::nls::codepage::decode_byte(b)
    }
    unsafe { CreateFontIndirectW(&wide) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextMetricsA(dc: Handle, out: *mut MetricsA) -> i32 {
    if out.is_null() {
        return error(87);
    }
    let mut metrics = core::mem::MaybeUninit::uninit();
    if unsafe { GetTextMetricsW(dc, metrics.as_mut_ptr()) } == 0 {
        return 0;
    }
    let m = unsafe { metrics.assume_init() };
    unsafe { out.write(ansi_metrics(&m)) };
    1
}

fn ansi_metrics(m: &TextMetricW) -> MetricsA {
    let chars = [m.first_char, m.last_char, m.default_char, m.break_char].map(|u| u.min(255) as u8);
    MetricsA {
            fields: [
                m.height,
                m.ascent,
                m.descent,
                m.internal_leading,
                m.external_leading,
                m.average_width,
                m.max_width,
                m.weight,
                m.overhang,
                m.aspect_x,
                m.aspect_y,
            ],
            chars,
            attributes: [
                m.italic,
                m.underlined,
                m.struck_out,
                m.pitch_and_family,
                m.charset,
            ],
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCharABCWidthsA(
    _dc: Handle,
    _first: u32,
    _last: u32,
    _abc: *mut i32,
) -> i32 {
    // The font provider does not expose glyph bearings.
    error(50)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddFontResourceExW(
    path: *const u16,
    flags: u32,
    reserved: *mut c_void,
) -> i32 {
    if path.is_null() || !reserved.is_null() || flags & !0x30 != 0 {
        return error(87);
    }
    unsafe {
        let file = CreateFileW(path, 0x80000000, 7, core::ptr::null(), 3, 0, 0);
        if file == usize::MAX {
            return 0;
        }
        let result = native(abi::ADD_FONT_FILE, file as u64, flags.into(), 0);
        CloseHandle(file);
        if result == 1 { 1 } else { error(50) }
    }
}

#[inline(always)]
fn blend_text_swar(ink_pack: u64, base: u32, alpha: u32) -> u32 {
    let b = u64::from(base);
    let bp = ((b & 0xff_0000) << 16) | ((b & 0x00_ff00) << 8) | (b & 0x00_00ff);
    let a = u64::from(alpha);
    let t = ink_pack * a + bp * (255 - a) + 0x0000_007f_007f_007f;
    let q = ((t + ((t >> 8) & 0x0000_00ff_00ff_00ff) + 0x0000_0001_0001_0001) >> 8)
        & 0x0000_00ff_00ff_00ff;
    (((q >> 16) as u32) & 0xff_0000) | (((q >> 8) as u32) & 0x00_ff00) | ((q as u32) & 0x00_00ff)
}

// Render the selected session font into coverage tiles. Only the process
// accesses the bitmap, including caller-writable DIB section storage.
fn memory_text(dc: Handle, packet: abi::Text, clip: Option<&[Rect]>) -> bool {
    use abi::{MASK_HEIGHT, MASK_WIDTH};
    access(|t| {
        let d = *t.dc(dc)?;
        let style = t.style(dc)?;
        let ink = bits::rgb(style.text) & 0x00ff_ffff;
        let background = bits::rgb(style.background) & 0x00ff_ffff;
        let image = t.surface(dc)?;
        let mut size = Size::default();
        if native(abi::FONT_EXTENT, d.font as u64, (&raw const packet) as u64, (&raw mut size) as u64) != 1 {
            return Err(87);
        }
        let left = packet.x.max(0);
        let top = packet.y.max(0);
        let right = packet.x.saturating_add(size.width).min(image.width as i32);
        let bottom = packet.y.saturating_add(size.height).min(image.height as i32);
        if left >= right || top >= bottom {
            return Ok(true);
        }
        let opaque = d.background_mode == 2;
        let f = u64::from(ink);
        let ink_pack = ((f & 0xff_0000) << 16) | ((f & 0x00_ff00) << 8) | (f & 0x00_00ff);
        let mut tile: abi::FontMask = [0; MASK_WIDTH * MASK_HEIGHT];
        for y in (top..bottom).step_by(MASK_HEIGHT) {
            let th = MASK_HEIGHT.min((bottom - y) as usize);
            let tile_bottom = y + th as i32;
            for x in (left..right).step_by(MASK_WIDTH) {
                let tw = MASK_WIDTH.min((right - x) as usize);
                let tile_right = x + tw as i32;
                let tile_rect = Rect {
                    left: x,
                    top: y,
                    right: tile_right,
                    bottom: tile_bottom,
                };
                if let Some(bands) = clip
                    && !bands.iter().any(|r| {
                        r.left < tile_right && r.right > x && r.top < tile_bottom && r.bottom > y
                    })
                {
                    continue;
                }
                let run = abi::Text { x: packet.x - x, y: packet.y - y, ..packet };
                if native(abi::FONT_MASK, d.font as u64, (&raw const run) as u64, tile.as_mut_ptr() as u64) != 1 {
                    return Err(50);
                }
                let bands = clip.unwrap_or(core::slice::from_ref(&tile_rect));
                if image.depth == 32 {
                    let dst_ptr = image.pixel_ptr();
                    for band in bands {
                        let x0 = band.left.max(x);
                        let x1 = band.right.min(tile_right);
                        let y0 = band.top.max(y);
                        let y1 = band.bottom.min(tile_bottom);
                        if x0 >= x1 || y0 >= y1 {
                            continue;
                        }
                        let c0 = (x0 - x) as usize;
                        let c1 = (x1 - x) as usize;
                        for py in y0..y1 {
                            let row = (py - y) as usize;
                            let mask_row = &tile[row * MASK_WIDTH + c0..row * MASK_WIDTH + c1];
                            let dst_row = unsafe {
                                core::slice::from_raw_parts_mut(
                                    dst_ptr.add(image.row_words(py as usize) + x0 as usize),
                                    c1 - c0,
                                )
                            };
                            if opaque {
                                for (dst, &alpha) in dst_row.iter_mut().zip(mask_row) {
                                    *dst = if alpha == 0 {
                                        background
                                    } else if alpha == 255 {
                                        ink
                                    } else {
                                        blend_text_swar(ink_pack, background, u32::from(alpha))
                                    };
                                }
                            } else {
                                for (dst, &alpha) in dst_row.iter_mut().zip(mask_row) {
                                    if alpha == 0 {
                                        continue;
                                    }
                                    *dst = if alpha == 255 {
                                        ink
                                    } else {
                                        blend_text_swar(ink_pack, *dst, u32::from(alpha))
                                    };
                                }
                            }
                        }
                    }
                } else {
                    for band in bands {
                        let x0 = band.left.max(x);
                        let x1 = band.right.min(tile_right);
                        let y0 = band.top.max(y);
                        let y1 = band.bottom.min(tile_bottom);
                        if x0 >= x1 || y0 >= y1 {
                            continue;
                        }
                        for py in y0..y1 {
                            let row = (py - y) as usize;
                            for px in x0..x1 {
                                let col = (px - x) as usize;
                                let alpha = tile[row * MASK_WIDTH + col];
                                let pixel = if opaque {
                                    if alpha == 0 {
                                        background
                                    } else if alpha == 255 {
                                        ink
                                    } else {
                                        blend_text_swar(ink_pack, background, u32::from(alpha))
                                    }
                                } else if alpha == 0 {
                                    continue;
                                } else if alpha == 255 {
                                    ink
                                } else {
                                    let base = image.read(px as usize, py as usize);
                                    blend_text_swar(ink_pack, base, u32::from(alpha))
                                };
                                image.write(px as usize, py as usize, pixel);
                            }
                        }
                    }
                }
            }
        }
        Ok(true)
    })
}

pub type FontEnumProcA = unsafe extern "system" fn(*const FontA, *const MetricsA, u32, isize) -> i32;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumFontsA(
    dc: Handle,
    face: *const u8,
    callback: Option<FontEnumProcA>,
    param: isize,
) -> i32 {
    let Some(callback) = callback else {
        return error(87);
    };
    let mut args = (callback, param);
    unsafe extern "system" fn visit(
        logical: *const LogFont, metric: *const TextMetricW, kind: u32, data: isize,
    ) -> i32 {
        let (callback, param) = unsafe { *(data as *const (FontEnumProcA, isize)) };
        let mut font = FontA { fields: [0; 5], attributes: [0; 8], face: [0; 32] };
        unsafe { core::ptr::copy_nonoverlapping(logical.cast::<u8>(), (&raw mut font).cast(), 28) };
        for (byte, ch) in font.face.iter_mut().zip(unsafe { (*logical).face }) {
            *byte = crate::nls::codepage::encode_scalar(char::from_u32(ch as u32).unwrap_or('?'));
        }
        let m = ansi_metrics(unsafe { &*metric });
        unsafe { callback(&font, &m, kind, param) }
    }
    let name = if face.is_null() {
        None
    } else {
        match unsafe { files::WideName::from_ansi(face) } {
            Ok(name) => Some(name),
            Err(e) => return error(e),
        }
    };
    let face = name.as_ref().map_or(core::ptr::null(), |name| name.as_ptr());
    unsafe { EnumFontsW(dc, face, Some(visit), (&raw mut args) as isize) }
}

pub(crate) fn extra_spacing(dc: Handle) -> i32 {
    access(|t| Ok(t.styles.iter().find(|s| s.dc == dc).map_or(0, |s| s.extra)))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetTextCharacterExtra(dc: Handle, extra: i32) -> i32 {
    access(|t| Ok(Some(core::mem::replace(&mut t.style(dc)?.extra, extra)))).unwrap_or(i32::MIN)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TranslateCharsetInfo(
    source: *const u32,
    out: *mut [u32; 8],
    flags: u32,
) -> i32 {
    // CHARSETINFO consists of the charset, ANSI code page, four Unicode
    // subrange masks and two code page masks.
    const CHARSETS: &[(u32, u32, u32)] = &[
        (0, 1252, 0),
        (238, 1250, 1),
        (204, 1251, 2),
        (161, 1253, 3),
        (162, 1254, 4),
        (177, 1255, 5),
        (178, 1256, 6),
        (186, 1257, 7),
        (163, 1258, 8),
        (222, 874, 16),
        (128, 932, 17),
        (134, 936, 18),
        (129, 949, 19),
        (136, 950, 20),
        (130, 1361, 21),
        (2, 42, 31),
    ];
    if out.is_null() || !matches!(flags, 1..=3) || flags == 3 && source.is_null() {
        return error(87);
    }
    let value = if flags == 3 {
        unsafe { source.read_unaligned() }
    } else {
        source as usize as u32
    };
    for &(charset, page, bit) in CHARSETS {
        let flag = 1u32 << bit;
        if match flags {
            1 => charset == value,
            2 => page == value,
            _ => value & flag != 0,
        } {
            unsafe { out.write([charset, page, 0, 0, 0, 0, flag, 0]) };
            return 1;
        }
    }
    0
}
#[repr(C)]
struct FamilyA {
    font: FontA,
    full: [u8; 64],
    style: [u8; 32],
    script: [u8; 32],
}
#[repr(C)]
struct ExtendedMetricsA {
    metric: MetricsA,
    flags: u32,
    em: u32,
    cell: u32,
    average: u32,
    signature: [u32; 6],
}
const _: () = {
    assert!(size_of::<FamilyA>() == 188 && core::mem::offset_of!(FamilyA, full) == 60);
    assert!(
        size_of::<ExtendedMetricsA>() == 96
            && core::mem::offset_of!(ExtendedMetricsA, signature) == 72
    );
};
unsafe fn enumerate_ansi(
    dc: Handle,
    filter: &LogFont,
    callback: Option<FontEnumProcA>,
    param: isize,
) -> i32 {
    let Some(callback) = callback else {
        return error(87);
    };
    let mut args = (callback, param);
    unsafe extern "system" fn visit(
        logical: *const LogFont,
        metric: *const TextMetricW,
        kind: u32,
        data: isize,
    ) -> i32 {
        let (callback, param) = unsafe { *(data as *const (FontEnumProcA, isize)) };
        let f = unsafe { &*logical.cast::<Family>() };
        let m = unsafe { &*metric.cast::<ExtendedMetrics>() };
        fn encoded<const N: usize>(text: [u16; N]) -> [u8; N] {
            text.map(|u| {
                crate::nls::codepage::encode_scalar(char::from_u32(u as u32).unwrap_or('?'))
            })
        }
        let font = FamilyA {
            font: FontA::from_logical(unsafe { &*logical.cast() }),
            full: encoded(f.full),
            style: encoded(f.style),
            script: encoded(f.script),
        };
        let metrics = ExtendedMetricsA {
            metric: ansi_metrics(&m.metric),
            flags: m.flags,
            em: m.em,
            cell: m.cell,
            average: m.average,
            signature: m.signature,
        };
        unsafe { callback(&font.font, &metrics.metric, kind, param) }
    }
    unsafe { EnumFontFamiliesExW(dc, filter, Some(visit), (&raw mut args) as isize, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumFontFamiliesExA(
    dc: Handle,
    filter: *const FontA,
    callback: Option<FontEnumProcA>,
    param: isize,
    flags: u32,
) -> i32 {
    let Some(f) = (unsafe { filter.as_ref() }) else {
        return error(87);
    };
    if flags != 0 {
        return error(87);
    }
    let mut logical = LogFont::new(0, 0, "");
    logical.charset = f.attributes[3];
    logical.face = f.face.map(crate::nls::codepage::decode_byte);
    unsafe { enumerate_ansi(dc, &logical, callback, param) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumFontFamiliesA(
    dc: Handle,
    face: *const u8,
    callback: Option<FontEnumProcA>,
    param: isize,
) -> i32 {
    let mut logical = LogFont::new(0, 0, "");
    logical.charset = 1;
    if !face.is_null() {
        for i in 0..31 {
            let b = unsafe { face.add(i).read() };
            if b == 0 {
                break;
            }
            logical.face[i] = crate::nls::codepage::decode_byte(b)
        }
    }
    unsafe { enumerate_ansi(dc, &logical, callback, param) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddFontResourceExA(
    path: *const u8,
    flags: u32,
    reserved: *mut c_void,
) -> i32 {
    match unsafe { crate::ansi::wide(path) } {
        Ok(s) => unsafe { AddFontResourceExW(crate::ansi::optional(&s), flags, reserved) },
        Err(code) => error(code),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AddFontResourceA(path: *const u8) -> i32 {
    unsafe { AddFontResourceExA(path, 0, core::ptr::null_mut()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveFontResourceA(path: *const u8) -> i32 {
    match unsafe { crate::ansi::wide(path) } {
        Ok(s) => unsafe {
            glyphs::RemoveFontResourceExW(crate::ansi::optional(&s), 0, core::ptr::null_mut())
        },
        Err(code) => error(code),
    }
}
