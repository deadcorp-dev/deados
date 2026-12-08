//! Original DeadOS desktop backgrounds and bounded BMP sampling. Pixel values
//! are top-down 0x00RRGGBB, matching the shell's 32-bit DIB transport.
#[derive(Clone, Copy)]
pub struct Bitmap<'a> {
    bytes: &'a [u8],
    width: u32,
    height: u32,
    row: usize,
    offset: usize,
    bpp: usize,
    top_down: bool,
}
impl<'a> Bitmap<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let u16_at = |n| Some(u16::from_le_bytes(bytes.get(n..n + 2)?.try_into().ok()?));
        let u32_at = |n| Some(u32::from_le_bytes(bytes.get(n..n + 4)?.try_into().ok()?));
        if bytes.get(..2)? != b"BM" || u32_at(14)? != 40 || u16_at(26)? != 1 || u32_at(30)? != 0 {
            return None;
        }
        let width = u32_at(18)? as i32;
        let signed_height = u32_at(22)? as i32;
        let height = signed_height.unsigned_abs();
        let bpp = match u16_at(28)? {
            24 => 3,
            32 => 4,
            _ => return None,
        };
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return None;
        }
        let row = (width as usize * bpp + 3) & !3;
        let offset = u32_at(10)? as usize;
        if offset < 54 || offset.checked_add(row.checked_mul(height as usize)?)? > bytes.len() {
            return None;
        }
        Some(Self {
            bytes,
            width: width as u32,
            height,
            row,
            offset,
            bpp,
            top_down: signed_height < 0,
        })
    }
    fn pixel(self, x: u32, y: u32) -> u32 {
        let row = if self.top_down {
            y
        } else {
            self.height - 1 - y
        };
        let i = self.offset + row as usize * self.row + x as usize * self.bpp;
        u32::from(self.bytes[i])
            | u32::from(self.bytes[i + 1]) << 8
            | u32::from(self.bytes[i + 2]) << 16
    }
}
#[derive(Clone, Copy)]
pub enum Source<'a> {
    None,
    Horizon,
    Midnight,
    Forest,
    Bitmap(Bitmap<'a>),
}
impl Source<'_> {
    fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Bitmap(b) => (b.width, b.height),
            _ => (1024, 768),
        }
    }
    fn pixel(self, x: u32, y: u32) -> u32 {
        if let Self::Bitmap(b) = self {
            return b.pixel(x, y);
        }
        // Original geometric gradient landscapes; no third-party wallpaper.
        let x = x as i32;
        let y = y as i32;
        let (a, b, glow) = match self {
            Self::Horizon => (0x172c54, 0x9c5348, 0xe9a76a),
            Self::Midnight => (0x071326, 0x202c59, 0x4a77aa),
            Self::Forest => (0x102e31, 0x315f44, 0x8ea76b),
            _ => (0, 0, 0),
        };
        fn blend(a: u32, b: u32, t: u32) -> u32 {
            let mut out = 0;
            for bit in [0, 8, 16] {
                let (a, b) = ((a >> bit) & 255, (b >> bit) & 255);
                out |= ((a * (255 - t) + b * t) / 255) << bit;
            }
            out
        }
        let base = blend(a, b, (y * 255 / 767) as u32);
        let dx = x - 690;
        let dy = y - 240;
        let light = (150 - (dx * dx + dy * dy) / 1300).clamp(0, 150) as u32;
        let sky = blend(base, glow, light);
        // Two layered diagonal silhouettes give the background some depth.
        let ridge = 530 + (x - 450) * (x - 450) / 2600 - x / 10;
        if y > ridge + 85 - x / 14 {
            blend(a, 0x080e1c, 120)
        } else if y > ridge {
            blend(a, b, 75)
        } else {
            sky
        }
    }
}
pub const COLORS: [u32; 6] = [0x3a6ea5, 0x315b4b, 0x3a3f4b, 0x000000, 0x706b8e, 0x78463d];
pub const COLOR_NAMES: [&str; 6] = [
    "Classic blue",
    "Forest green",
    "Slate",
    "Black",
    "Lavender",
    "Brick red",
];
pub const PLACEMENTS: [&str; 5] = ["Center", "Tile", "Stretch", "Fit", "Fill"];

pub struct Sampler<'a> {
    source: Source<'a>,
    color: u32,
    size: (u32, u32),
    draw: (u32, u32),
    origin: (i32, i32),
    tile: bool,
}
impl<'a> Sampler<'a> {
    pub fn new(source: Source<'a>, color: u32, placement: usize, width: u32, height: u32) -> Self {
        let (sw, sh) = source.dimensions();
        let (w, h) = (width.max(1), height.max(1));
        let draw = match placement {
            0 | 1 => (sw, sh),
            2 => (w, h),
            3 | 4 => {
                let width_limited = u64::from(w) * u64::from(sh) <= u64::from(h) * u64::from(sw);
                if width_limited == (placement == 3) {
                    (
                        w,
                        (u64::from(w) * u64::from(sh) / u64::from(sw)).max(1) as u32,
                    )
                } else {
                    (
                        (u64::from(h) * u64::from(sw) / u64::from(sh)).max(1) as u32,
                        h,
                    )
                }
            }
            _ => (w, h),
        };
        Self {
            source,
            color,
            size: (sw, sh),
            draw,
            origin: (
                (w as i32 - draw.0 as i32) / 2,
                (h as i32 - draw.1 as i32) / 2,
            ),
            tile: placement == 1,
        }
    }
    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        if matches!(self.source, Source::None) {
            return self.color;
        }
        if self.tile {
            return self.source.pixel(x % self.size.0, y % self.size.1);
        }
        let (x, y) = (x as i32 - self.origin.0, y as i32 - self.origin.1);
        if x < 0 || y < 0 || x as u32 >= self.draw.0 || y as u32 >= self.draw.1 {
            return self.color;
        }
        let sx = (u64::from(x as u32) * u64::from(self.size.0) / u64::from(self.draw.0)) as u32;
        let sy = (u64::from(y as u32) * u64::from(self.size.1) / u64::from(self.draw.1)) as u32;
        self.source.pixel(sx, sy)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bmp_orientation_padding_and_scaling() {
        let mut data = [0u8; 62];
        data[..2].copy_from_slice(b"BM");
        data[10..14].copy_from_slice(&54u32.to_le_bytes());
        data[14..18].copy_from_slice(&40u32.to_le_bytes());
        data[18..22].copy_from_slice(&1u32.to_le_bytes());
        data[22..26].copy_from_slice(&2u32.to_le_bytes());
        data[26..28].copy_from_slice(&1u16.to_le_bytes());
        data[28..30].copy_from_slice(&24u16.to_le_bytes());
        data[54..57].copy_from_slice(&[1, 2, 3]);
        data[58..61].copy_from_slice(&[4, 5, 6]);
        assert!(Bitmap::parse(&data[..61]).is_none());
        let source = Source::Bitmap(Bitmap::parse(&data).unwrap());
        let centered = Sampler::new(source, 0xff, 0, 3, 2);
        assert_eq!(centered.pixel(0, 0), 0xff);
        assert_eq!(centered.pixel(1, 0), 0x060504);
        assert_eq!(centered.pixel(1, 1), 0x030201);
        let tiled = Sampler::new(source, 0, 1, 3, 4);
        assert_eq!(tiled.pixel(2, 3), 0x030201);
        let fit = Sampler::new(source, 0xaa, 3, 4, 4);
        assert_eq!(fit.pixel(0, 0), 0xaa);
        assert_eq!(fit.pixel(1, 3), 0x030201);
        data[22..26].copy_from_slice(&(-2i32).to_le_bytes());
        assert_eq!(Bitmap::parse(&data).unwrap().pixel(0, 0), 0x030201);
    }
    #[test]
    fn builtins_sample_all_placements() {
        for source in [
            Source::None,
            Source::Horizon,
            Source::Midnight,
            Source::Forest,
        ] {
            for p in 0..5 {
                let sampler = Sampler::new(source, COLORS[0], p, 1280, 720);
                for (x, y) in [(0, 0), (1279, 719), (640, 360)] {
                    assert!(sampler.pixel(x, y) <= 0xffffff);
                }
            }
        }
    }
}
