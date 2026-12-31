//! Horizontal DirectWrite runs over the same checked TrueType outlines as GDI.
//! Analysis owns the rendered coverage, independent of caller buffers and face.
use super::*;
use deados_truetype::{Glyph, Placement};

const UNSUPPORTED_OPERATION: i32 = 0x88985009u32 as i32;
const ANALYSIS: Guid = guid(0x7d97dbf7_e085_42d4_81e3_6a883bded118);

#[repr(C)]
pub(super) struct Run {
    face: This,
    em: f32,
    count: u32,
    ids: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    sideways: i32,
    bidi: u32,
}
const _: () = {
    assert!(size_of::<Run>() == 4 * size_of::<This>() + 16);
    assert!(core::mem::offset_of!(Run, ids) == size_of::<This>() + 8);
    assert!(core::mem::offset_of!(Run, sideways) == 4 * size_of::<This>() + 8);
};

type BoxPx = [i32; 4];
/// What a texture byte holds. Bi-level and grayscale coverage use the
/// one-byte ALIASED_1x1 texture, subpixel coverage the CLEARTYPE_3x1 texture.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Coverage {
    Bilevel,
    Gray,
    Subpixel,
}
impl Coverage {
    fn kind(self) -> u32 {
        u32::from(self == Self::Subpixel)
    }
}
struct Analysis {
    kind: u32,
    bounds: BoxPx,
    mask: Vec<u8>,
}
struct Sample<'f, 'a> {
    glyph: Glyph<'f, 'a>,
    placement: Placement,
    x: i32,
    y: i32,
    channel: usize,
}

fn extent([l, t, r, b]: BoxPx, channels: usize) -> Result<(usize, usize), i32> {
    if r < l || b < t {
        return Err(INVALID);
    }
    let stride = (r.abs_diff(l) as usize)
        .checked_mul(channels)
        .ok_or(INVALID)?;
    let len = stride.checked_mul(b.abs_diff(t) as usize).ok_or(INVALID)?;
    if len > isize::MAX as usize {
        return Err(INVALID);
    }
    Ok((stride, len))
}

unsafe fn rasterize(
    run: &Run,
    dpi: f32,
    matrix: [f32; 6],
    coverage: Coverage,
    origin: [f32; 2],
) -> Result<Analysis, i32> {
    let [xx, xy, yx, yy, dx, dy] = matrix;
    if !matrix.into_iter().chain(origin).all(f32::is_finite)
        || !(dpi > 0.0 && run.em > 0.0 && dpi.is_finite() && run.em.is_finite())
    {
        return Err(INVALID);
    }
    if run.sideways != 0 || xy != 0.0 || xx != yy || xx <= 0.0 || yx.abs() > xx {
        return Err(UNSUPPORTED);
    }
    // DWrite y grows downward, while TrueType y grows upward. The
    // transform acts on the baseline position and the outline around it.
    let shear = fonts::nearest(-yx / xx * 16384.0) as i16;
    let scale = dpi * xx;
    let size = run.em * scale;
    if !(0.5..=1024.0).contains(&size) || run.count > 65536 {
        return Err(UNSUPPORTED);
    }
    let ppem = (size + 0.5) as u32;
    let face = unsafe { fonts::installed(run.face) }?;
    let kind = coverage.kind();
    let channels = if kind == 0 { 1 } else { 3 };
    let mut samples = Vec::new();
    samples
        .try_reserve_exact(run.count as usize * channels)
        .map_err(|_| MEMORY)?;
    let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    let mut pen = origin[0];
    let rtl = run.bidi & 1 != 0;
    for i in 0..run.count as usize {
        let id = unsafe { run.ids.add(i).read() };
        let advance = if run.advances.is_null() {
            f32::from(face.advance(id)) * run.em / f32::from(face.metrics().units_per_em)
        } else {
            unsafe { run.advances.add(i).read() }
        };
        let [along, up] = if run.offsets.is_null() {
            [0.0; 2]
        } else {
            unsafe { run.offsets.add(i).read() }
        };
        if !advance.is_finite() {
            return Err(INVALID);
        }
        let logical = if rtl {
            pen - advance - along
        } else {
            pen + along
        };
        pen += if rtl { -advance } else { advance };
        let x = logical * scale + (dx + (origin[1] - up) * yx) * dpi;
        let y = (origin[1] - up) * scale + dy * dpi;
        if !(x.abs() < 4_000_000.0 && y.abs() < 4_000_000.0) {
            return Err(INVALID);
        }
        let y = fonts::nearest(y);
        // Sample at the pixel center or RGB subpixel centers, with an integer
        // origin for bi-level text.
        let fixed = if coverage == Coverage::Bilevel {
            fonts::nearest(x) * 256
        } else {
            fonts::nearest(x * 256.0)
        };
        for channel in 0..channels {
            let phase = if kind == 0 { 0 } else { [85, 0, -85][channel] };
            let x = (fixed + phase).div_euclid(256);
            let glyph = Glyph::new(&face, id, ppem, (fixed + phase).rem_euclid(256))
                .map_err(|_| INVALID)?
                .with_horizontal_shear(shear);
            let Some(placement) = glyph.placement().map_err(|_| FAIL)? else {
                continue;
            };
            let l = placement.left + x;
            let t = placement.top + y;
            bounds[0] = bounds[0].min(l);
            bounds[1] = bounds[1].min(t);
            bounds[2] = bounds[2].max(l + placement.width as i32);
            bounds[3] = bounds[3].max(t + placement.height as i32);
            samples.push(Sample {
                glyph,
                placement,
                x,
                y,
                channel,
            });
        }
    }
    if samples.is_empty() {
        bounds = [0; 4]
    }
    let (stride, len) = extent(bounds, channels)?;
    if len > 16 * 1024 * 1024 {
        return Err(MEMORY);
    }
    let mut mask = Vec::new();
    mask.try_reserve_exact(len).map_err(|_| MEMORY)?;
    mask.resize(len, 0u8);
    let mut scratch = [0i32; 2048];
    for s in samples {
        s.glyph
            .render(&s.placement, &mut scratch, |gx, gy, level| {
                let x = (s.x + gx - bounds[0]) as usize;
                let y = (s.y + gy - bounds[1]) as usize;
                let at = y * stride + x * channels + s.channel;
                let alpha = if coverage == Coverage::Bilevel {
                    if level >= 128 { 255 } else { 0 }
                } else {
                    level
                };
                let old = u16::from(mask[at]);
                mask[at] = (old + ((255 - old) * u16::from(alpha) + 127) / 255) as u8;
            })
            .map_err(|_| FAIL)?;
    }
    Ok(Analysis { kind, bounds, mask })
}

pub(super) unsafe extern "system" fn analysis(
    _: This,
    run: *const Run,
    dpi: f32,
    transform: *const [f32; 6],
    mode: u32,
    measure: u32,
    x: f32,
    y: f32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if run.is_null() || !(1..=5).contains(&mode) || measure > 2 {
        return INVALID;
    }
    let run = unsafe { &*run };
    if run.ids.is_null() || run.count == 0 {
        return INVALID;
    }
    let coverage = if mode == 1 {
        Coverage::Bilevel
    } else {
        Coverage::Subpixel
    };
    match unsafe { rasterize(run, dpi, matrix(transform), coverage, [x, y]) } {
        Ok(data) => unsafe { create(out, &TABLE, ANALYSIS, data) },
        Err(hr) => hr,
    }
}

unsafe fn matrix(transform: *const [f32; 6]) -> [f32; 6] {
    if transform.is_null() {
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
    } else {
        unsafe { *transform }
    }
}

/// CreateGlyphRunAnalysis of IDWriteFactory2 and, with the additional
/// downsampled mode, IDWriteFactory3. The transform carries the DPI scale.
/// Outlines are never hinted, so every grid fit mode renders the same way.
pub(super) unsafe extern "system" fn analysis_as<const FACTORY3: bool>(
    _: This,
    run: *const Run,
    transform: *const [f32; 6],
    mode: u32,
    measure: u32,
    grid_fit: u32,
    antialias: u32,
    x: f32,
    y: f32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if run.is_null()
        || !(matches!(mode, 1..=5) || FACTORY3 && mode == 7)
        || measure > 2
        || grid_fit > 2
        || antialias > 1
    {
        return INVALID;
    }
    let coverage = match (mode, antialias) {
        (1, _) => Coverage::Bilevel,
        (_, 1) => Coverage::Gray,
        _ => Coverage::Subpixel,
    };
    let run = unsafe { &*run };
    let result = if run.count == 0 || run.em == 0.0 {
        // Nothing to draw is a successful, empty analysis.
        unsafe { fonts::installed(run.face) }.map(|_| Analysis {
            kind: coverage.kind(),
            bounds: [0; 4],
            mask: Vec::new(),
        })
    } else if run.ids.is_null() {
        Err(INVALID)
    } else {
        unsafe { rasterize(run, 1.0, matrix(transform), coverage, [x, y]) }
    };
    match result {
        Ok(data) => unsafe { create(out, &TABLE, ANALYSIS, data) },
        Err(hr) => hr,
    }
}

unsafe extern "system" fn bounds(this: This, kind: u32, out: *mut BoxPx) -> i32 {
    if kind > 1 || out.is_null() {
        return INVALID;
    }
    let a = unsafe { value::<Analysis>(this) };
    unsafe { out.write(if kind == a.kind { a.bounds } else { [0; 4] }) }
    0
}

unsafe extern "system" fn texture(
    this: This,
    kind: u32,
    rect: *const BoxPx,
    out: *mut u8,
    len: u32,
) -> i32 {
    if kind > 1 || rect.is_null() || out.is_null() {
        return INVALID;
    }
    let a = unsafe { value::<Analysis>(this) };
    let channels = if kind == 0 { 1 } else { 3 };
    let area = unsafe { *rect };
    let Ok((dst, bytes)) = extent(area, channels) else {
        return INVALID;
    };
    if bytes == 0 {
        return INVALID;
    }
    if bytes > len as usize {
        return SHORT;
    }
    if kind > a.kind {
        return UNSUPPORTED_OPERATION;
    }
    unsafe { ptr::write_bytes(out, 0, bytes) }
    // A subpixel analysis has no bi-level coverage.
    if kind < a.kind {
        return 0;
    }
    let [l, t, r, b] = area;
    let [x, y, right, bottom] = a.bounds;
    let left = x.max(l);
    let end = right.min(r);
    if end <= left {
        return 0;
    }
    let src = (right - x) as usize * channels;
    for row in t.max(y)..b.min(bottom) {
        let first = (row - y) as usize * src + (left - x) as usize * channels;
        let pos = row.abs_diff(t) as usize * dst + left.abs_diff(l) as usize * channels;
        let n = (end - left) as usize * channels;
        unsafe { ptr::copy_nonoverlapping(a.mask[first..first + n].as_ptr(), out.add(pos), n) }
    }
    0
}

unsafe extern "system" fn blend(
    _: This,
    params: This,
    gamma: *mut f32,
    contrast: *mut f32,
    level: *mut f32,
) -> i32 {
    if params.is_null() || gamma.is_null() || contrast.is_null() || level.is_null() {
        return INVALID;
    }
    let table = unsafe { params.cast::<*const Method>().read() };
    for (index, out) in [gamma, contrast, level].into_iter().enumerate() {
        let get: unsafe extern "system" fn(This) -> f32 =
            unsafe { core::mem::transmute((*table.add(3 + index)).0) };
        unsafe { out.write(get(params)) }
    }
    0
}

table!(TABLE, 6, bounds, texture, blend);
