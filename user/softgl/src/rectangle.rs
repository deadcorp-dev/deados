//! OpenGL 2.1 sections 3.6.4 and 4.3. Pixel storage belongs to the
//! compiling client. Zoom, read and draw buffers belong to the caller.
use super::*;
use framebuffer::Access;

#[derive(Default)]
pub(super) enum Image {
    #[default]
    Empty,
    Bitmap(bitmap::Bitmap),
    Rectangle(Rectangle),
}

pub(super) struct Rectangle {
    pub size: [usize; 2],
    pub data: PixelData,
    // Captured color data is immutable for the life of a display list.
    pub texture: Option<frame::DeviceTexture>,
}

pub enum PixelData {
    Color(Vec<[u8; 4]>),
    Float(Vec<[f32; 4]>),
    Depth(Vec<f32>),
    Stencil(Vec<u8>),
    Packed(Vec<(f32, u8)>),
}

macro_rules! pixels {
    ($ty:ty, $variant:ident) => {
        impl From<Vec<$ty>> for PixelData {
            fn from(data: Vec<$ty>) -> Self {
                Self::$variant(data)
            }
        }
    };
}
pixels!([u8; 4], Color);
pixels!([f32; 4], Float);
pixels!(f32, Depth);
pixels!(u8, Stencil);
pixels!((f32, u8), Packed);

impl Image {
    fn capture<T>(size: [usize; 2], mut fetch: impl FnMut(usize, usize) -> T) -> Option<Self>
    where
        PixelData: From<Vec<T>>,
    {
        let [w, h] = size;
        if w == 0 || h == 0 {
            return Some(Self::Empty);
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(w.checked_mul(h)?).ok()?;
        for y in 0..h {
            for x in 0..w {
                pixels.push(fetch(x, y));
            }
        }
        Some(Self::Rectangle(Rectangle {
            size,
            data: pixels.into(),
            texture: None,
        }))
    }
}

impl Context {
    /// Fetch each source pixel exactly once before drawing or recording.
    pub fn draw_pixels<T>(
        &mut self,
        s: &mut Surface,
        size: [i32; 2],
        fetch: impl FnMut(usize, usize) -> T,
    ) where
        PixelData: From<Vec<T>>,
    {
        if !self.outside() {
            return;
        }
        if size.iter().any(|&v| v < 0) {
            return self.submit(s, Command::ListError(INVALID_VALUE));
        }
        if self.recording.is_none() && self.queries.discard_render() {
            return;
        }
        let Some(image) = Image::capture(size.map(|v| v as usize), fetch) else {
            return self.image_oom();
        };
        self.submit_image(s, image);
    }

    pub(super) fn copy_pixels(&mut self, s: &mut Surface, [x, y, w, h]: [i32; 4], kind: u32) {
        if w < 0 || h < 0 {
            return self.error(INVALID_VALUE);
        }
        let access = match kind {
            0x1800 => Access::ReadColor,
            0x1801 => Access::ReadDepth,
            0x1802 => Access::ReadStencil,
            0x84f9 => Access::ReadPacked,
            _ => return self.error(INVALID_ENUM),
        };
        if self.queries.discard_render() || !self.raster.valid || w == 0 || h == 0 {
            return;
        }
        let size = [w as usize, h as usize];
        if access == Access::ReadColor
            && self.targets.read == 0
            && self.targets.draw == 0
            && self.state.read != 0
            && self.flags & (state::DISCARD | state::OFFSET) == 0
        {
            match s.device_copy_pixels(self, [x, y], size) {
                Ok(true) => return,
                Ok(false) => {}
                Err(()) => return self.error(INVALID_OPERATION),
            }
        }
        let u = |i: usize| x.saturating_add(i as i32);
        let v = |j: usize| y.saturating_add(j as i32);
        // Detach the snapshot before borrowing the draw target. The two
        // selectors may refer to different attachments or overlap.
        let mut snapshot = None;
        self.with_target(s, access, |_, src| {
            snapshot = Some(match access {
                Access::ReadColor => Image::capture(size, |i, j| src.rgba(u(i), v(j))),
                Access::ReadDepth => Image::capture(size, |i, j| src.depth_at(u(i), v(j))),
                Access::ReadStencil => Image::capture(size, |i, j| src.stencil_at(u(i), v(j))),
                Access::ReadPacked => Image::capture(size, |i, j| {
                    (src.depth_at(u(i), v(j)), src.stencil_at(u(i), v(j)))
                }),
                Access::Draw => unreachable!(),
            });
        });
        match snapshot {
            Some(Some(mut image)) => self.draw_image(s, &mut image),
            Some(None) => self.error(OUT_OF_MEMORY),
            None => {} // with_target reported a failed read
        }
    }

    pub(super) fn submit_image(&mut self, s: &mut Surface, mut image: Image) {
        if let Some(list) = &mut self.recording {
            let execute = list.execute;
            if !list.failed
                && (list.images.try_reserve(1).is_err() || list.code.try_reserve(1).is_err())
            {
                self.image_oom();
            }
            if execute {
                self.draw_image(s, &mut image);
            }
            if let Some(list) = &mut self.recording
                && !list.failed
            {
                list.code.push(Command::Image(list.images.len()));
                list.images.push(image);
            }
        } else {
            self.draw_image(s, &mut image);
        }
    }

    pub(super) fn image_oom(&mut self) {
        if let Some(list) = &mut self.recording {
            list.failed = true;
        }
        self.error(OUT_OF_MEMORY);
    }

    pub(super) fn replay_image(&mut self, s: &mut Surface, list: usize, index: usize) {
        let Some(slot) = self.lists[list].images.get_mut(index) else {
            return self.error(INVALID_OPERATION);
        };
        // Drawing is synchronous and cannot edit a list. Move the owned
        // source out temporarily to avoid aliasing the mutable context.
        let mut image = core::mem::take(slot);
        self.draw_image(s, &mut image);
        self.lists[list].images[index] = image;
    }

    fn draw_image(&mut self, s: &mut Surface, image: &mut Image) {
        if !self.outside() || self.queries.discard_render() || !self.raster.valid {
            return;
        }
        let empty = match image {
            Image::Empty => return,
            Image::Bitmap(b) => b.size.contains(&0),
            Image::Rectangle(_) => false,
        };
        if !empty && self.flags & state::DISCARD == 0 {
            if let Some(exe) = self.programs.active()
                && (!exe.valid() || exe.load_blocks(&self.buffers).is_none())
            {
                return self.error(INVALID_OPERATION);
            }
            // Pixel rectangles are independent of polygon offset. Keep
            // this state until an offscreen batch has finished as well.
            let flags = self.flags;
            self.flags &= !state::OFFSET;
            let mut drawn = false;
            let mut draw = |c: &mut Context, target: &mut Surface| {
                match image {
                    Image::Bitmap(b) => target.bitmap(c, b),
                    Image::Rectangle(rect) => target.pixels_rect(c, rect),
                    Image::Empty => unreachable!(),
                }
                drawn = true;
            };
            if self.targets.draw != 0 && !s.offscreen() {
                self.with_target(s, Access::Draw, draw);
            } else {
                draw(self, s);
            }
            self.flags = flags;
            if !drawn {
                return;
            }
        }
        if let Image::Bitmap(b) = image {
            self.raster.vertex.p[0] += b.movement[0];
            self.raster.vertex.p[1] += b.movement[1];
        }
    }
}
