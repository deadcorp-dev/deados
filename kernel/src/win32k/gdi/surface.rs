pub use crate::graphics::surface::{Error, Rect, Surface, blend_rgb_pixel};
pub trait Pixels {
    fn begin_frame(&mut self) {}
    /// Opt in only when the previous frame persists between calls and the
    /// target is invalidated on a mode change or loss of its contents.
    fn retains_frame(&self) -> bool {
        false
    }
    fn dimensions(&self) -> (u32, u32);
    fn read(&self, x: u32, y: u32) -> Option<u32>;
    fn write(&mut self, x: u32, y: u32, bgrx: u32);
    fn blend(&mut self, x: u32, y: u32, color: u32, coverage: u8) {
        if coverage == 255 {
            let (w, h) = self.dimensions();
            if x < w && y < h {
                self.write(x, y, color & 0x00ff_ffff);
            }
            return;
        }
        if let Some(background) = self.read(x, y) {
            self.write(x, y, blend_rgb_pixel(color, background, coverage));
        }
    }
    fn solid(&mut self, rect: Rect, color: u32) -> usize {
        let Some(r) = rect.clipped(self.dimensions()) else {
            return 0;
        };
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                self.write(x as u32, y as u32, color);
            }
        }
        r.area()
    }
    /// A complete, already composited scanline span. Device implementations
    /// may compare with their last published pixels or transfer it in bulk.
    fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        for (i, &pixel) in pixels.iter().enumerate() {
            if let Some(column) = x.checked_add(i as u32) {
                self.write(column, y, pixel);
            }
        }
    }
    /// Publish immediate writes made outside a frame, e.g. a cursor overlay.
    fn flush_writes(&mut self) {}
    /// All damaged spans of the current frame have been published.
    fn finish_frame(&mut self) {}
}
/// A drawing clip in the underlying surface's coordinate system.
pub struct Clipped<'a, P> {
    pub pixels: &'a mut P,
    pub rect: Rect,
}
impl<P: Pixels> Pixels for Clipped<'_, P> {
    fn dimensions(&self) -> (u32, u32) {
        self.pixels.dimensions()
    }
    fn read(&self, x: u32, y: u32) -> Option<u32> {
        (i64::from(x) >= i64::from(self.rect.left)
            && i64::from(x) < i64::from(self.rect.right)
            && i64::from(y) >= i64::from(self.rect.top)
            && i64::from(y) < i64::from(self.rect.bottom))
        .then(|| self.pixels.read(x, y))
        .flatten()
    }
    fn write(&mut self, x: u32, y: u32, value: u32) {
        let (w, h) = self.pixels.dimensions();
        if x < w
            && y < h
            && i64::from(x) >= i64::from(self.rect.left)
            && i64::from(x) < i64::from(self.rect.right)
            && i64::from(y) >= i64::from(self.rect.top)
            && i64::from(y) < i64::from(self.rect.bottom)
        {
            self.pixels.write(x, y, value);
        }
    }
    fn blend(&mut self, x: u32, y: u32, color: u32, coverage: u8) {
        if i64::from(x) >= i64::from(self.rect.left)
            && i64::from(x) < i64::from(self.rect.right)
            && i64::from(y) >= i64::from(self.rect.top)
            && i64::from(y) < i64::from(self.rect.bottom)
        {
            self.pixels.blend(x, y, color, coverage);
        }
    }
    fn solid(&mut self, rect: Rect, color: u32) -> usize {
        let clipped = Rect {
            left: rect.left.max(self.rect.left),
            top: rect.top.max(self.rect.top),
            right: rect.right.min(self.rect.right),
            bottom: rect.bottom.min(self.rect.bottom),
        };
        if clipped.left >= clipped.right || clipped.top >= clipped.bottom {
            return 0;
        }
        self.pixels.solid(clipped, color)
    }
    fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        let yi = i64::from(y);
        if yi < i64::from(self.rect.top) || yi >= i64::from(self.rect.bottom) {
            return;
        }
        let start = i64::from(x).max(i64::from(self.rect.left));
        let end = (i64::from(x) + pixels.len() as i64).min(i64::from(self.rect.right));
        if start >= end {
            return;
        }
        let skip = (start - i64::from(x)) as usize;
        let len = (end - start) as usize;
        self.pixels
            .write_row(start as u32, y, &pixels[skip..skip + len]);
    }
}
impl Pixels for Surface<'_> {
    fn dimensions(&self) -> (u32, u32) {
        self.layout().dimensions()
    }
    fn read(&self, x: u32, y: u32) -> Option<u32> {
        self.pixel(x, y)
    }
    fn write(&mut self, x: u32, y: u32, value: u32) {
        self.put(x, y, value);
    }
    fn blend(&mut self, x: u32, y: u32, color: u32, coverage: u8) {
        self.blend_rgb(x, y, color, coverage);
    }
    fn solid(&mut self, rect: Rect, color: u32) -> usize {
        self.fill(rect, color)
    }
    fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        Surface::write_row(self, x, y, pixels);
    }
}
pub fn fill_rect(surface: &mut impl Pixels, rect: Rect, bgrx: u32) -> usize {
    surface.solid(rect, bgrx)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rectangle_clip_preserves_coordinates_and_every_outside_pixel() {
        let mut bytes = [0x55; 6 * 5 * 4];
        let mut surface = Surface::new(&mut bytes, 6, 5, 24).unwrap();
        {
            let mut clip = Clipped {
                pixels: &mut surface,
                rect: Rect {
                    left: 2,
                    top: 1,
                    right: 4,
                    bottom: 3,
                },
            };
            assert_eq!(clip.dimensions(), (6, 5));
            fill_rect(
                &mut clip,
                Rect {
                    left: -2,
                    top: -2,
                    right: 20,
                    bottom: 20,
                },
                0x123456,
            );
            assert_eq!(clip.read(1, 1), None);
            assert_eq!(clip.read(u32::MAX, 1), None);
        }
        for y in 0..5 {
            for x in 0..6 {
                assert_eq!(
                    surface.read(x, y),
                    Some(if (2..4).contains(&x) && (1..3).contains(&y) {
                        0x123456
                    } else {
                        0x555555
                    })
                );
            }
        }
    }
    #[test]
    fn clipping_preserves_row_padding_and_unrelated_pixels() {
        let mut bytes = [0xa5; 64];
        let mut surface = Surface::new(&mut bytes, 3, 4, 16).unwrap();
        assert_eq!(
            fill_rect(
                &mut surface,
                Rect {
                    left: -4,
                    top: 2,
                    right: 2,
                    bottom: 9
                },
                0x123456
            ),
            4
        );
        assert_eq!(surface.read(1, 3), Some(0x123456));
        assert_eq!(surface.read(2, 3), Some(0xa5a5a5));
        for row in bytes.chunks_exact(16) {
            assert_eq!(&row[12..], &[0xa5; 4]);
        }
    }
}
