//! D3D11 array views select a rectangle of (slice, mip) pairs.
//! Each span is [first, count]. Creation bounds both axes before use.
pub(super) fn slices([first, requested]: [u32; 2], total: u32) -> Option<[u32; 2]> {
    let remaining = total.checked_sub(first)?;
    let count = if requested == u32::MAX {
        remaining
    } else {
        requested
    };
    (count > 0 && count <= remaining).then_some([first, count])
}

// Logical region bounds are checked before this alignment test.
pub(super) fn block_bounds([l, t, r, b]: [u32; 4], [w, h]: [u32; 2]) -> bool {
    (l | t) & 3 == 0 && (r == w || r & 3 == 0) && (b == h || b & 3 == 0)
}

pub(super) fn overlap(
    a_mips: [u32; 2],
    a_slices: [u32; 2],
    b_mips: [u32; 2],
    b_slices: [u32; 2],
) -> bool {
    let intersects = |[a, n]: [u32; 2], [b, m]: [u32; 2]| a < b + m && b < a + n;
    intersects(a_mips, b_mips) && intersects(a_slices, b_slices)
}

// Both dimensions are powers of two, and may reach one at different levels.
pub(super) fn reduce(
    [w, h]: [usize; 2],
    src: &[u32],
    dst: &mut [u32],
    average: impl Fn(&[u32]) -> u32,
) {
    let width = (w / 2).max(1);
    let dx = usize::from(w > 1);
    let dy = if h > 1 { w } else { 0 };
    for (y, row) in dst.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let at = 2 * (y * w + x);
            *pixel = average(&[src[at], src[at + dx], src[at + dy], src[at + dy + dx]]);
        }
    }
}
