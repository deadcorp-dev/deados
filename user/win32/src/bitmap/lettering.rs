//! Public GDI text records are derived from the session's loaded faces.
use super::*;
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
    unsafe {
        metrics.write(metrics_for(&f));
    }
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
    if local(dc) {
        return error(50);
    }
    let explicit = if options != 0 {
        Some(unsafe { rect.read() })
    } else {
        None
    };
    let mut align = 0;
    let mut position = Point::default();
    let mut clip = None;
    let success: bool = access(|t| {
        if let Some(style) = t.styles.iter().find(|s| s.dc == dc) {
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
            let color = native(abi::DC_BACKGROUND, dc as u64, 0, 0);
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
