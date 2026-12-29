//! Framebuffer objects. Names belong to a context, while
//! image references survive deletion and reuse in inactive containers.
use super::{
    Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY, Surface,
    texture::MAX_SIZE,
};
use alloc::vec::Vec;

mod blit;
mod storage;
#[cfg(test)]
mod tests;
use storage::Renderbuffer;
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Access {
    Draw,
    ReadColor,
    ReadDepth,
    ReadStencil,
    ReadPacked,
}

const FB: u32 = 0x8d40;
const RB: u32 = 0x8d41;
const READ: u32 = 0x8ca8;
const DRAW: u32 = 0x8ca9;
const COLOR: u32 = 0x8ce0;
pub const COLORS: usize = 8;
pub(crate) const MAX_SAMPLES: i32 = 4;

// A positive request specifies the minimum number of samples. Use the
// same supported counts for texture and renderbuffer attachments.
pub(crate) fn storage_samples(request: i32) -> usize {
    match request {
        0 => 0,
        1 | 2 => 2,
        _ => 4,
    }
}
pub(super) fn color_point(value: u32) -> bool {
    value.wrapping_sub(COLOR) < COLORS as u32
}
const DEPTH: u32 = 0x8d00;
const STENCIL: u32 = 0x8d20;
const DEPTH_STENCIL: u32 = 0x821a;
const COMPLETE: u32 = 0x8cd5;
const INCOMPLETE: u32 = 0x8cd6;
const INVALID_FRAMEBUFFER_OPERATION: u32 = 0x506;

#[derive(Clone, Copy, Default, PartialEq)]
enum Attachment {
    #[default]
    Empty,
    Texture {
        name: u32,
        serial: u64,
        level: usize,
    },
    Renderbuffer(usize),
}

pub(super) fn outputs<T: Default + Copy>(first: T) -> [T; COLORS] {
    let mut list = [T::default(); COLORS];
    list[0] = first;
    list
}

struct Frame {
    name: u32,
    bound: bool,
    draw: [u32; COLORS],
    read: u32,
    colors: [Attachment; COLORS],
    depth: Attachment,
    stencil: Attachment,
}

impl Frame {
    fn new(name: u32) -> Self {
        let mode = if name == 0 { 0x405 } else { COLOR };
        Self {
            name,
            bound: false,
            draw: outputs(mode),
            read: mode,
            colors: [Attachment::Empty; COLORS],
            depth: Attachment::Empty,
            stencil: Attachment::Empty,
        }
    }
    fn color(&self, mode: u32) -> Attachment {
        self.colors
            .get(mode.wrapping_sub(COLOR) as usize)
            .copied()
            .unwrap_or_default()
    }

    fn images(&self) -> impl Iterator<Item = Attachment> + '_ {
        self.colors
            .iter()
            .copied()
            .chain([self.depth, self.stencil])
    }

    fn attachment(&mut self, point: u32) -> Result<&mut Attachment, u32> {
        match point {
            p if color_point(p) => Ok(&mut self.colors[(p - COLOR) as usize]),
            DEPTH => Ok(&mut self.depth),
            STENCIL => Ok(&mut self.stencil),
            0x8ce1..=0x8cff => Err(INVALID_OPERATION),
            _ => Err(INVALID_ENUM),
        }
    }
}

pub(super) struct Targets {
    pub draw: u32,
    pub read: u32,
    window: Frame,
    frames: Vec<Frame>,
    buffers: Vec<Renderbuffer>,
    renderbuffer: Option<usize>,
}
impl Default for Targets {
    fn default() -> Self {
        Self {
            draw: 0,
            read: 0,
            window: Frame::new(0),
            frames: Vec::new(),
            buffers: Vec::new(),
            renderbuffer: None,
        }
    }
}

impl Targets {
    pub(super) fn shareable_empty(&self) -> bool {
        self.buffers.iter().all(|b| b.name == 0)
    }

    fn frame(&mut self, name: u32) -> &mut Frame {
        if name == 0 {
            return &mut self.window;
        }
        // Binding validates the name and deletion restores zero first.
        self.frames.iter_mut().find(|f| f.name == name).unwrap()
    }
    fn binding(&self, target: u32) -> Result<u32, u32> {
        match target {
            READ => Ok(self.read),
            DRAW | FB => Ok(self.draw),
            _ => Err(INVALID_ENUM),
        }
    }
    fn named(&mut self, target: u32) -> Result<&mut Frame, u32> {
        let name = self.binding(target)?;
        if name == 0 {
            return Err(INVALID_OPERATION);
        }
        Ok(self.frame(name))
    }
    fn buffer_index(&self, name: u32) -> Option<usize> {
        self.buffers
            .iter()
            .position(|b| b.name == name && !b.deleted && name != 0)
    }
    pub(super) fn buffer_name(&self) -> u32 {
        self.renderbuffer.map_or(0, |i| self.buffers[i].name)
    }
}

impl Context {
    fn fb_op<T: Default>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, u32>) -> T {
        if !self.outside() {
            return T::default();
        }
        match f(self) {
            Ok(value) => value,
            Err(e) => {
                self.error(e);
                T::default()
            }
        }
    }
    pub fn gen_framebuffers(&mut self, count: i32, mut emit: impl FnMut(usize, u32)) {
        self.fb_op(|c| {
            let count = usize::try_from(count).map_err(|_| INVALID_VALUE)?;
            let frames = &mut c.targets.frames;
            frames.try_reserve(count).map_err(|_| OUT_OF_MEMORY)?;
            let mut name = 0u32;
            for i in 0..count {
                loop {
                    name = name.checked_add(1).ok_or(OUT_OF_MEMORY)?;
                    if !frames.iter().any(|f| f.name == name) {
                        break;
                    }
                }
                frames.push(Frame::new(name));
                emit(i, name);
            }
            Ok(())
        })
    }

    pub fn is_framebuffer(&mut self, name: u32) -> bool {
        self.outside()
            && self
                .targets
                .frames
                .iter()
                .any(|f| f.name == name && f.bound)
    }
    fn select_frame(&mut self, target: u32, name: u32) -> Result<(), u32> {
        self.targets.binding(target)?;
        if name != 0 {
            self.targets
                .frames
                .iter_mut()
                .find(|f| f.name == name)
                .ok_or(INVALID_OPERATION)?
                .bound = true;
        }
        if target != READ {
            let old = self.targets.draw;
            self.targets.frame(old).draw = self.state.draw;
            self.targets.draw = name;
            self.state.draw = self.targets.frame(name).draw;
        }
        if target != DRAW {
            let old = self.targets.read;
            self.targets.frame(old).read = self.state.read;
            self.targets.read = name;
            self.state.read = self.targets.frame(name).read;
        }
        Ok(())
    }
    pub fn bind_framebuffer(&mut self, target: u32, name: u32) {
        self.fb_op(|c| c.select_frame(target, name))
    }
    pub fn delete_framebuffers(&mut self, count: i32, mut get: impl FnMut(usize) -> u32) {
        self.fb_op(|c| {
            for i in 0..usize::try_from(count).map_err(|_| INVALID_VALUE)? {
                let name = get(i);
                let Some(j) = c.targets.frames.iter().position(|f| f.name == name) else {
                    continue;
                };
                if c.targets.draw == name {
                    c.select_frame(DRAW, 0)?;
                }
                if c.targets.read == name {
                    c.select_frame(READ, 0)?;
                }
                let f = c.targets.frames.swap_remove(j);
                for a in f.images() {
                    c.release_attachment(a);
                }
            }
            Ok(())
        })
    }
    // Framebuffer names and attachments are local. Only the attached
    // storage and the renderbuffer namespace move with the group.
    pub(super) fn park_attachments(&mut self, add: bool) {
        let t = &mut self.targets;
        for a in t
            .frames
            .iter()
            .flat_map(Frame::images)
            .chain(t.renderbuffer.map(Attachment::Renderbuffer))
        {
            match a {
                Attachment::Empty => (),
                Attachment::Renderbuffer(i) => {
                    let n = &mut t.buffers[i].parked;
                    if add { *n += 1 } else { *n -= 1 }
                }
                Attachment::Texture { serial, .. } => self.textures.park_attachment(serial, add),
            }
        }
    }

    pub(super) fn transfer_renderbuffers(&mut self, to: &mut Self, retiring: bool) {
        core::mem::swap(&mut self.targets.buffers, &mut to.targets.buffers);
        if retiring {
            for i in 0..to.targets.buffers.len() {
                to.release_attachment(Attachment::Renderbuffer(i));
            }
        }
    }

    fn release_attachment(&mut self, old: Attachment) {
        match old {
            Attachment::Empty => (),
            Attachment::Texture { serial, .. } => self.release_texture(serial),
            Attachment::Renderbuffer(i) => {
                if self.targets.buffers[i].deleted
                    && self.targets.buffers[i].parked == 0
                    && self.targets.renderbuffer != Some(i)
                    && !self
                        .targets
                        .frames
                        .iter()
                        .any(|f| f.images().any(|a| a == old))
                {
                    self.targets.buffers[i] = Renderbuffer::default();
                }
            }
        }
    }
    pub(super) fn release_texture(&mut self, serial: u64) {
        if !self.targets.frames.iter().any(|f| {
            f.images()
                .any(|a| matches!(a,Attachment::Texture{serial:s,..} if s==serial))
        }) {
            self.textures.release_deleted(serial, &mut self.buffers);
        }
    }
    pub(super) fn detach_texture(&mut self, serial: u64) {
        self.detach_bound(|a| matches!(a,Attachment::Texture{serial:s,..} if s==serial));
        self.release_texture(serial);
    }
    fn detach_bound(&mut self, matches: impl Fn(Attachment) -> bool) {
        for f in &mut self.targets.frames {
            if f.name == self.targets.draw || f.name == self.targets.read {
                for a in f.colors.iter_mut().chain([&mut f.depth, &mut f.stencil]) {
                    if matches(*a) {
                        *a = Attachment::Empty;
                    }
                }
            }
        }
    }

    fn attach(&mut self, target: u32, point: u32, image: Attachment) -> Result<(), u32> {
        let f = self.targets.named(target)?;
        if point == DEPTH_STENCIL {
            // Replace both references before retiring either old image.
            let old = [f.depth, f.stencil];
            f.depth = image;
            f.stencil = image;
            self.release_attachment(old[0]);
            if old[0] != old[1] {
                self.release_attachment(old[1]);
            }
        } else {
            let old = core::mem::replace(f.attachment(point)?, image);
            self.release_attachment(old);
        }
        Ok(())
    }

    pub fn framebuffer_texture_1d(
        &mut self,
        target: u32,
        point: u32,
        kind: u32,
        name: u32,
        level: i32,
    ) {
        self.framebuffer_texture(target, point, kind, name, level, true);
    }

    pub fn framebuffer_texture_2d(
        &mut self,
        target: u32,
        point: u32,
        kind: u32,
        name: u32,
        level: i32,
    ) {
        self.framebuffer_texture(target, point, kind, name, level, false);
    }

    fn framebuffer_texture(
        &mut self,
        target: u32,
        point: u32,
        kind: u32,
        name: u32,
        level: i32,
        line: bool,
    ) {
        self.fb_op(|c| {
            let image = if name == 0 {
                Attachment::Empty
            } else {
                use crate::texture::{
                    TEXTURE_1D, TEXTURE_2D, TEXTURE_2D_MULTISAMPLE, TEXTURE_RECTANGLE,
                };
                if !matches!(
                    (line, kind),
                    (true, TEXTURE_1D)
                        | (
                            false,
                            TEXTURE_2D | TEXTURE_RECTANGLE | TEXTURE_2D_MULTISAMPLE
                        )
                ) {
                    return Err(INVALID_ENUM);
                }
                if level < 0
                    || level > MAX_SIZE.ilog2() as i32
                    || matches!(kind, TEXTURE_2D_MULTISAMPLE | TEXTURE_RECTANGLE) && level != 0
                {
                    return Err(INVALID_VALUE);
                }
                let serial = c.textures.serial(name, kind).ok_or(INVALID_OPERATION)?;
                Attachment::Texture {
                    name,
                    serial,
                    level: level as usize,
                }
            };
            c.attach(target, point, image)
        })
    }

    pub fn framebuffer_renderbuffer(&mut self, target: u32, point: u32, kind: u32, name: u32) {
        self.fb_op(|c| {
            let image = if name == 0 {
                Attachment::Empty
            } else {
                if kind != RB {
                    return Err(INVALID_ENUM);
                }
                let i = c
                    .targets
                    .buffer_index(name)
                    .filter(|&i| c.targets.buffers[i].bound)
                    .ok_or(INVALID_OPERATION)?;
                Attachment::Renderbuffer(i)
            };
            c.attach(target, point, image)
        })
    }

    pub fn attachment_parameter(&mut self, target: u32, point: u32, pname: u32) -> Option<i32> {
        self.fb_op(|c| {
            let f = c.targets.named(target)?;
            let a = if point == DEPTH_STENCIL {
                if f.depth != f.stencil || pname == 0x8211 {
                    return Err(INVALID_OPERATION);
                }
                f.depth
            } else {
                *f.attachment(point)?
            };
            let v = match (a, pname) {
                (Attachment::Empty, 0x8cd0 | 0x8cd1) => 0,
                (Attachment::Empty, _) => return Err(INVALID_OPERATION),
                (Attachment::Texture { .. }, 0x8cd0) => 0x1702,
                (Attachment::Texture { name, .. }, 0x8cd1) => name,
                (Attachment::Texture { level, .. }, 0x8cd2) => level as u32,
                (Attachment::Texture { .. }, 0x8cd3 | 0x8cd4) => 0,
                (Attachment::Renderbuffer(_), 0x8cd0) => RB,
                (Attachment::Renderbuffer(i), 0x8cd1) => c.targets.buffers[i].name,
                (Attachment::Renderbuffer(_), 0x8cd2..=0x8cd4) => return Err(INVALID_ENUM),
                (_, 0x8210) => {
                    if c.srgb_attachment(a) {
                        0x8c40
                    } else {
                        0x2601
                    }
                }
                (_, 0x8211) => {
                    // A packed image has distinct depth and stencil types.
                    // Querying both at once was rejected above.
                    if point == STENCIL && c.bits(a, 0x8217) != 0 {
                        0x1405
                    } else if matches!(c.depth_format(a), 0x8cac | 0x8cad) {
                        0x1406
                    } else {
                        0x8c17
                    }
                }
                (_, 0x8212..=0x8217) => c.bits(a, pname),
                _ => return Err(INVALID_ENUM),
            };
            Ok(Some(v as i32))
        })
    }
}
