use crate::{graphics::present::CursorMask, win32k::gdi::Pixels};
mod direct;

const WIDTH: usize = 12;
const HEIGHT: usize = 18;
const MAX_PIXELS: usize = Cursor::MAX_SIDE * Cursor::MAX_SIDE;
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
// Cropped 1-bpp sizing cursors from the pinned ReactOS resource files.
// Their original hot spots are retained relative to the trimmed ink.
// See licenses/reactos/NOTICE.md.
const SIZE_WE: [&[u8]; 11] = [
    b"     .         .     ",
    b"    ..         ..    ",
    b"   .X.         .X.   ",
    b"  .XX.         .XX.  ",
    b" .XXX...........XXX. ",
    b".XXXXXXXXXXXXXXXXXXX.",
    b" .XXX...........XXX. ",
    b"  .XX.         .XX.  ",
    b"   .X.         .X.   ",
    b"    ..         ..    ",
    b"     .         .     ",
];
const SIZE_NS: [&[u8]; 21] = [
    b"     .     ",
    b"    .X.    ",
    b"   .XXX.   ",
    b"  .XXXXX.  ",
    b" .XXXXXXX. ",
    b".....X.....",
    b"    .X.    ",
    b"    .X.    ",
    b"    .X.    ",
    b"    .X.    ",
    b"    .X.    ",
    b"    .X.    ",
    b"    .X.    ",
    b"    .X.    ",
    b"    .X.    ",
    b".....X.....",
    b" .XXXXXXX. ",
    b"  .XXXXX.  ",
    b"   .XXX.   ",
    b"    .X.    ",
    b"     .     ",
];
const SIZE_NWSE: [&[u8]; 15] = [
    b"........       ",
    b".XXXXX.        ",
    b".XXXX.         ",
    b".XXX..         ",
    b".XX.X..        ",
    b".X...X..       ",
    b"..  ..X..      ",
    b".    ..X..    .",
    b"      ..X..  ..",
    b"       ..X...X.",
    b"        ..X.XX.",
    b"         ..XXX.",
    b"         .XXXX.",
    b"        .XXXXX.",
    b"       ........",
];
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Shape {
    Hidden,
    Cross,
    IBeam,
    Custom(deados_abi::CursorGlyph),
    Arrow,
    SizeWe,
    SizeNs,
    SizeNwse,
    SizeNesw,
}
impl Shape {
    pub fn from_hit(hit: u32) -> Self {
        match hit {
            10 | 11 => Self::SizeWe,
            12 | 15 => Self::SizeNs,
            13 | 17 => Self::SizeNwse,
            14 | 16 => Self::SizeNesw,
            _ => Self::Arrow,
        }
    }
    fn geometry(self) -> (usize, usize, i32, i32) {
        match self {
            Self::Hidden => (0, 0, 0, 0),
            Self::Cross | Self::IBeam => (17, 17, 8, 8),
            Self::Custom(g) => (16, 16, i32::from(g.hot_x), i32::from(g.hot_y)),
            Self::Arrow => (WIDTH, HEIGHT, 0, 0),
            Self::SizeWe => (21, 11, 10, 5),
            Self::SizeNs => (11, 21, 5, 10),
            Self::SizeNwse | Self::SizeNesw => (15, 15, 7, 7),
        }
    }
    fn ink(self, x: usize, y: usize) -> u8 {
        match self {
            Self::Hidden => b' ',
            Self::Cross => match x.abs_diff(8).min(y.abs_diff(8)) {
                0 => b'X',
                1 => b'.',
                _ => b' ',
            },
            Self::IBeam => match (x.abs_diff(8), y.abs_diff(8)) {
                (0, 0..=7) | (1..=4, 7) => b'X',
                (1, _) | (0..=5, 6..=8) => b'.',
                _ => b' ',
            },
            Self::Custom(g) => {
                let bit = 1 << x;
                if g.opaque[y] & bit == 0 { b' ' }
                else if g.white[y] & bit == 0 { b'X' }
                else { b'.' }
            }
            Self::Arrow => ARROW[y][x],
            Self::SizeWe => SIZE_WE[y][x],
            Self::SizeNs => SIZE_NS[y][x],
            Self::SizeNwse => SIZE_NWSE[y][x],
            Self::SizeNesw => SIZE_NWSE[14 - y][x],
        }
    }
}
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
    shape: Shape,
    under: [Option<u32>; MAX_PIXELS],
}
impl Cursor {
    /// Bounds both the saved underlay and the direct presentation guard.
    pub(crate) const MAX_SIDE: usize = CursorMask::SIDE;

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
            shape: Shape::Arrow,
            under: [None; MAX_PIXELS],
        })
    }
    pub fn position(&self) -> (u32, u32) {
        (self.x, self.y)
    }
    /// Change the coordinate bounds with the old cursor already hidden.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        if self.visible || width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::Mode);
        }
        self.width = width;
        self.height = height;
        self.x = self.x.min(width - 1);
        self.y = self.y.min(height - 1);
        self.under.fill(None);
        Ok(())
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
        let (width, height, hx, hy) = self.shape.geometry();
        for row in 0..height {
            for column in 0..width {
                if let Some(pixel) = self.under[row * width + column] {
                    let x = self.x as i32 + column as i32 - hx;
                    let y = self.y as i32 + row as i32 - hy;
                    surface.write(x as u32, y as u32, pixel);
                }
            }
        }
        surface.flush_writes();
        self.visible = false;
        Ok(())
    }
    pub fn show(&mut self, surface: &mut impl Pixels) -> Result<(), Error> {
        self.mode(surface)?;
        if self.visible {
            return Ok(());
        }
        let (width, height, hx, hy) = self.shape.geometry();
        self.under.fill(None);
        for row in 0..height {
            for column in 0..width {
                let ink = self.shape.ink(column, row);
                let x = self.x as i32 + column as i32 - hx;
                let y = self.y as i32 + row as i32 - hy;
                if ink != b' ' && x >= 0 && y >= 0 {
                    if let Some(pixel) = surface.read(x as u32, y as u32) {
                        self.under[row * width + column] = Some(pixel);
                        surface.write(x as u32, y as u32, if ink == b'X' { 0 } else { 0xffffff });
                    }
                }
            }
        }
        surface.flush_writes();
        self.visible = true;
        Ok(())
    }
    pub fn set_shape(&mut self, surface: &mut impl Pixels, shape: Shape) -> Result<(), Error> {
        self.mode(surface)?;
        if self.shape != shape {
            let visible = self.visible;
            self.hide(surface)?;
            self.shape = shape;
            if visible {
                self.show(surface)?;
            }
        }
        Ok(())
    }
    /// A different shape needs a fresh overlay, including its previous area.
    pub fn retained_shape(&self, shape: Shape) -> bool {
        self.visible && self.shape == shape
    }

    /// Snapshot just the visible ink. Holes in a glyph must still show
    /// the new frame. No cursor storage is borrowed by an in-flight blit.
    pub fn mask(&self, x: u32, y: u32, width: u32, height: u32) -> Option<CursorMask> {
        if !self.visible {
            return None;
        }
        let (w, h, hx, hy) = self.shape.geometry();
        let left = i64::from(self.x) - i64::from(hx) - i64::from(x);
        let top = i64::from(self.y) - i64::from(hy) - i64::from(y);
        if left >= i64::from(width) || top >= i64::from(height)
            || left + w as i64 <= 0 || top + h as i64 <= 0 {
            return None;
        }
        let mut mask = CursorMask {
            x: left.max(0) as u32,
            y: top.max(0) as u32,
            ..Default::default()
        };
        for row in 0..h {
            let py = top + row as i64;
            if !(0..i64::from(height)).contains(&py) {
                continue;
            }
            for col in 0..w {
                let px = left + col as i64;
                if (0..i64::from(width)).contains(&px) && self.under[row * w + col].is_some() {
                    let i = (py as u32 - mask.y) as usize;
                    let bit = 1 << (px as u32 - mask.x);
                    mask.rows[i] |= bit;
                    if self.shape.ink(col, row) == b'.' {
                        mask.white[i] |= bit;
                    }
                }
            }
        }
        mask.rows.iter().any(|&r| r != 0).then_some(mask)
    }

    /// Whether the visible glyph, with its hotspot at `at`, has ink in the
    /// rectangle at (x, y). A hidden cursor or Hidden shape has none.
    pub fn inks(&self, (x, y, width, height): (u32, u32, u32, u32), at: (u32, u32)) -> bool {
        if !self.visible {
            return false;
        }
        let (w, h, hx, hy) = self.shape.geometry();
        let left = i64::from(at.0) - i64::from(hx) - i64::from(x);
        let top = i64::from(at.1) - i64::from(hy) - i64::from(y);
        (0..h).any(|row| {
            let py = top + row as i64;
            (0..i64::from(height)).contains(&py)
                && (0..w).any(|col| {
                    let px = left + col as i64;
                    (0..i64::from(width)).contains(&px) && self.shape.ink(col, row) != b' '
                })
        })
    }

    /// Keep the saved pixels outside the damage when updating only part
    /// of the cursor. A complete present rebuilds the entire underlay.
    pub(crate) fn begin_composite(
        &mut self,
        width: u32,
        height: u32,
        shape: Shape,
        full: bool,
    ) -> Result<(), Error> {
        if (width, height) != (self.width, self.height) {
            return Err(Error::Mode);
        }
        self.shape = shape;
        if full {
            self.under.fill(None);
        }
        self.visible = true;
        Ok(())
    }
    pub fn composite_row(&mut self, y: u32, left: i32, row: &mut [u32]) {
        if !self.visible {
            return;
        }
        let (width, height, hx, hy) = self.shape.geometry();
        let local_y = y as i64 - (self.y as i64 - hy as i64);
        if !(0..height as i64).contains(&local_y) {
            return;
        }
        let local_y = local_y as usize;
        for column in 0..width {
            let x = self.x as i64 + column as i64 - hx as i64 - i64::from(left);
            if x < 0 {
                continue;
            }
            let ink = self.shape.ink(column, local_y);
            if ink != b' ' {
                if let Some(pixel) = row.get_mut(x as usize) {
                    self.under[local_y * width + column] = Some(*pixel & 0x00ff_ffff);
                    *pixel = if ink == b'X' { 0 } else { 0xffffff };
                }
            }
        }
    }
    /// The direct client must check the same clipped destination that
    /// show() will use when it saves the new cursor underlay.
    pub fn relative_position(&self, dx: i32, dy: i32) -> (u32, u32) {
        let clip = |p, delta, size: u32| {
            (i64::from(p) + i64::from(delta)).clamp(0, i64::from(size - 1)) as u32
        };
        (clip(self.x, dx, self.width), clip(self.y, dy, self.height))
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
        (self.x, self.y) = self.relative_position(dx, dy);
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
    fn ink_tests_follow_the_glyph_and_ignore_hidden_cursors() {
        let mut bytes = [0; 32 * 32 * 4];
        let mut surface = Surface::new(&mut bytes, 32, 32, 128).unwrap();
        let mut cursor = Cursor::new(32, 32).unwrap();
        let rect = (14, 14, 5, 5);
        assert!(!cursor.inks(rect, (16, 16)));
        cursor.show(&mut surface).unwrap();
        cursor.set_shape(&mut surface, Shape::Cross).unwrap();
        // The cross spans its hotspot +-8 with ink on both center lines.
        assert!(cursor.inks(rect, (16, 16)));
        assert!(cursor.inks(rect, (16, 6)));
        assert!(!cursor.inks(rect, (16, 5)));
        // Only blank corners of the glyph cover the rectangle.
        assert!(!cursor.inks(rect, (25, 25)));
        cursor.set_shape(&mut surface, Shape::Hidden).unwrap();
        assert!(!cursor.inks(rect, (16, 16)));
    }

    #[test]
    fn clipped_mask_and_restored_underlay_follow_visible_ink() {
        let mut bytes = [0; 32 * 32 * 4];
        let mut surface = Surface::new(&mut bytes, 32, 32, 128).unwrap();
        let mut cursor = Cursor::new(32, 32).unwrap();
        assert!(cursor.mask(0, 0, 32, 32).is_none());
        cursor.show(&mut surface).unwrap();
        cursor.set_shape(&mut surface, Shape::Cross).unwrap();
        let mask = cursor.mask(14, 14, 5, 5).unwrap();
        assert_eq!((mask.x, mask.y), (0, 0));
        assert_eq!(&mask.rows[..5], &[14, 31, 31, 31, 14]);
        assert_eq!(&mask.white[..5], &[10, 27, 0, 27, 10]);
        assert!(cursor.mask(0, 0, 14, 14).is_none());
        for y in 14..19 {
            let mut row = [0x123456; 5];
            cursor.composite_row(y, 14, &mut row);
            surface.write_row(14, y, &row);
        }
        cursor.hide(&mut surface).unwrap();
        for y in 0..32 {
            for x in 0..32 {
                let inside = (14..19).contains(&x) && (14..19).contains(&y);
                assert_eq!(surface.read(x, y), Some(if inside { 0x123456 } else { 0 }));
            }
        }
    }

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
    #[test]
    fn changing_resize_shapes_preserves_hotspot_and_clipped_underlay() {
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
        for shape in [
            Shape::SizeWe,
            Shape::SizeNs,
            Shape::SizeNwse,
            Shape::SizeNesw,
            Shape::Arrow,
        ] {
            cursor.set_shape(&mut surface, shape).unwrap();
            assert_eq!(cursor.position(), (16, 16));
            assert_eq!(surface.read(16, 16), Some(0));
        }
        cursor.move_relative(&mut surface, -100, -100).unwrap();
        cursor.set_shape(&mut surface, Shape::SizeWe).unwrap();
        cursor.move_relative(&mut surface, 100, 100).unwrap();
        cursor.set_shape(&mut surface, Shape::SizeNs).unwrap();
        cursor.hide(&mut surface).unwrap();
        for y in 0..32 {
            for x in 0..32 {
                assert_eq!(surface.read(x, y), Some(0x123456));
            }
        }
    }
}
