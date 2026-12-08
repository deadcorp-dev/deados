#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    Storage,
}
pub trait Pixels {
    fn dimensions(&self) -> (u32, u32);
    fn read(&self, x: u32, y: u32) -> Option<u32>;
    fn write(&mut self, x: u32, y: u32, bgrx: u32);
    /// A complete, already composited scanline span. Device implementations
    /// may compare with their last published pixels or transfer it in bulk.
    fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        for (i, &pixel) in pixels.iter().enumerate() {
            if let Some(column) = x.checked_add(i as u32) {
                self.write(column, y, pixel);
            }
        }
    }
    /// All rows of the current mode have been composed and published.
    fn finish_frame(&mut self) {}
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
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
        if self.read(x, y).is_some() {
            self.pixels.write(x, y, value);
        }
    }
}
#[derive(Debug)]
pub struct Surface<'a> {
    bytes: &'a mut [u8],
    width: u32,
    height: u32,
    pitch: usize,
}
impl<'a> Surface<'a> {
    pub fn new(bytes: &'a mut [u8], width: u32, height: u32, pitch: usize) -> Result<Self, Error> {
        if width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || pitch & 3 != 0
            || pitch < (width as usize) * 4
        {
            return Err(Error::Geometry);
        }
        let length = pitch.checked_mul(height as usize).ok_or(Error::Geometry)?;
        if bytes.len() < length {
            return Err(Error::Storage);
        }
        Ok(Self {
            bytes: &mut bytes[..length],
            width,
            height,
            pitch,
        })
    }
}
impl Pixels for Surface<'_> {
    fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn read(&self, x: u32, y: u32) -> Option<u32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = y as usize * self.pitch + x as usize * 4;
        Some(u32::from_le_bytes(self.bytes[at..at + 4].try_into().ok()?) & 0x00ff_ffff)
    }
    fn write(&mut self, x: u32, y: u32, value: u32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let at = y as usize * self.pitch + x as usize * 4;
        self.bytes[at..at + 4].copy_from_slice(&(value & 0x00ff_ffff).to_le_bytes());
    }
}
pub fn fill_rect(surface: &mut impl Pixels, rect: Rect, bgrx: u32) -> usize {
    let (width, height) = surface.dimensions();
    let left = i64::from(rect.left).max(0).min(i64::from(width)) as u32;
    let right = i64::from(rect.right).max(0).min(i64::from(width)) as u32;
    let top = i64::from(rect.top).max(0).min(i64::from(height)) as u32;
    let bottom = i64::from(rect.bottom).max(0).min(i64::from(height)) as u32;
    let mut written = 0;
    for y in top..bottom {
        for x in left..right {
            surface.write(x, y, bgrx);
            written += 1;
        }
    }
    written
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
