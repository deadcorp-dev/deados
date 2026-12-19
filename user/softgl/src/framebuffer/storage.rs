use super::*;

#[derive(Default)]
pub(super) struct Renderbuffer {
    pub name: u32,
    pub bound: bool,
    pub deleted: bool,
    pub(super) format: u32,
    size: [usize; 2],
    color: Vec<[u8; 4]>,
    pub(super) depth: Vec<f32>,
    pub(super) stencil: Vec<u8>,
}
impl Renderbuffer {
    pub(super) fn depth_bits(&self) -> u32 {
        match self.format {
            0x81a5 => 16,
            0x81a6 | 0x1902 | 0x88f0 | 0x84f9 => 24,
            0x81a7 | 0x8cac | 0x8cad => 32,
            _ => 0,
        }
    }
    fn stencil_bits(&self) -> u32 {
        match self.format {
            0x8d48 | 0x1901 | 0x88f0 | 0x84f9 | 0x8cad => 8,
            _ => 0,
        }
    }
    fn color_bits(&self) -> [u32; 4] {
        match self.format {
            0x8051 | 0x1907 => [8, 8, 8, 0],
            0x8058 | 0x1908 | 0x8c43 => [8; 4],
            _ => [0; 4],
        }
    }
}

impl Context {
    pub fn gen_renderbuffers(&mut self, count: i32, mut emit: impl FnMut(usize, u32)) {
        self.fb_op(|c| {
            let count = usize::try_from(count).map_err(|_| INVALID_VALUE)?;
            c.targets
                .buffers
                .try_reserve(count)
                .map_err(|_| OUT_OF_MEMORY)?;
            let mut name = 0u32;
            for i in 0..count {
                loop {
                    name = name.checked_add(1).ok_or(OUT_OF_MEMORY)?;
                    if c.targets.buffer_index(name).is_none() {
                        break;
                    }
                }
                let obj = Renderbuffer {
                    name,
                    format: 0x1908,
                    ..Default::default()
                };
                if let Some(slot) = c.targets.buffers.iter_mut().find(|b| b.name == 0) {
                    *slot = obj;
                } else {
                    c.targets.buffers.push(obj);
                }
                emit(i, name);
            }
            Ok(())
        })
    }
    pub fn bind_renderbuffer(&mut self, target: u32, name: u32) {
        self.fb_op(|c| {
            if target != RB {
                return Err(INVALID_ENUM);
            }
            c.targets.renderbuffer = if name == 0 {
                None
            } else {
                let i = c.targets.buffer_index(name).ok_or(INVALID_OPERATION)?;
                c.targets.buffers[i].bound = true;
                Some(i)
            };
            Ok(())
        })
    }
    pub fn is_renderbuffer(&mut self, name: u32) -> bool {
        self.outside()
            && self
                .targets
                .buffer_index(name)
                .is_some_and(|i| self.targets.buffers[i].bound)
    }
    pub fn delete_renderbuffers(&mut self, count: i32, mut get: impl FnMut(usize) -> u32) {
        self.fb_op(|c| {
            for i in 0..usize::try_from(count).map_err(|_| INVALID_VALUE)? {
                let Some(j) = c.targets.buffer_index(get(i)) else {
                    continue;
                };
                if c.targets.renderbuffer == Some(j) {
                    c.targets.renderbuffer = None;
                }
                c.targets.buffers[j].deleted = true;
                let old = Attachment::Renderbuffer(j);
                c.detach_bound(|a| a == old);
                c.release_attachment(old);
            }
            Ok(())
        })
    }
    pub fn renderbuffer_storage(&mut self, target: u32, format: u32, w: i32, h: i32) {
        self.fb_op(|c| {
            if target != RB {
                return Err(INVALID_ENUM);
            }
            let index = c.targets.renderbuffer.ok_or(INVALID_OPERATION)?;
            let size = [w as usize, h as usize];
            if size.iter().any(|&v| v > MAX_SIZE) {
                return Err(INVALID_VALUE);
            }
            let n = size[0] * size[1];
            // Build the replacement before releasing the previous attachment.
            let mut b = Renderbuffer {
                format,
                size,
                name: c.targets.buffers[index].name,
                bound: true,
                ..Default::default()
            };
            // Depth and stencil may be attached, cleared and blitted independently.
            if b.stencil_bits() != 0 {
                b.stencil.try_reserve_exact(n).map_err(|_| OUT_OF_MEMORY)?;
                b.stencil.resize(n, 0);
            }
            if b.depth_bits() != 0 {
                b.depth.try_reserve_exact(n).map_err(|_| OUT_OF_MEMORY)?;
                b.depth.resize(n, 1.);
            } else if b.color_bits()[0] != 0 {
                b.color.try_reserve_exact(n).map_err(|_| OUT_OF_MEMORY)?;
                b.color.resize(n, [0; 4]);
            } else if b.stencil_bits() == 0 {
                return Err(INVALID_ENUM);
            }
            c.targets.buffers[index] = b;
            Ok(())
        })
    }
    pub fn renderbuffer_parameter(&mut self, target: u32, pname: u32) -> Option<i32> {
        self.fb_op(|c| {
            if target != RB {
                return Err(INVALID_ENUM);
            }
            let b = &c.targets.buffers[c.targets.renderbuffer.ok_or(INVALID_OPERATION)?];
            let value = match pname {
                0x8d42 => b.size[0] as u32,
                0x8d43 => b.size[1] as u32,
                0x8d44 => b.format,
                0x8d50..=0x8d53 => b.color_bits()[(pname - 0x8d50) as usize],
                0x8d54 => b.depth_bits(),
                0x8d55 => b.stencil_bits(),
                0x8cab => 0,
                _ => return Err(INVALID_ENUM),
            };
            Ok(Some(value as i32))
        })
    }

    // Look up the current storage on each operation. Redefining an
    // attached texture or renderbuffer can change its color encoding.
    pub(super) fn srgb_attachment(&self, image: Attachment) -> bool {
        match image {
            Attachment::Texture { serial, level, .. } => self
                .textures
                .attached(serial, level)
                .is_some_and(|im| im.srgb()),
            Attachment::Renderbuffer(i) => self.targets.buffers[i].format == 0x8c43,
            Attachment::Empty => false,
        }
    }

    pub(super) fn depth_format(&self, image: Attachment) -> u32 {
        match image {
            Attachment::Renderbuffer(i) => match self.targets.buffers[i].format {
                0x1902 => 0x81a6,
                0x84f9 => 0x88f0,
                0x1901 => 0x8d48,
                format => format,
            },
            Attachment::Texture { serial, level, .. } => self
                .textures
                .attached(serial, level)
                .map_or(0, |im| im.depth_format()),
            Attachment::Empty => 0,
        }
    }

    pub(super) fn bits(&self, image: Attachment, key: u32) -> u32 {
        match image {
            Attachment::Empty => 0,
            Attachment::Texture { serial, level, .. } if key == 0x8216 => self
                .textures
                .attached(serial, level)
                .map_or(0, |im| im.depth_bits()),
            Attachment::Texture { serial, level, .. } => match self
                .textures
                .attached(serial, level)
                .and_then(|im| im.color_alpha())
            {
                Some(alpha) if key < 0x8215 || key == 0x8215 && alpha => 8,
                _ => 0,
            },
            Attachment::Renderbuffer(i) => {
                let b = &self.targets.buffers[i];
                match key {
                    0x8212..=0x8215 => b.color_bits()[(key - 0x8212) as usize],
                    0x8216 => b.depth_bits(),
                    0x8217 => b.stencil_bits(),
                    _ => 0,
                }
            }
        }
    }

    pub(crate) fn draw_bits(&self, key: u32) -> i32 {
        let Some(f) = self
            .targets
            .frames
            .iter()
            .find(|f| f.name == self.targets.draw)
        else {
            return match key {
                0x8212..=0x8214 => 8,
                0x8216 => 32,
                _ => 0,
            };
        };
        self.bits(
            match key {
                0x8216 => f.depth,
                0x8217 => f.stencil,
                _ => f.color(self.state.draw[0]),
            },
            key,
        ) as i32
    }

    pub(super) fn image_size(&self, image: Attachment) -> [usize; 2] {
        match image {
            Attachment::Empty => [0; 2],
            Attachment::Texture { serial, level, .. } => self
                .textures
                .attached(serial, level)
                .map_or([0; 2], |im| im.size),
            Attachment::Renderbuffer(i) => self.targets.buffers[i].size,
        }
    }

    pub(super) fn status(&self, f: &Frame) -> u32 {
        if f.images().all(|a| a == Attachment::Empty) {
            return 0x8cd7;
        }
        for (a, key) in f
            .colors
            .iter()
            .map(|&a| (a, 0x8212))
            .chain([(f.depth, 0x8216), (f.stencil, 0x8217)])
        {
            if a != Attachment::Empty && (self.image_size(a).contains(&0) || self.bits(a, key) == 0)
            {
                return INCOMPLETE;
            }
        }
        let draw = if self.targets.draw == f.name {
            self.state.draw
        } else {
            f.draw
        };
        let read = if self.targets.read == f.name {
            self.state.read
        } else {
            f.read
        };
        if draw
            .iter()
            .any(|&v| v != 0 && f.color(v) == Attachment::Empty)
        {
            return 0x8cdb;
        }
        if read != 0 && f.color(read) == Attachment::Empty {
            return 0x8cdc;
        }
        COMPLETE
    }
    pub fn framebuffer_status(&mut self, target: u32) -> u32 {
        self.fb_op(|c| {
            let name = c.targets.binding(target)?;
            Ok(c.targets
                .frames
                .iter()
                .find(|f| f.name == name)
                .map_or(COMPLETE, |f| c.status(f)))
        })
    }

    fn color_storage(&mut self, image: Attachment) -> Option<&mut Vec<[u8; 4]>> {
        match image {
            Attachment::Empty => None,
            Attachment::Texture { serial, level, .. } => {
                Some(&mut self.textures.attached_mut(serial, level)?.pixels)
            }
            Attachment::Renderbuffer(i) => Some(&mut self.targets.buffers[i].color),
        }
    }

    // Only synchronous drawing and readback use this route. Move the actual
    // storage into the rasterizer for the call, then return it to its owner.
    // Nothing here copies a full image or caches a stale texture after resize.
    pub(crate) fn with_target(
        &mut self,
        window: &mut Surface,
        access: Access,
        op: impl FnOnce(&mut Context, &mut Surface),
    ) {
        let name = if access != Access::Draw {
            self.targets.read
        } else {
            self.targets.draw
        };
        if name == 0 {
            if matches!(access, Access::ReadStencil | Access::ReadPacked) {
                return self.error(INVALID_OPERATION);
            }
            if access == Access::ReadColor && self.state.read == 0 {
                return self.error(INVALID_OPERATION);
            }
            // Device planes return to the CPU before anyone observes them.
            match access {
                Access::Draw => window.device_demote(),
                Access::ReadDepth => window.device_read([false, true]),
                _ => window.device_read([true, false]),
            }
            return op(self, window);
        }
        let f = self.targets.frames.iter().find(|f| f.name == name).unwrap();
        if self.status(f) != COMPLETE {
            return self.error(INVALID_FRAMEBUFFER_OPERATION);
        }
        if access == Access::ReadColor && self.state.read == 0 {
            return self.error(INVALID_OPERATION);
        }
        if matches!(access, Access::ReadDepth | Access::ReadPacked) && f.depth == Attachment::Empty
            || matches!(access, Access::ReadStencil | Access::ReadPacked)
                && f.stencil == Attachment::Empty
        {
            return self.error(INVALID_OPERATION);
        }
        let modes = if access == Access::Draw {
            self.state.draw
        } else {
            outputs(self.state.read)
        };
        let (colors, depth) = (modes.map(|mode| f.color(mode)), f.depth);
        let size =
            f.images()
                .filter(|&a| a != Attachment::Empty)
                .fold([usize::MAX; 2], |current, a| {
                    let [w, h] = self.image_size(a);
                    [current[0].min(w), current[1].min(h)]
                });
        self.with_images(colors, depth, f.stencil, size, |c, s| {
            if access == Access::Draw {
                s.with_window_coverage(window, |target| op(c, target));
            } else {
                op(c, s);
            }
        });
    }

    pub(super) fn with_images(
        &mut self,
        mut colors: [Attachment; COLORS],
        depth: Attachment,
        stencil: Attachment,
        size: [usize; 2],
        op: impl FnOnce(&mut Context, &mut Surface),
    ) {
        // A single image can be attached at multiple points. Such writes
        // have undefined results, but ownership must move exactly once.
        for i in 1..COLORS {
            if colors[..i].contains(&colors[i]) {
                colors[i] = Attachment::Empty;
            }
        }
        let mut target = Surface::attachment(
            size,
            colors.map(|a| {
                (
                    self.image_size(a),
                    self.bits(a, 0x8215) != 0,
                    self.flags & crate::state::FRAMEBUFFER_SRGB != 0 && self.srgb_attachment(a),
                )
            }),
            self.image_size(depth),
            self.bits(depth, 0x8216),
            self.image_size(stencil)[0],
        );
        let swap = |c: &mut Context, s: &mut Surface| {
            for (i, &color) in colors.iter().enumerate() {
                if let Some(pixels) = c.color_storage(color) {
                    s.swap_color(i, pixels);
                }
            }
            if let Attachment::Renderbuffer(i) = stencil {
                s.swap_stencil(&mut c.targets.buffers[i].stencil);
            }
            match depth {
                Attachment::Texture { serial, level, .. } => {
                    let image = c.textures.attached_mut(serial, level).unwrap();
                    s.swap_depth(&mut image.depth);
                }
                Attachment::Renderbuffer(i) => s.swap_depth(&mut c.targets.buffers[i].depth),
                Attachment::Empty => {}
            }
        };
        swap(self, &mut target);
        op(self, &mut target);
        swap(self, &mut target);
    }
    pub fn read_stencil(
        &mut self,
        window: &mut Surface,
        packed: bool,
        read: impl FnOnce(&Surface),
    ) {
        if self.outside() {
            let access = if packed {
                Access::ReadPacked
            } else {
                Access::ReadStencil
            };
            self.with_target(window, access, |_, s| read(s))
        }
    }

    pub fn read_depth(&mut self, window: &mut Surface, read: impl FnOnce(&Surface)) {
        if self.outside() {
            self.with_target(window, Access::ReadDepth, |_, s| read(s))
        }
    }

    /// The callback can read color through Surface::rgba. Packed DIB pixels
    /// are available only on the window drawable.
    pub fn read_surface(&mut self, window: &mut Surface, read: impl FnOnce(&Surface)) {
        if self.outside() {
            self.with_target(window, Access::ReadColor, |_, s| read(s))
        }
    }
}
