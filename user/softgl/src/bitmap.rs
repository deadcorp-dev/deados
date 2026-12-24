//! OpenGL 2.1 sections 2.13 and 3.7. Raster attributes are captured
//! when the position is set, before subsequent pixel drawing commands.
use super::*;

pub(super) struct RasterPosition {
    pub vertex: Vertex,
    pub distance: f32,
    pub valid: bool,
}

impl Default for RasterPosition {
    fn default() -> Self {
        let origin = [0., 0., 0., 1.];
        let mut vertex = Vertex {
            p: origin,
            rgb: [1.; 3],
            alpha: 1.,
            uv: origin,
            ..Default::default()
        };
        vertex.vary[1..FIXED_UNITS].fill(origin);
        Self {
            vertex,
            distance: 0.,
            valid: true,
        }
    }
}

impl Context {
    pub(super) fn raster_pos(&mut self, position: [f32; 4]) {
        let (mut vertex, distance) = if let Some(exe) = self.programs.active() {
            if !exe.valid() || exe.load_blocks(&self.buffers).is_none() {
                return self.error(INVALID_OPERATION);
            }
            let Some(v) = exe.vertex(
                (&self.textures, &self.buffers),
                0,
                0,
                DrawParameters::default(),
                |i| Some(if i == 0 { position } else { self.generic[i] }),
            ) else {
                return self.error(INVALID_OPERATION);
            };
            (v, 0.)
        } else {
            let eye = transform(self.matrices[0], position);
            (self.fixed_vertex(position, eye, true), eye[2].abs())
        };
        let [x, y, z, w] = vertex.p;
        if !(w > 0. && w.is_finite() && x.abs() <= w && y.abs() <= w && z.abs() <= w)
            || (self.flags & state::CLIP != 0 && vertex.plane < 0.)
        {
            self.raster.valid = false;
            return;
        }
        let [vx, vy, width, height] = self.viewport.map(|v| v as f32);
        let [near, far] = self.state.range;
        // The GL query returns bottom-up window coordinates and clip W.
        vertex.p = [
            vx + (x / w + 1.) * width * 0.5,
            vy + (y / w + 1.) * height * 0.5,
            near + (far - near) * (z / w + 1.) * 0.5,
            w,
        ];
        self.raster = RasterPosition {
            vertex,
            distance,
            valid: true,
        };
    }

    pub(super) fn window_pos(&mut self, [x, y, z, _]: [f32; 4]) {
        let [near, far] = self.state.range;
        let mut vertex = Vertex {
            p: [x, y, near + z.clamp(0., 1.) * (far - near), 1.],
            rgb: self.color,
            alpha: self.alpha,
            uv: self.texcoord[0],
            ..Default::default()
        };
        vertex.vary[1..FIXED_UNITS].copy_from_slice(&self.texcoord[1..]);
        self.raster = RasterPosition {
            vertex,
            distance: 0.,
            valid: true,
        };
    }

    pub(super) fn raster_values(&mut self, name: u32) -> Option<([f32; 4], usize)> {
        let v = self.raster.vertex;
        let one = |x| ([x, 0., 0., 0.], 1);
        Some(match name {
            0xb04 => ([v.rgb[0], v.rgb[1], v.rgb[2], v.alpha], 4),
            0xb05 => one(1.),
            0xb06 => {
                let i = self.coordinate_unit()?;
                (if i == 0 { v.uv } else { v.vary[i] }, 4)
            }
            0xb07 => (v.p, 4),
            0xb08 => one(if self.raster.valid { 1. } else { 0. }),
            0xb09 => one(self.raster.distance),
            _ => unreachable!(),
        })
    }
}

/// The rows stored in a list exclude padding and whole skipped bytes.
/// The first byte can still start partway through a group of eight bits.
#[derive(Default)]
pub(super) struct Bitmap {
    pub size: [usize; 2],
    pub origin: [f32; 2],
    pub movement: [f32; 2],
    stride: usize,
    first: usize,
    bits: Vec<u8>,
}

impl Bitmap {
    pub fn set(&self, x: usize, y: usize) -> bool {
        let bit = self.first + x;
        self.bits[self.stride * y + bit / 8] & (0x80 >> (bit % 8)) != 0
    }
}

impl Context {
    /// Capture the input now. Raster position, fragment state and the
    /// framebuffer are selected when the bitmap executes.
    ///
    /// # Safety
    /// Unless an unpack buffer is bound, the caller provides every byte
    /// addressed by the active unpack layout. Empty images need no data.
    pub unsafe fn bitmap(
        &mut self,
        s: &mut Surface,
        size: [i32; 2],
        origin: [f32; 2],
        movement: [f32; 2],
        data: *const u8,
    ) {
        // SAFETY: forward the same unpack contract to both bitmap readers.
        unsafe { self.unpack_bits(s, size, origin, movement, data, false) }
    }

    /// # Safety
    /// The caller supplies the rows addressed by the active bitmap layout
    /// or an offset into the current unpack buffer.
    pub unsafe fn draw_stencil_bits(&mut self, s: &mut Surface, size: [i32; 2], data: *const u8) {
        unsafe { self.unpack_bits(s, size, [0.; 2], [0.; 2], data, true) }
    }

    unsafe fn unpack_bits(
        &mut self,
        s: &mut Surface,
        size: [i32; 2],
        origin: [f32; 2],
        movement: [f32; 2],
        data: *const u8,
        stencil: bool,
    ) {
        if !self.outside() {
            return;
        }
        if size.iter().any(|&v| v < 0) {
            return self.submit(s, Command::ListError(INVALID_VALUE));
        }
        let [w, h] = size.map(|v| v as usize);
        let mut image = Bitmap {
            size: [w, h],
            origin,
            movement,
            ..Default::default()
        };
        if w != 0 && h != 0 {
            let Some((start, stride, first, bytes, extent, lsb)) = self.unpack.bitmap_rows(w, h)
            else {
                let error = if self.buffers.unpack != 0 {
                    INVALID_OPERATION
                } else {
                    INVALID_VALUE
                };
                return self.error(error);
            };
            let Some(p) = self.pixel_address(false, data.cast_mut(), extent, 1, None) else {
                return;
            };
            if p.is_null() {
                return self.error(INVALID_VALUE);
            }
            let Some(count) = bytes.checked_mul(h) else {
                return self.image_oom();
            };
            if image.bits.try_reserve_exact(count).is_err() {
                return self.image_oom();
            }
            image.first = first;
            image.stride = bytes;
            for y in 0..h {
                // SAFETY: bitmap_rows checked the last byte against isize::MAX
                // and pixel_address validated the entire bound buffer range.
                // Never read alignment padding or bytes skipped by PixelStore.
                let row = unsafe { core::slice::from_raw_parts(p.add(start + y * stride), bytes) };
                if lsb {
                    image.bits.extend(row.iter().map(|b| b.reverse_bits()));
                } else {
                    image.bits.extend_from_slice(row);
                }
            }
        }

        if stencil {
            self.draw_pixels(s, size, |x, y| u8::from(image.set(x, y)));
        } else {
            self.submit_image(s, rectangle::Image::Bitmap(image));
        }
    }
}
