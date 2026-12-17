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
    let tap = |i: i32| {
        let index = match mode {
            WRAP => i.rem_euclid(width),
            MIRROR => {
                let t = i.rem_euclid(2 * width);
                t.min(2 * width - 1 - t)
            }
            CLAMP => i.clamp(0, width - 1),
            BORDER if (0..width).contains(&i) => i,
            MIRROR_ONCE => i.max(-1 - i).min(width - 1),
            _ => return None,
        };
        Some(index as usize)
    };
    // Match WARP's eight-bit linear weights. Keep the integer tap
    // separate so negative coordinates truncate toward the lower tap.
    let fraction = x - base as f32;
    let weight = if linear {
        (fraction * 256.) as u32 as f32 / 256.
    } else {
        fraction
    };
    (tap(shifted), tap(shifted + 1), weight)
}
