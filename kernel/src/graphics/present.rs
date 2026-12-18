//! Bounded damage in destination coordinates. Disjoint rectangles can be
//! composed independently, including when a window moves off the screen.
use deados_abi::Rect;

/// Opaque pixels of the currently displayed software cursor, clipped
/// to the client. Bit zero of each row is at client-relative x.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct CursorMask {
    pub x: u32,
    pub y: u32,
    pub rows: [u32; Self::SIDE],
    pub white: [u32; Self::SIDE],
}

impl CursorMask {
    pub const SIDE: usize = 21;
}

const LIMIT: usize = deados_abi::compositor::MAX_DAMAGE;

#[derive(Default)]
pub struct Damage {
    rects: [Rect; LIMIT],
    len: usize,
}

impl Damage {
    pub fn rectangles(&self) -> &[Rect] {
        &self.rects[..self.len]
    }

    pub fn add(&mut self, mut r: Rect) {
        if r.left >= r.right || r.top >= r.bottom {
            return;
        }
        let mut i = 0;
        while i < self.len {
            let b = self.rects[i];
            if self.len < LIMIT
                && (r.right < b.left || r.left > b.right || r.bottom < b.top || r.top > b.bottom)
            {
                i += 1;
                continue;
            }
            // Merge touching bands. On capacity pressure also merge one
            // disjoint pair, trading some overdraw for bounded storage.
            r = Rect {
                left: r.left.min(b.left),
                top: r.top.min(b.top),
                right: r.right.max(b.right),
                bottom: r.bottom.max(b.bottom),
            };
            self.len -= 1;
            self.rects[i] = self.rects[self.len];
            // The enlarged rectangle may now intersect an earlier one.
            i = 0;
        }
        self.rects[self.len] = r;
        self.len += 1;
    }
}

/// Return the changed half-open span of a buffered row. The BGRX high
/// byte never reaches scanout. Invalidated display memory needs every pixel,
/// even where old and new RAM values agree.
pub fn update_row(
    back: &mut [u32],
    pixels: &[u32],
    valid: bool,
) -> Option<core::ops::Range<usize>> {
    assert_eq!(back.len(), pixels.len());
    const RGB: u32 = 0x00ff_ffff;
    let len = pixels.len();
    let range = if valid {
        // Scan 4 pixels per branch to skip unchanged prefixes/suffixes quickly.
        let chunks = len / 4;
        let mut c = 0;
        while c < chunks {
            let i = c * 4;
            let diff = (back[i] ^ (pixels[i] & RGB))
                | (back[i + 1] ^ (pixels[i + 1] & RGB))
                | (back[i + 2] ^ (pixels[i + 2] & RGB))
                | (back[i + 3] ^ (pixels[i + 3] & RGB));
            if diff != 0 {
                break;
            }
            c += 1;
        }
        let mut start = c * 4;
        while start < len && back[start] == (pixels[start] & RGB) {
            start += 1;
        }
        if start == len {
            return None;
        }
        let mut end = len;
        while end - start >= 4 {
            let i = end - 4;
            let diff = (back[i] ^ (pixels[i] & RGB))
                | (back[i + 1] ^ (pixels[i + 1] & RGB))
                | (back[i + 2] ^ (pixels[i + 2] & RGB))
                | (back[i + 3] ^ (pixels[i + 3] & RGB));
            if diff != 0 {
                break;
            }
            end = i;
        }
        while end > start && back[end - 1] == (pixels[end - 1] & RGB) {
            end -= 1;
        }
        start..end
    } else {
        0..len
    };
    let dst = &mut back[range.clone()];
    let src = &pixels[range.clone()];
    let mut dst_chunks = dst.chunks_exact_mut(4);
    let mut src_chunks = src.chunks_exact(4);
    for (d, s) in (&mut dst_chunks).zip(&mut src_chunks) {
        d[0] = s[0] & RGB;
        d[1] = s[1] & RGB;
        d[2] = s[2] & RGB;
        d[3] = s[3] & RGB;
    }
    for (d, &s) in dst_chunks
        .into_remainder()
        .iter_mut()
        .zip(src_chunks.remainder())
    {
        *d = s & RGB;
    }
    Some(range)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buffered_rows_mask_padding_and_preserve_span_boundaries() {
        let mut back = [1, 2, 3, 4, 5];
        let row = [0xff000001, 0xa0000008, 3, 6, 5];
        assert_eq!(update_row(&mut back, &row, true), Some(1..4));
        assert_eq!(back, [1, 8, 3, 6, 5]);
        assert_eq!(update_row(&mut back, &row, true), None);
        assert_eq!(update_row(&mut back, &row, false), Some(0..5));
        assert_eq!(update_row(&mut back[4..], &[0], true), Some(0..1));
        assert_eq!(back, [1, 8, 3, 6, 0]);
    }

    #[test]
    fn bounded_damage_covers_every_input_without_double_publishing() {
        let mut d = Damage::default();
        for x in (0..256).step_by(3) {
            d.add(Rect {
                left: x,
                top: 2,
                right: x + 1,
                bottom: 3,
            });
        }
        d.add(Rect {
            left: 75,
            top: 0,
            right: 240,
            bottom: 9,
        });
        d.add(Rect::default());
        assert!(d.rectangles().len() <= LIMIT);
        for x in 0..256 {
            let count = d
                .rectangles()
                .iter()
                .filter(|r| r.left <= x && r.right > x && r.top <= 2 && r.bottom > 2)
                .count();
            assert!(count <= 1);
            if x % 3 == 0 || (75..240).contains(&x) {
                assert_eq!(count, 1);
            }
        }
    }
}
