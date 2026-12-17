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
