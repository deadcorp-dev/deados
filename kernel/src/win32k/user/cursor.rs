use crate::win32k::gdi::Pixels;
const WIDTH: usize = 12;
const HEIGHT: usize = 18;
const ARROW: [[u8; WIDTH]; HEIGHT] = [
    *b"X           ",
    *b"XX          ",
    *b"X.X         ",
    *b"X..X        ",
    *b"X...X       ",
    *b"X....X      ",
    *b"X.....X     ",
    *b"X......X    ",
    *b"X.......X   ",
    *b"X........X  ",
    *b"X.....XXXXXX",
    *b"X..X..X     ",
    *b"X.X X..X    ",
    *b"XX   X..X   ",
    *b"X    X..X   ",
    *b"      X..X  ",
    *b"      X..X  ",
    *b"       XX   ",
];
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Mode,
}
#[derive(Debug)]
pub struct Cursor {
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    visible: bool,
    under: [Option<u32>; WIDTH * HEIGHT],
}
impl Cursor {
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::Mode);
        }
        Ok(Self {
            width,
            height,
            x: width / 2,
            y: height / 2,
            visible: false,
            under: [None; WIDTH * HEIGHT],
        })
    }
    pub fn position(&self) -> (u32, u32) {
        (self.x, self.y)
    }
    fn mode(&self, surface: &impl Pixels) -> Result<(), Error> {
        if surface.dimensions() != (self.width, self.height) {
            return Err(Error::Mode);
        }
        Ok(())
    }
    /// Hide before changing the underlying surface, then show after drawing.
    pub fn hide(&mut self, surface: &mut impl Pixels) -> Result<(), Error> {
        self.mode(surface)?;
        if !self.visible {
            return Ok(());
        }
        for row in 0..HEIGHT {
            for column in 0..WIDTH {
                if let Some(pixel) = self.under[row * WIDTH + column] {
                    surface.write(self.x + column as u32, self.y + row as u32, pixel);
                }
            }
        }
        self.visible = false;
        Ok(())
    }
    pub fn show(&mut self, surface: &mut impl Pixels) -> Result<(), Error> {
        self.mode(surface)?;
        if self.visible {
            return Ok(());
        }
        for (row, line) in ARROW.iter().enumerate() {
            for (column, shape) in line.iter().enumerate() {
                let x = self.x + column as u32;
                let y = self.y + row as u32;
                self.under[row * WIDTH + column] = surface.read(x, y);
                match shape {
                    b'X' => surface.write(x, y, 0),
                    b'.' => surface.write(x, y, 0xffffff),
                    _ => {}
                }
            }
        }
        self.visible = true;
        Ok(())
    }
    pub fn move_relative(
        &mut self,
        surface: &mut impl Pixels,
        dx: i32,
        dy: i32,
    ) -> Result<(u32, u32), Error> {
        self.mode(surface)?;
        let was_visible = self.visible;
        self.hide(surface)?;
        self.x = (i64::from(self.x) + i64::from(dx)).clamp(0, i64::from(self.width - 1)) as u32;
        self.y = (i64::from(self.y) + i64::from(dy)).clamp(0, i64::from(self.height - 1)) as u32;
        if was_visible {
            self.show(surface)?;
        }
        Ok(self.position())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32k::gdi::{Rect, Surface, fill_rect};
    #[test]
    fn moving_and_hiding_restores_the_original_surface_even_at_edges() {
        let mut bytes = [0; 32 * 32 * 4];
        let mut surface = Surface::new(&mut bytes, 32, 32, 128).unwrap();
        fill_rect(
            &mut surface,
            Rect {
                left: 0,
                top: 0,
                right: 32,
                bottom: 32,
            },
            0x123456,
        );
        let mut cursor = Cursor::new(32, 32).unwrap();
        cursor.show(&mut surface).unwrap();
        assert_eq!(surface.read(16, 16), Some(0));
        assert_eq!(
            cursor.move_relative(&mut surface, i32::MAX, -i32::MAX),
            Ok((31, 0))
        );
        assert_eq!(surface.read(16, 16), Some(0x123456));
        cursor.hide(&mut surface).unwrap();
        for y in 0..32 {
            for x in 0..32 {
                assert_eq!(surface.read(x, y), Some(0x123456));
            }
        }
    }
}
