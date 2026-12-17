//! Software desktop composition in stacking order, back to front.
#![no_std]
use deados_abi::{WINDOW_CAPACITY, compositor::*};

#[derive(PartialEq, Eq)]
struct Area {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Area {
    fn read(input: &mut &[u32]) -> Option<(Self, usize)> {
        let (&[x, y, w, h, tag], rest) = input.split_first_chunk::<BOX_WORDS>()?;
        *input = rest;
        if w == 0 || h == 0 || x.checked_add(w)? > 8192 || y.checked_add(h)? > 8192 {
            return None;
        }
        Some((
            Self {
                x: x as _,
                y: y as _,
                width: w as _,
                height: h as _,
            },
            tag as _,
        ))
    }

    fn pixels(&self) -> usize {
        self.width * self.height
    }
}

// A single fully covered tile already has a contiguous return buffer.
// Only its upper layers need copying. No input aliases the writable base.
fn opaque_base(input: &[u32]) -> Option<usize> {
    let (&[_, _, 1], mut rest) = input.split_first_chunk::<HEADER>()? else {
        return None;
    };
    let (damage, layers) = Area::read(&mut rest)?;
    let (layer, window) = Area::read(&mut rest)?;
    (layers != 0 && window != 0 && layer == damage).then_some(damage.pixels())
}

/// Additional words to commit after the snapshot. Disjoint boxes need
/// contiguous output, and a partial base must leave room for the background.
pub fn scratch_words(input: &[u32]) -> Option<usize> {
    if opaque_base(input).is_some() {
        return Some(0);
    }
    let (&[_, _, count], mut rest) = input.split_first_chunk::<HEADER>()?;
    let mut total = 0;
    for _ in 0..count {
        let (damage, layers) = Area::read(&mut rest)?;
        total += damage.pixels();
        if total > OUTPUT_WORDS {
            return None;
        }
        for _ in 0..layers {
            let (layer, _) = Area::read(&mut rest)?;
            rest = rest.get(layer.pixels()..)?;
        }
    }
    Some(total)
}

// Constant-size blocks avoid a byte-at-a-time runtime copy on long rows.
fn copy_pixels(dest: &mut [u32], source: &[u32]) {
    let (blocks, tail) = dest.as_chunks_mut::<16>();
    let (src, end) = source.as_chunks::<16>();
    for (out, pixels) in blocks.iter_mut().zip(src) {
        *out = *pixels;
    }
    tail.copy_from_slice(end);
}

fn overlay<'a>(
    mut input: &'a [u32],
    damage: &Area,
    layers: usize,
    tile: &mut [u32],
) -> Option<&'a [u32]> {
    for _ in 0..layers {
        let (layer, window) = Area::read(&mut input)?;
        let x = layer.x.checked_sub(damage.x)?;
        let y = layer.y.checked_sub(damage.y)?;
        if window == 0 || x + layer.width > damage.width || y + layer.height > damage.height {
            return None;
        }
        let (source, rest) = input.split_at_checked(layer.pixels())?;
        input = rest;
        if layer.width == damage.width {
            let start = y * damage.width;
            copy_pixels(&mut tile[start..start + source.len()], source);
        } else {
            for (i, row) in source.chunks_exact(layer.width).enumerate() {
                let start = (y + i) * damage.width + x;
                copy_pixels(&mut tile[start..start + row.len()], row);
            }
        }
    }
    Some(input)
}

/// Return the acquired fence and the completed pixels. Discard the entire
/// frame on malformed input, including a trailing fragment.
pub fn compose<'a>(input: &'a mut [u32], output: &'a mut [u32]) -> Option<(u64, &'a [u32])> {
    let (&[low, high, count], mut rest) = input.split_first_chunk::<HEADER>()?;
    let fence = (u64::from(high) << 32) | u64::from(low);
    if matches!(fence, 0 | u64::MAX) || !(1..=MAX_DAMAGE).contains(&(count as usize)) {
        return None;
    }
    if let Some(size) = opaque_base(input) {
        let (damage, layers) = Area::read(&mut rest)?;
        if size > OUTPUT_WORDS || layers > WINDOW_CAPACITY {
            return None;
        }
        let pixels = &mut input[HEADER + 2 * BOX_WORDS..];
        let (tile, upper) = pixels.split_at_mut_checked(size)?;
        let tail = overlay(upper, &damage, layers - 1, tile)?;
        return tail.is_empty().then_some((fence, tile));
    }
    let mut used = 0;
    for _ in 0..count {
        let (damage, layers) = Area::read(&mut rest)?;
        let end = used + damage.pixels();
        if layers > WINDOW_CAPACITY || end > OUTPUT_WORDS {
            return None;
        }
        let tile = output.get_mut(used..end)?;
        let covered = layers > 0
            && rest.len() >= BOX_WORDS
            && rest[0] == damage.x as u32
            && rest[1] == damage.y as u32
            && rest[2] == damage.width as u32
            && rest[3] == damage.height as u32;
        if !covered {
            tile.fill(0x003a6ea5);
        }
        rest = overlay(rest, &damage, layers, tile)?;
        used = end;
    }
    rest.is_empty().then_some((fence, &output[..used]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_1920_by_1200_fits_but_an_extra_row_exceeds_the_budget() {
        let mut frame = [1, 0, 1, 0, 0, 1920, 1200, 0];
        assert_eq!(scratch_words(&frame), Some(2_304_000));
        frame[6] += 1;
        assert_eq!(scratch_words(&frame), None);
    }

    #[test]
    fn reuses_exact_opaque_base_with_clipped_overlay() {
        let data = [
            7, 0, 1, 11, 12, 3, 2, 2, 11, 12, 3, 2, 4, 1, 2, 3, 4, 5, 6, 12, 12, 1, 2, 9, 8, 7,
        ];
        assert_eq!(scratch_words(&data), Some(0));
        let mut frame = data;
        let start = frame[13..].as_ptr();
        let (fence, pixels) = compose(&mut frame, &mut []).unwrap();
        assert_eq!(fence, 7);
        assert_eq!(pixels.as_ptr(), start);
        assert_eq!(pixels, [1, 8, 3, 4, 7, 6]);
        for n in 0..data.len() {
            assert!(compose(&mut frame[..n], &mut []).is_none());
        }
        frame[12] = 0;
        assert!(compose(&mut frame, &mut [0; 6]).is_none());
    }

    #[test]
    fn copies_blocks_and_tails_without_touching_neighbors() {
        let src: [u32; 100] = core::array::from_fn(|i| i as u32 + 1);
        for n in 0..=src.len() {
            let mut out = [0; 102];
            copy_pixels(&mut out[1..=n], &src[..n]);
            assert_eq!(out[0], 0);
            assert_eq!(out[n + 1], 0);
            assert_eq!(&out[1..=n], &src[..n]);
        }
    }

    #[test]
    fn occlusion_partial_rows_and_disjoint_damage() {
        let mut data = [
            7, 1, 2, 11, 12, 3, 2, 2, 11, 12, 3, 2, 4, 1, 2, 3, 4, 5, 6, 12, 12, 1, 2, 9, 8, 7, 0,
            0, 1, 1, 0,
        ];
        assert_eq!(scratch_words(&data), Some(7));
        let mut pixels = [0; 8];
        assert_eq!(
            compose(&mut data, &mut pixels),
            Some((0x100000007, &[1, 8, 3, 4, 7, 6, 0x3a6ea5][..]))
        );
        assert_eq!(pixels, [1, 8, 3, 4, 7, 6, 0x3a6ea5, 0]);
        for n in 0..data.len() {
            assert_eq!(compose(&mut data[..n], &mut pixels), None);
        }
        assert_eq!(compose(&mut data, &mut pixels[..6]), None);
    }

    #[test]
    fn holes_in_an_opaque_base_never_reuse_previous_output() {
        let mut data = [1, 0, 1, 2, 2, 2, 1, 1, 3, 2, 1, 1, 1, 42];
        let mut pixels = [0xabcdef; 2];
        assert_eq!(
            compose(&mut data, &mut pixels),
            Some((1, &[0x3a6ea5, 42][..]))
        );
        assert_eq!(pixels, [0x3a6ea5, 42]);
    }

    #[test]
    fn refuses_out_of_tile_layers_and_unframed_data() {
        let data = [1, 0, 1, 2, 2, 1, 1, 1, 2, 2, 1, 1, 1, 42];
        for (i, value) in [
            (0, 0),
            (2, 17),
            (7, 0),
            (7, WINDOW_CAPACITY as u32 + 1),
            (8, 1),
            (9, 3),
            (10, u32::MAX),
            (12, 0),
        ] {
            let mut bad = data;
            bad[i] = value;
            assert_eq!(compose(&mut bad, &mut [0; 1]), None);
        }
    }
}
