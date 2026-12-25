//! Packed, little-endian 32-bit surfaces. Offsets are relative to the
//! allocation, never caller supplied physical or kernel addresses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Bgrx,
    /// Premultiplied components for source-over operations.
    Bgra,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    Storage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    width: u32,
    height: u32,
    pitch: usize,
    format: Format,
}

impl Layout {
    pub fn new(width: u32, height: u32, pitch: usize, format: Format) -> Result<Self, Error> {
        if !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || pitch & 3 != 0
            || pitch < width as usize * 4
            || pitch.checked_mul(height as usize).is_none()
        {
            return Err(Error::Geometry);
        }
        Ok(Self {
            width,
            height,
            pitch,
            format,
        })
    }

    pub fn dimensions(self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn bytes(self) -> usize {
        self.pitch * self.height as usize
    }
    pub fn pitch(self) -> usize {
        self.pitch
    }
    pub fn format(self) -> Format {
        self.format
    }
    pub(super) fn at(self, x: usize, y: usize) -> usize {
        debug_assert!(x < self.width as usize && y < self.height as usize);
        y * self.pitch + x * 4
    }
    pub(super) fn encode(self, value: u32) -> [u8; 4] {
        match self.format {
            Format::Bgrx => (value & 0x00ff_ffff).to_le_bytes(),
            Format::Bgra => value.to_le_bytes(),
        }
    }
}

#[derive(Debug)]
pub struct Surface<'a> {
    pub(super) bytes: &'a mut [u8],
    pub(super) layout: Layout,
}

impl<'a> Surface<'a> {
    pub fn new(bytes: &'a mut [u8], width: u32, height: u32, pitch: usize) -> Result<Self, Error> {
        Self::bind(bytes, Layout::new(width, height, pitch, Format::Bgrx)?)
    }

    pub fn bind(bytes: &'a mut [u8], layout: Layout) -> Result<Self, Error> {
        let bytes = bytes.get_mut(..layout.bytes()).ok_or(Error::Storage)?;
        Ok(Self { bytes, layout })
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }
    pub fn pixel(&self, x: u32, y: u32) -> Option<u32> {
        if x >= self.layout.width || y >= self.layout.height {
            return None;
        }
        let at = self.layout.at(x as usize, y as usize);
        let value = u32::from_le_bytes(self.bytes[at..at + 4].try_into().ok()?);
        Some(match self.layout.format {
            Format::Bgrx => value & 0x00ff_ffff,
            Format::Bgra => value,
        })
    }
    pub fn put(&mut self, x: u32, y: u32, value: u32) {
        if x < self.layout.width && y < self.layout.height {
            let at = self.layout.at(x as usize, y as usize);
            self.bytes[at..at + 4].copy_from_slice(&self.layout.encode(value));
        }
    }
    pub fn blend_rgb(&mut self, x: u32, y: u32, color: u32, coverage: u8) {
        if x >= self.layout.width || y >= self.layout.height {
            return;
        }
        let at = self.layout.at(x as usize, y as usize);
        let result = if coverage == 255 {
            color & 0x00ff_ffff
        } else {
            let background = u32::from_le_bytes([
                self.bytes[at],
                self.bytes[at + 1],
                self.bytes[at + 2],
                self.bytes[at + 3],
            ]);
            blend_rgb_pixel(color, background, coverage)
        };
        self.bytes[at..at + 4].copy_from_slice(&result.to_le_bytes());
    }
    pub fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        if y >= self.layout.height || x >= self.layout.width || pixels.is_empty() {
            return;
        }
        let count = pixels.len().min((self.layout.width - x) as usize);
        let at = self.layout.at(x as usize, y as usize);
        let (dst, _) = self.bytes[at..at + count * 4].as_chunks_mut::<4>();
        match self.layout.format {
            Format::Bgrx => {
                for (out, &px) in dst.iter_mut().zip(&pixels[..count]) {
                    *out = (px & 0x00ff_ffff).to_le_bytes();
                }
            }
            Format::Bgra => {
                for (out, &px) in dst.iter_mut().zip(&pixels[..count]) {
                    *out = px.to_le_bytes();
                }
            }
        }
    }
}

/// Exact `(front * coverage + back * (255 - coverage) + 127) / 255` across all
/// three 8-bit BGR channels simultaneously in 64-bit integer arithmetic.
#[inline(always)]
pub fn blend_rgb_pixel(color: u32, background: u32, coverage: u8) -> u32 {
    if coverage == 255 {
        return color & 0x00ff_ffff;
    }
    let f = u64::from(color);
    let b = u64::from(background);
    // Pack B into bits 0..16, G into bits 16..32, R into bits 32..48.
    let fp = ((f & 0xff_0000) << 16) | ((f & 0x00_ff00) << 8) | (f & 0x00_00ff);
    let bp = ((b & 0xff_0000) << 16) | ((b & 0x00_ff00) << 8) | (b & 0x00_00ff);
    let c = u64::from(coverage);
    let inv = 255 - c;
    let t = fp * c + bp * inv + 0x0000_007f_007f_007f;
    // For every 0 <= t <= 65152, (t + (t >> 8) + 1) >> 8 == t / 255 exactly,
    // and each 16-bit lane stays <= 0xff7f with zero cross-lane carry.
    let q = ((t + ((t >> 8) & 0x0000_00ff_00ff_00ff) + 0x0000_0001_0001_0001) >> 8)
        & 0x0000_00ff_00ff_00ff;
    (((q >> 16) as u32) & 0xff_0000) | (((q >> 8) as u32) & 0x00_ff00) | ((q as u32) & 0x00_00ff)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn clipped(self, (width, height): (u32, u32)) -> Option<Self> {
        let r = Self {
            left: self.left.max(0),
            top: self.top.max(0),
            right: self.right.min(width.min(i32::MAX as u32) as i32),
            bottom: self.bottom.min(height.min(i32::MAX as u32) as i32),
        };
        (r.left < r.right && r.top < r.bottom).then_some(r)
    }

    /// The area of a rectangle previously clipped to a surface.
    pub(crate) fn area(self) -> usize {
        self.right.abs_diff(self.left) as usize * self.bottom.abs_diff(self.top) as usize
    }
}
