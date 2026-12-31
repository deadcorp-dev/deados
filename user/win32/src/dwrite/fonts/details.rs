//! IDWriteFontFace1 through IDWriteFontFace3 from the published dwrite_1.h,
//! dwrite_2.h and dwrite_3.h declarations. The values come from the face's
//! own tables. Every outline is local, so locality equals coverage.
use super::*;
use deados_truetype::Smoothing;

const NO_COLOR: i32 = 0x8898500cu32 as i32;

// DWRITE_FONT_METRICS1 holds the ten DWRITE_FONT_METRICS words, the glyph
// box, the subscript and superscript placement and a 32-bit BOOL.
type Metrics1 = [u16; 24];
const _: () = assert!(size_of::<Metrics1>() == 48);

fn word(face: Face<'_>, tag: &[u8; 4], at: usize) -> u16 {
    let bytes = face
        .table(tag)
        .ok()
        .flatten()
        .and_then(|t| t.get(at..at + 2));
    bytes.map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}
fn present(face: Face<'_>, tag: &[u8; 4]) -> bool {
    matches!(face.table(tag), Ok(Some(_)))
}
/// Typographic ascent and descent from OS/2, both normally positive. Vertical
/// metrics of faces without their own `vmtx` table derive from this height.
pub(super) fn typographic(face: Face<'_>) -> [i32; 2] {
    let signed = |at| i32::from(word(face, b"OS/2", at) as i16);
    [signed(68), -signed(70)]
}
pub(super) fn typographic_gap(face: Face<'_>) -> u16 {
    word(face, b"OS/2", 72)
}

fn extended(face: Face<'_>) -> Metrics1 {
    let mut m = [0; 24];
    m[..10].copy_from_slice(&dimensions(face));
    let os2 = |at| word(face, b"OS/2", at);
    // Left, top, right and bottom of the box around every glyph.
    m[10..14].copy_from_slice(&[36, 42, 40, 38].map(|at| word(face, b"head", at)));
    // Position and size. OS/2 measures a subscript's offset downward.
    m[14..18].copy_from_slice(&[os2(14), os2(16).wrapping_neg(), os2(10), os2(12)]);
    m[18..22].copy_from_slice(&[22, 24, 18, 20].map(os2));
    m[22] = u16::from(uses_typographic(face));
    m
}
pub(super) unsafe extern "system" fn metrics(this: This, out: *mut Metrics1) {
    if !out.is_null() {
        unsafe { out.write(extended(source(this))) }
    }
}
pub(super) unsafe extern "system" fn compatible(
    this: This,
    em: f32,
    dpi: f32,
    transform: *const [f32; 6],
    out: *mut Metrics1,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let mut m = extended(unsafe { source(this) });
    let factor = match unsafe { scale(em, dpi, transform, m[0]) } {
        Ok(k) => k,
        Err(hr) => {
            unsafe { out.write([0; 24]) }
            return hr;
        }
    };
    snap_metrics(&mut m[..10], factor);
    for v in &mut m[10..22] {
        *v = snap(i32::from(*v as i16), factor).clamp(-32768, 32767) as u16;
    }
    unsafe { out.write(m) }
    0
}
pub(super) unsafe extern "system" fn caret(this: This, out: *mut [u16; 3]) {
    if !out.is_null() {
        let face = unsafe { source(this) };
        // Slope rise, slope run and offset.
        unsafe { out.write([18, 20, 22].map(|at| word(face, b"hhea", at))) }
    }
}
pub(super) unsafe extern "system" fn ranges(
    this: This,
    capacity: u32,
    out: *mut [u32; 2],
    actual: *mut u32,
) -> i32 {
    if actual.is_null() {
        return POINTER;
    }
    if capacity != 0 && out.is_null() {
        return INVALID;
    }
    // A short buffer receives the ranges that fit. Spare entries become zero.
    let mut count = 0;
    for (first, last) in unsafe { source(this) }.character_ranges() {
        if count < capacity {
            unsafe { out.add(count as usize).write([first, last]) }
        }
        count += 1;
    }
    for i in count..capacity {
        unsafe { out.add(i as usize).write([0; 2]) }
    }
    unsafe { actual.write(count) }
    if count > capacity { SHORT } else { 0 }
}
pub(super) unsafe extern "system" fn monospaced(this: This) -> i32 {
    let m = *unsafe { source(this) }.metrics();
    // PANOSE proportion 9 is monospaced within the Latin text family.
    i32::from(m.fixed_pitch || m.panose[0] == 2 && m.panose[3] == 9)
}

// Advances along the baseline. A sideways glyph advances by the typographic
// height. An unknown index measures as the missing glyph.
fn advance(face: Face<'_>, id: u16, sideways: bool) -> i32 {
    if sideways {
        let [up, down] = typographic(face);
        up + down
    } else {
        face.advance(if id < face.glyph_count() { id } else { 0 })
            .into()
    }
}
unsafe fn advances(
    face: Face<'_>,
    n: u32,
    ids: *const u16,
    out: *mut i32,
    sideways: i32,
    fit: impl Fn(i32) -> i32,
) -> i32 {
    if n != 0 && (ids.is_null() || out.is_null()) {
        return INVALID;
    }
    if sideways != 0 && present(face, b"vmtx") {
        return UNSUPPORTED;
    }
    for i in 0..n as usize {
        unsafe {
            let width = advance(face, ids.add(i).read(), sideways != 0);
            out.add(i).write(fit(width))
        }
    }
    0
}
pub(super) unsafe extern "system" fn design_advances(
    this: This,
    n: u32,
    ids: *const u16,
    out: *mut i32,
    sideways: i32,
) -> i32 {
    unsafe { advances(source(this), n, ids, out, sideways, |v| v) }
}
pub(super) unsafe extern "system" fn compatible_advances(
    this: This,
    em: f32,
    dpi: f32,
    transform: *const [f32; 6],
    _natural: i32,
    sideways: i32,
    n: u32,
    ids: *const u16,
    out: *mut i32,
) -> i32 {
    let face = unsafe { source(this) };
    let units = face.metrics().units_per_em;
    match unsafe { glyph_scale(em, dpi, transform, units) } {
        // Text below half a pixel has no width.
        Ok(factor) => unsafe {
            advances(face, n, ids, out, sideways, |v| {
                if factor > 0.0 { snap(v, factor) } else { 0 }
            })
        },
        Err(hr) => {
            if !out.is_null() {
                unsafe { ptr::write_bytes(out, 0, n as usize) }
            }
            hr
        }
    }
}
pub(super) unsafe extern "system" fn kerning(
    this: This,
    n: u32,
    ids: *const u16,
    out: *mut i32,
) -> i32 {
    if n != 0 && (ids.is_null() || out.is_null()) {
        return INVALID;
    }
    let face = unsafe { source(this) };
    let paired = face.has_kerning();
    for i in 0..n as usize {
        let adjust = if paired && i + 1 < n as usize {
            unsafe { face.kerning(ids.add(i).read(), ids.add(i + 1).read()) }
        } else {
            0
        };
        unsafe { out.add(i).write(adjust.into()) }
    }
    0
}
pub(super) unsafe extern "system" fn has_kerning(this: This) -> i32 {
    unsafe { source(this) }.has_kerning().into()
}
pub(super) unsafe extern "system" fn vertical(
    this: This,
    n: u32,
    nominal: *const u16,
    out: *mut u16,
) -> i32 {
    if n != 0 && (nominal.is_null() || out.is_null()) {
        return INVALID;
    }
    match unsafe { source(this) }.substitutes(b"vert") {
        // Without the feature every glyph is its own vertical variant.
        Ok(false) => unsafe {
            ptr::copy(nominal, out, n as usize);
            0
        },
        Ok(true) => UNSUPPORTED,
        Err(_) => FAIL,
    }
}
pub(super) unsafe extern "system" fn has_vertical(this: This) -> i32 {
    unsafe { source(this) }
        .substitutes(b"vert")
        .unwrap_or(false)
        .into()
}

pub(super) unsafe extern "system" fn is_color(this: This) -> i32 {
    let face = unsafe { source(this) };
    [b"COLR", b"SVG ", b"CBDT", b"sbix"]
        .iter()
        .any(|tag| present(face, tag))
        .into()
}
/// CPAL counts palettes at offset 4 and the entries of each one at offset 2.
pub(super) unsafe extern "system" fn palette<const AT: usize>(this: This) -> u32 {
    word(unsafe { source(this) }, b"CPAL", AT).into()
}
pub(super) unsafe extern "system" fn palette_entries(
    this: This,
    _palette: u32,
    _first: u32,
    _n: u32,
    _out: *mut [f32; 4],
) -> i32 {
    if present(unsafe { source(this) }, b"CPAL") {
        UNSUPPORTED
    } else {
        NO_COLOR
    }
}

/// How to draw text of `px` device pixels per em, as a rendering mode and a
/// grid fit mode. `params` can select the rendering mode itself. Geometry
/// sinks are unavailable, so large text is never directed to outlines.
unsafe fn choose(
    face: Face<'_>,
    px: f32,
    upright: bool,
    measure: u32,
    params: This,
) -> Result<[u32; 2], i32> {
    if measure > 2 {
        return Err(INVALID);
    }
    let requested = if params.is_null() {
        0
    } else {
        // IDWriteRenderingParams::GetRenderingMode, including caller implementations.
        let table = unsafe { params.cast::<*const Method>().read() };
        let get: unsafe extern "system" fn(This) -> u32 =
            unsafe { core::mem::transmute((*table.add(7)).0) };
        unsafe { get(params) }
    };
    let ppem = nearest(px).clamp(0, 0xffff) as u16;
    let smoothing = face.smoothing(ppem).unwrap_or(Smoothing {
        symmetric: true,
        grid_fit: true,
    });
    // DWRITE_GRID_FIT_MODE_DISABLED and DWRITE_GRID_FIT_MODE_ENABLED.
    let fit = 1 + u32::from(smoothing.grid_fit);
    Ok(match (requested, measure) {
        (0, 0) => [4 + u32::from(smoothing.symmetric || !upright), fit],
        (0, gdi) => [1 + gdi, 2],
        (1..=3, _) => [requested, 2],
        (4 | 5, _) => [requested, fit],
        _ => [requested, 1],
    })
}
pub(super) unsafe extern "system" fn recommended(
    this: This,
    em: f32,
    dpi: f32,
    measure: u32,
    params: This,
    out: *mut u32,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let choice = if params.is_null() {
        Err(INVALID)
    } else {
        unsafe { choose(source(this), em * dpi, true, measure, params) }
    };
    unsafe { out.write(choice.map_or(0, |[mode, _]| mode)) }
    choice.err().unwrap_or(0)
}
unsafe fn recommend(
    this: This,
    em: f32,
    dpi: [f32; 2],
    transform: *const [f32; 6],
    sideways: i32,
    threshold: u32,
    measure: u32,
    params: This,
) -> Result<[u32; 2], i32> {
    if threshold > 1 {
        return Err(INVALID);
    }
    let mut px = em * dpi[0].max(dpi[1]) / 96.0;
    let mut upright = sideways == 0;
    if !transform.is_null() {
        let [xx, xy, yx, yy, ..] = unsafe { *transform };
        px *= xx.max(-xx).max(yy.max(-yy));
        upright &= xy == 0.0 && yx == 0.0;
    }
    unsafe { choose(source(this), px, upright, measure, params) }
}
pub(super) unsafe extern "system" fn recommended1(
    this: This,
    em: f32,
    dpi_x: f32,
    dpi_y: f32,
    transform: *const [f32; 6],
    sideways: i32,
    threshold: u32,
    measure: u32,
    out: *mut u32,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let dpi = [dpi_x, dpi_y];
    let none = ptr::null_mut();
    let choice = unsafe { recommend(this, em, dpi, transform, sideways, threshold, measure, none) };
    unsafe { out.write(choice.map_or(0, |[mode, _]| mode)) }
    choice.err().unwrap_or(0)
}
/// DWRITE_RENDERING_MODE1 extends DWRITE_RENDERING_MODE with the same values,
/// so the IDWriteFontFace2 and IDWriteFontFace3 methods agree.
pub(super) unsafe extern "system" fn recommended2(
    this: This,
    em: f32,
    dpi_x: f32,
    dpi_y: f32,
    transform: *const [f32; 6],
    sideways: i32,
    threshold: u32,
    measure: u32,
    params: This,
    out: *mut u32,
    grid_fit: *mut u32,
) -> i32 {
    if out.is_null() || grid_fit.is_null() {
        return INVALID;
    }
    let dpi = [dpi_x, dpi_y];
    let choice = unsafe {
        recommend(
            this, em, dpi, transform, sideways, threshold, measure, params,
        )
    };
    let [mode, fit] = choice.unwrap_or([0; 2]);
    unsafe {
        out.write(mode);
        grid_fit.write(fit)
    }
    choice.err().unwrap_or(0)
}

pub(super) unsafe extern "system" fn panose(this: This, out: *mut [u8; 10]) {
    if !out.is_null() {
        unsafe { out.write(source(this).metrics().panose) }
    }
}
pub(super) unsafe extern "system" fn weight(this: This) -> u32 {
    u32::from(unsafe { source(this) }.metrics().weight).clamp(1, 999)
}
pub(super) unsafe extern "system" fn stretch(this: This) -> u32 {
    match word(unsafe { source(this) }, b"OS/2", 6) {
        width @ 1..=9 => width.into(),
        _ => 5,
    }
}
pub(super) unsafe extern "system" fn style(this: This) -> u32 {
    slope(unsafe { source(this) })
}
/// DWRITE_FONT_STYLE from fsSelection, where oblique outranks italic.
pub(super) fn slope(face: Face<'_>) -> u32 {
    match face.metrics().selection {
        s if s & 0x200 != 0 => 1,
        s if s & 1 != 0 => 2,
        _ => 0,
    }
}
/// The typographic family or face name, which groups more than four styles,
/// or the name GDI uses.
pub(super) unsafe extern "system" fn names<const TYPOGRAPHIC: u16, const GDI: u16>(
    this: This,
    out: Out,
) -> i32 {
    let face = unsafe { source(this) };
    match face.name(TYPOGRAPHIC).or_else(|| face.name(GDI)) {
        Some(name) => unsafe { localized(out, name.units()) },
        None => FAIL,
    }
}
pub(super) unsafe extern "system" fn strings(
    this: This,
    id: u32,
    out: Out,
    exists: *mut i32,
) -> i32 {
    unsafe { informational(source(this), id, out, exists) }
}
pub(super) unsafe fn informational(face: Face<'_>, id: u32, out: Out, exists: *mut i32) -> i32 {
    // OpenType name IDs in DWRITE_INFORMATIONAL_STRING_ID order, which starts
    // at 1 with the copyright notice and ends with the WWS family name.
    const NAMES: [u16; 19] = [
        0, 5, 7, 8, 9, 12, 10, 11, 13, 14, 1, 2, 16, 17, 19, 4, 6, 20, 21,
    ];
    if out.is_null() || exists.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
        exists.write(0)
    }
    let name = (id as usize)
        .checked_sub(1)
        .and_then(|i| face.name(*NAMES.get(i)?));
    let Some(name) = name else {
        return 0;
    };
    let hr = unsafe { localized(out, name.units()) };
    if hr == 0 {
        unsafe { exists.write(1) }
    }
    hr
}

pub(super) unsafe extern "system" fn has_character(this: This, character: u32) -> i32 {
    i32::from(unsafe { source(this) }.glyph_index(character) != 0)
}
pub(super) unsafe extern "system" fn glyph_local(_: This, _: u16) -> i32 {
    1
}
pub(super) unsafe extern "system" fn characters_local(
    this: This,
    text: *const u16,
    n: u32,
    _enqueue: i32,
    out: *mut i32,
) -> i32 {
    if out.is_null() || n != 0 && text.is_null() {
        return INVALID;
    }
    let face = unsafe { source(this) };
    let units = (0..n as usize).map(|i| unsafe { text.add(i).read() });
    let local = char::decode_utf16(units).all(|c| c.is_ok_and(|c| face.glyph_index(c.into()) != 0));
    unsafe { out.write(local.into()) }
    0
}
pub(super) unsafe extern "system" fn glyphs_local(
    _: This,
    ids: *const u16,
    n: u32,
    _enqueue: i32,
    out: *mut i32,
) -> i32 {
    if out.is_null() || n != 0 && ids.is_null() {
        return INVALID;
    }
    unsafe { out.write(1) }
    0
}
