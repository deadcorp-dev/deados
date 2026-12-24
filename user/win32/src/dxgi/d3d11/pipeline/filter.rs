//! D3D11_FILTER selection for point and linear texture samples.
pub(super) const MIN_LINEAR: u32 = 0x10;
pub(super) const MAG_LINEAR: u32 = 0x04;
pub(super) const MIP_LINEAR: u32 = 0x01;
pub(super) const DEFAULT: u32 = MIN_LINEAR | MAG_LINEAR | MIP_LINEAR;
pub(super) const COMPARISON: u32 = 0x80;

pub(super) fn supported(bits: u32) -> bool {
    bits & !(DEFAULT | COMPARISON) == 0
}

// Both callers clamp to nonnegative values with an integer part
// representable exactly in f32.
fn nearest_even(coordinate: f32) -> usize {
    let base = coordinate as usize;
    let fraction = coordinate - base as f32;
    base + usize::from(fraction > 0.5 || fraction == 0.5 && base & 1 != 0)
}

pub(super) fn array_slice(coordinate: f32, slices: u32) -> usize {
    nearest_even(coordinate.max(0.).min((slices - 1) as f32))
}

pub(super) fn needs_lod(bits: u32, levels: u32) -> bool {
    levels > 1 || (bits & MIN_LINEAR != 0) != (bits & MAG_LINEAR != 0)
}

pub(super) struct Selection {
    pub linear: bool,
    pub base: u32,
    pub fraction: f32,
}

pub(super) fn select(bits: u32, lod: f32, levels: u32) -> Selection {
    // Use the biased, sampler-clamped LOD for both footprints. Restricting
    // it to the view first would force magnification on one-level views.
    let spatial = if lod > 0. { MIN_LINEAR } else { MAG_LINEAR };
    let lod = lod.clamp(0., (levels - 1) as f32);
    // D3D11.3 functional spec 7.18.10. Convert to 8.8 before either
    // rounding to a single mip or extracting the inter-level weight.
    let fixed = nearest_even(lod * 256.) as u32;
    let (base, fraction) = if bits & MIP_LINEAR == 0 {
        ((fixed + 128) >> 8, 0.)
    } else {
        (fixed >> 8, (fixed & 255) as f32 / 256.)
    };
    Selection {
        linear: bits & spatial != 0,
        base,
        fraction,
    }
}
