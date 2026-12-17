//! D3D11_TEXTURE_ADDRESS_MODE for a single axis of a Texture2D view.
//! Each tap is resolved separately. None selects the sampler's border color.
const WRAP: u32 = 1;
const MIRROR: u32 = 2;
pub(super) const CLAMP: u32 = 3;
const BORDER: u32 = 4;
const MIRROR_ONCE: u32 = 5;

pub(super) fn supported(mode: u32) -> bool {
    matches!(mode, WRAP | MIRROR | CLAMP | BORDER | MIRROR_ONCE)
}

#[inline]
pub(super) fn coordinate(
    value: f32,
    size: u32,
    mode: u32,
    linear: bool,
    offset: i8,
) -> (Option<usize>, Option<usize>, f32) {
    // View validation bounds each dimension to 1..=8192. Reduce periodic
    // coordinates before scaling, preserving odd/even tile parity. All
    // finite f32 values of magnitude >= 2^24 are even integers.
    let width = size as i32;
    let scaled = match mode {
        WRAP | MIRROR => {
            if value.abs() >= 16777216. {
                0.
            } else {
                (value - ((value as i32) & !1) as f32) * size as f32
            }
        }
        _ => {
            // Leave room on both sides for an offset of up to eight
            // texels and a bilinear neighbor before applying the mode.
            let bound = size as f32 + 9.;
            (value * size as f32).clamp(-bound, bound)
        }
    };
    let x = scaled - if linear { 0.5 } else { 0. };
    let base = x as i32 - i32::from(x < (x as i32) as f32);
    let shifted = base + i32::from(offset);
    let next = shifted + 1;
    // Match WARP's eight-bit linear weights. Keep the integer tap
    // separate so negative coordinates truncate toward the lower tap.
    let fraction = x - base as f32;
    let weight = if linear {
        (fraction * 256.) as u32 as f32 * (1.0 / 256.0)
    } else {
        fraction
    };
    let (a, b) = match mode {
        WRAP if (width & (width - 1)) == 0 => {
            let mask = width - 1;
            (
                Some((shifted & mask) as usize),
                Some((next & mask) as usize),
            )
        }
        WRAP => (
            Some(shifted.rem_euclid(width) as usize),
            Some(next.rem_euclid(width) as usize),
        ),
        MIRROR if (width & (width - 1)) == 0 => {
            let mask = (width << 1) - 1;
            let t0 = shifted & mask;
            let t1 = next & mask;
            (
                Some(t0.min(mask - t0) as usize),
                Some(t1.min(mask - t1) as usize),
            )
        }
        MIRROR => {
            let n2 = 2 * width;
            let t0 = shifted.rem_euclid(n2);
            let t1 = next.rem_euclid(n2);
            (
                Some(t0.min(n2 - 1 - t0) as usize),
                Some(t1.min(n2 - 1 - t1) as usize),
            )
        }
        CLAMP => (
            Some(shifted.clamp(0, width - 1) as usize),
            Some(next.clamp(0, width - 1) as usize),
        ),
        BORDER => (
            (0..width).contains(&shifted).then_some(shifted as usize),
            (0..width).contains(&next).then_some(next as usize),
        ),
        MIRROR_ONCE => (
            Some(shifted.max(-1 - shifted).min(width - 1) as usize),
            Some(next.max(-1 - next).min(width - 1) as usize),
        ),
        _ => (None, None),
    };
    (a, b, weight)
}
