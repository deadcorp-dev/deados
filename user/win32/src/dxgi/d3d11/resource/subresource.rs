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

// First2DArrayFace is in faces and need not be a multiple of six.
// NumCubes counts whole groups, including when -1 requests the remainder.
pub(super) fn cube_faces([first, requested]: [u32; 2], total: u32) -> Option<[u32; 2]> {
    let available = total.checked_sub(first)? / 6;
    let [_, cubes] = slices([0, requested], available)?;
    Some([first, cubes * 6])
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

// Both dimensions are powers of two and may reach one at different
// levels. Use logical pixel indices so the same taps work for packed rows.
pub(super) fn mip_taps([w, h]: [usize; 2], mut emit: impl FnMut(usize, [usize; 4])) {
    let width = (w / 2).max(1);
    let dx = usize::from(w > 1);
    let dy = if h > 1 { w } else { 0 };
    for y in 0..(h / 2).max(1) {
        for x in 0..width {
            let at = 2 * (y * w + x);
            emit(y * width + x, [at, at + dx, at + dy, at + dy + dx]);
        }
    }
}

// T is one complete sample, including both words of an RGBA16 color.
pub(super) fn resolve<T>(src: &[T], dst: &mut [T], samples: usize, average: impl Fn(&[T]) -> T) {
    for (out, pixel) in dst.iter_mut().zip(src.chunks_exact(samples)) {
        *out = average(pixel);
    }
}

pub(super) fn reduce<T: Copy>(
    size: [usize; 2],
    src: &[T],
    dst: &mut [T],
    average: impl Fn(&[T]) -> T,
) {
    mip_taps(size, |i, taps| dst[i] = average(&taps.map(|at| src[at])));
}
