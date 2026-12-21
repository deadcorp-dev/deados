//! D3D11_FILTER selection for point and linear texture samples.
const MIN_LINEAR: u32 = 0x10;
const MAG_LINEAR: u32 = 0x04;
const MIP_LINEAR: u32 = 0x01;
pub(super) const DEFAULT: u32 = MIN_LINEAR | MAG_LINEAR | MIP_LINEAR;
pub(super) const COMPARISON: u32 = 0x80;

pub(super) fn supported(bits: u32) -> bool {
    bits & !(DEFAULT | COMPARISON) == 0
}

// Only the array coordinate uses nearest-even rounding. After clamping
// to the validated slice range, the integer part fits exactly in f32.
pub(super) fn array_slice(coordinate: f32, slices: u32) -> usize {
    let coordinate = coordinate.max(0.).min((slices - 1) as f32);
    let base = coordinate as usize;
    let fraction = coordinate - base as f32;
    base + usize::from(fraction > 0.5 || fraction == 0.5 && base & 1 != 0)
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
    let (base, fraction) = if bits & MIP_LINEAR == 0 {
        ((lod + 0.5) as u32, 0.)
    } else {
        let base = lod as u32;
        (base, lod - base as f32)
    };
    Selection {
        linear: bits & spatial != 0,
        base,
        fraction,
    }
}
