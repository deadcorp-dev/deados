//! Private representation for non-lockable, single-sample depth surfaces.
//! Depth occupies the low 16 or 24 bits. D24S8 keeps stencil in the high byte.
use super::resource::Image;
use super::{FMT_D16, FMT_D24S8, INVALID, raster::compare};

pub(super) fn quantize(z: f32, max: u32) -> u32 {
    // Keep an extra bit for rounding near the top of the D24 range.
    (f64::from(z.clamp(0., 1.)) * f64::from(max) + 0.5) as u32
}

pub(super) fn maximum(format: u32) -> u32 {
    if format == FMT_D16 { 0xffff } else { 0xff_ffff }
}

pub(super) fn clear(image: &mut Image, area: [u32; 4], flags: u32, z: f32, stencil: u32) {
    let max = maximum(image.format);
    let mask =
        (if flags & 2 != 0 { max } else { 0 }) | (if flags & 4 != 0 { 0xff00_0000 } else { 0 });
    let bits = (quantize(z, max) | stencil << 24) & mask;
    let [left, top, right, bottom] = area.map(|x| x as usize);
    let pitch = image.width as usize;
    if mask == u32::MAX {
        if left == 0 && right == pitch {
            image.pixels[top * pitch..bottom * pitch].fill(bits);
        } else {
            for y in top..bottom {
                let row = y * pitch;
                image.pixels[row + left..row + right].fill(bits);
            }
        }
        return;
    }
    for y in top..bottom {
        let row = y * pitch;
        for sample in &mut image.pixels[row + left..row + right] {
            *sample = (*sample & !mask) | bits;
        }
    }
}

#[derive(Clone, Copy)]
struct Face {
    fail: u32,
    z_fail: u32,
    pass: u32,
    func: u32,
}

impl Face {
    fn new(r: &[u32; 256], first: usize) -> Result<Self, i32> {
        if !r[first..first + 4].iter().all(|op| (1..=8).contains(op)) {
            return Err(INVALID);
        }
        Ok(Self {
            fail: r[first],
            z_fail: r[first + 1],
            pass: r[first + 2],
            func: r[first + 3],
        })
    }
}

struct Stencil {
    face: [Face; 2],
    reference: u8,
    read: u8,
    write: u8,
}

impl Stencil {
    fn apply(&self, op: u32, old: u8) -> u8 {
        let value = match op {
            1 => old,
            2 => 0,
            3 => self.reference,
            4 => old.saturating_add(1),
            5 => old.saturating_sub(1),
            6 => !old,
            7 => old.wrapping_add(1),
            8 => old.wrapping_sub(1),
            _ => unreachable!(),
        };
        (old & !self.write) | (value & self.write)
    }
}

pub(super) struct Depth<'a> {
    words: &'a mut [u32],
    pitch: usize,
    max: u32,
    func: u32,
    write: bool,
    stencil: Option<Stencil>,
}

impl<'a> Depth<'a> {
    pub(super) fn new(
        image: &'a mut Image,
        r: &[u32; 256],
        width: u32,
        height: u32,
    ) -> Result<Self, i32> {
        if image.locked || image.width < width || image.height < height {
            return Err(INVALID);
        }
        // W buffers and depth bias are outside the advertised profile.
        if r[7] > 1 || r[7] != 0 && (!(1..=8).contains(&r[23]) || r[175] != 0 || r[195] != 0) {
            return Err(INVALID);
        }
        let stencil = if r[52] != 0 {
            if image.format != FMT_D24S8 {
                return Err(INVALID);
            }
            let front = Face::new(r, 53)?;
            let back = if r[185] != 0 {
                Face::new(r, 186)?
            } else {
                front
            };
            Some(Stencil {
                face: [front, back],
                reference: r[57] as u8,
                read: r[58] as u8,
                write: r[59] as u8,
            })
        } else {
            None
        };
        Ok(Self {
            words: &mut image.pixels,
            pitch: image.width as usize,
            max: maximum(image.format),
            func: if r[7] != 0 { r[23] } else { 8 },
            write: r[7] != 0 && r[14] != 0,
            stencil,
        })
    }

    pub(super) fn test(&mut self, x: usize, y: usize, z: f32, ccw: bool) -> bool {
        let word = &mut self.words[y * self.pitch + x];
        let depth = quantize(z, self.max);
        let passed = compare(self.func, depth as i32, (*word & self.max) as i32);
        if let Some(s) = &self.stencil {
            let face = s.face[ccw as usize];
            let old = (*word >> 24) as u8;
            let accept = compare(
                face.func,
                i32::from(s.reference & s.read),
                i32::from(old & s.read),
            );
            let op = if !accept {
                face.fail
            } else if !passed {
                face.z_fail
            } else {
                face.pass
            };
            *word = (*word & 0xff_ffff) | u32::from(s.apply(op, old)) << 24;
            if !accept {
                return false;
            }
        }
        if passed && self.write {
            *word = (*word & !self.max) | depth;
        }
        passed
    }
}
