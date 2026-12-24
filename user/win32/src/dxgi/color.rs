// Normalized target conversion rounds halfway cases to the even integer.
pub(crate) fn unorm(value: f32, max: u32) -> u32 {
    let scaled = value.clamp(0., 1.) * max as f32;
    let low = scaled as u32;
    let fraction = scaled - low as f32;
    low + u32::from(fraction > 0.5 || fraction == 0.5 && low & 1 != 0)
}
