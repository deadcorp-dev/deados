//! Fixed-function and programmable software OpenGL subsets. Contexts own
//! bindings and GL state. Share groups own named resources and display
//! lists. Drawables own color and depth across context switches.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
mod arrays;
pub use arrays::{BufferTarget, ComputeGrid, DrawParameters, VertexInput};
mod block;
pub mod rgtc;
pub use block::BlockFormat;
mod coverage;
mod display_list;
mod frame;
pub mod stream;
pub use frame::{FrameApi, FrameStats, Present, flush_device, frame_stats};
/// The process-wide frame stream, for providers that rasterize outside
/// a softgl drawable.
pub mod frames {
    pub use crate::frame::{
        DeviceTexture, FrameSampler, StateWords, TRIANGLE, Triangle, TriangleBatch, clear, count,
        create_texture, discard, draw_d24_clear, install, record, record_directional,
        record_triangles, sampler_filter, sampler_lod,
    };
}
mod framebuffer;
pub use framebuffer::COLORS as DRAW_BUFFERS;
mod bitmap;
mod pixel;
mod rectangle;
pub use pixel::PixelRows;
mod query;
mod shader;
mod sync;
pub use shader::{Programs, mip_lod};
mod legacy;
mod lighting;
pub use lighting::{LegacyParameter, SpotCone};
mod math;
mod simd;
pub mod srgb;
mod state;
mod texture;
pub use state::Fixed;
use state::{DITHER, State};
pub use texture::samplers::SamplerValue;
use texture::{FIXED_UNITS, Textures};
pub use texture::{Texture, TextureRead};
mod raster;
pub use coverage::{
    Coverage, CoverageSource, MipFilter, PixelColors, PixelExpr, PixelOp, SampleTiles, Shaded,
    WordStages,
};
use math::{ID, Matrix, mul, transform, unit};
pub use raster::Surface;
/// Exclusive vertex end and the full set of directional lighting rows.
/// The transport can omit unused trailing pairs for single-light batches.
pub type LitGroup = [u32; deados_abi::graphics::TRIANGLE_MULTI_WORDS];
use raster::Vertex;

/// A synchronous draw borrows the complete sampled levels and a parallel UV stream.
pub struct ListTexture<'a> {
    cache: &'a texture::images::Cache,
    serial: u64,
    pub size: [usize; 2],
    pub levels: [&'a [[u8; 4]]; 9],
    pub coords: &'a [[u32; 2]],
    pub linear: bool,
    pub mag_linear: bool,
    /// None for level zero, Some(false) for nearest mip, Some(true) for trilinear.
    pub mip_linear: Option<bool>,
    pub clamp: [bool; 2],
}

const INVALID_ENUM: u32 = 0x500;
const INVALID_VALUE: u32 = 0x501;
const INVALID_OPERATION: u32 = 0x502;
const OUT_OF_MEMORY: u32 = 0x505;
const CULL: u32 = 1;
const DEPTH: u32 = 2;
const LIGHTING: u32 = 4;
const NORMALIZE: u32 = 16;

#[derive(Clone, Copy)]
pub enum Command {
    Fixed(Fixed),
    Position([f32; 4]),
    RasterPos([f32; 4]),
    WindowPos([f32; 4]),
    Image(usize),
    CopyPixels([i32; 4], u32),
    CopyTexImage1D(u32, i32, u32, [i32; 3], i32),
    CopyTexSubImage1D(u32, i32, i32, [i32; 3]),
    CopyTexImage(u32, i32, u32, [i32; 4], i32),
    CopyTexSubImage(u32, i32, [i32; 2], [i32; 4]),
    PixelZoom([f32; 2]),
    Rect([f32; 4]),
    Attribute(u32, [f32; 4]),
    IntegerAttribute(u32, [u32; 4], bool),
    Tex([f32; 4]),
    MultiTex(u32, [f32; 4]),
    ActiveTexture(u32),
    Rgba([f32; 4]),
    Matrix([f32; 16]),
    MultMatrix([f32; 16]),
    Ortho([f64; 6]),
    Clear(u32),
    ClearBuffer(u32, i32, [f32; 4]),
    ClearStencilBuffer(Option<f32>, i32),
    ClearColor([f32; 3]),
    ClearRgba([f32; 4]),
    Viewport([i32; 4]),
    Enable(u32, bool),
    RestartIndex(u32),
    Light(u32, u32, [f32; 4]),
    LightModel(u32, [f32; 4]),
    ColorMaterial(u32, u32),
    TexGen(u32, u32, u32),
    Fog(u32, [f32; 4]),
    Material(u32, u32, [f32; 4]),
    Shade(u32),
    Color([f32; 3]),
    Normal([f32; 3]),
    Begin(u32),
    BeginConditionalRender(u32, u32),
    EndConditionalRender,
    Vertex([f32; 3]),
    End,
    Mode(u32),
    Identity,
    Frustum([f64; 6]),
    Push,
    Pop,
    Rotate(f32, [f32; 3]),
    Translate([f32; 3]),
    Call(u32),
    ListBase(u32),
    // Recorded CallLists ranges address only the containing list.
    CallLists { start: usize, end: usize },
    ListError(u32),
}

#[derive(Default)]
struct List {
    id: u32,
    code: Vec<Command>,
    offsets: Vec<u32>,
    images: Vec<rectangle::Image>,
    execute: bool,
    plan: Option<display_list::Plan>,
    inside: bool,
    failed: bool,
}

pub struct Context {
    window_stencil: bool,
    error: u32,
    buffers: arrays::Buffers,
    // Current values are independent of VAOs. Pure integer attributes
    // use raw register bits, interpreted by the shader's declared type.
    generic: [[f32; 4]; 16],
    queries: query::Queries,
    fences: Vec<(usize, Option<stream::Fence>)>,
    textures: Textures,
    targets: framebuffer::Targets,
    pub programs: Programs,
    state: State,
    pack: pixel::Store,
    unpack: pixel::Store,
    raster: bitmap::RasterPosition,
    zoom: [f32; 2],
    texcoord: [[f32; 4]; FIXED_UNITS],
    client_unit: usize,
    alpha: f32,
    odd: bool,
    first: Vertex,
    viewport: [i32; 4],
    flags: u32,
    restart_index: u32,
    clear: [f32; 4],
    legacy: legacy::Legacy,
    lighting: lighting::Lighting,
    directional: Option<lighting::Directional>,
    color: [f32; 3],
    normal: [f32; 3],
    flat: bool,
    matrices: [Matrix; 2 + FIXED_UNITS],
    stacks: [Vec<Matrix>; 2 + FIXED_UNITS],
    mode: usize,
    primitive: u32,
    vertices: [Vertex; 4],
    used: usize,
    lists: Vec<List>,
    list_base: u32,
    next: u32,
    recording: Option<List>,
}

impl Context {
    pub fn new(w: usize, h: usize) -> Self {
        Self::window(w, h, false)
    }

    pub fn window(w: usize, h: usize, stencil: bool) -> Self {
        Self {
            window_stencil: stencil,
            error: 0,
            viewport: [0, 0, w as i32, h as i32],
            flags: DITHER | state::MULTISAMPLE,
            restart_index: 0,
            state: State::new(w, h),
            textures: Default::default(),
            targets: Default::default(),
            buffers: Default::default(),
            generic: [[0., 0., 0., 1.]; 16],
            queries: Default::default(),
            fences: Vec::new(),
            programs: Default::default(),
            pack: Default::default(),
            unpack: Default::default(),
            raster: Default::default(),
            zoom: [1.; 2],
            texcoord: [[0., 0., 0., 1.]; FIXED_UNITS],
            client_unit: 0,
            alpha: 1.,
            odd: false,
            first: Vertex::default(),
            clear: [0.; 4],
            legacy: Default::default(),
            lighting: Default::default(),
            directional: None,
            color: [1.; 3],
            normal: [0., 0., 1.],
            flat: false,
            matrices: [ID; 2 + FIXED_UNITS],
            stacks: Default::default(),
            mode: 0,
            primitive: 0,
            vertices: [Vertex::default(); 4],
            used: 0,
            lists: Vec::new(),
            list_base: 0,
            next: 1,
            recording: None,
        }
    }

    pub fn compatible(&self, surface: &Surface) -> bool {
        self.window_stencil == surface.window_stencil()
    }

    /// On the first successful make-current the context may already be
    /// holding resources for another member of its share group.
    pub fn initial_dimensions(&mut self, width: usize, height: usize) {
        self.viewport = [0, 0, width as i32, height as i32];
        self.state.scissor = self.viewport;
    }

    /// Check an independent destination before a legacy wglShareLists.
    pub fn can_join_group(&self) -> bool {
        self.primitive == 0
            && self.recording.is_none()
            && self.lists.is_empty()
            && self.fences.is_empty()
            && self.buffers.shareable_empty()
            && self.targets.shareable_empty()
            && self.programs.shareable_empty()
            && self.textures.shareable_empty()
    }

    /// Hand off the group's object tables without copying data, moving
    /// mapped stores, allocating, or keeping aliases into another context.
    ///
    /// # Safety
    /// The caller must serialize the group, resolve context-dependent work,
    /// and supply a destination which passed can_join_group() while
    /// independent, or one parked from these same tables.
    /// After transfer, only local error state is accessible in the source
    /// until it receives the tables again. A retiring source must be dropped.
    pub unsafe fn transfer_shared(&mut self, to: &mut Self, retiring: bool) {
        if !retiring {
            self.park_attachments(true);
        } else {
            self.release_feedback_programs();
            self.release_default_buffer_view();
        }
        core::mem::swap(&mut self.lists, &mut to.lists);
        core::mem::swap(&mut self.next, &mut to.next);
        core::mem::swap(&mut self.fences, &mut to.fences);
        self.buffers.transfer(&mut to.buffers, retiring);
        self.programs.transfer(&mut to.programs, retiring);
        self.textures.transfer(&mut to.textures, retiring);
        self.transfer_renderbuffers(to, retiring);
        to.park_attachments(false);
        if retiring {
            to.collect_textures();
        }
    }

    pub fn error(&mut self, code: u32) {
        if self.error == 0 {
            let transfer = self.textures.copy_error.take();
            self.error = if transfer == 0 { code } else { transfer };
        }
    }
    pub fn take_error(&mut self) -> u32 {
        let transfer = self.textures.copy_error.take();
        if self.error != 0 {
            core::mem::take(&mut self.error)
        } else {
            transfer
        }
    }
    pub fn gen_lists(&mut self, count: i32) -> u32 {
        if self.primitive != 0 {
            self.error(INVALID_OPERATION);
            return 0;
        }
        if count <= 0 {
            if count < 0 {
                self.error(INVALID_VALUE)
            }
            return 0;
        }
        let mut start = self.next;
        loop {
            let Some(end) = start.checked_add(count as u32) else {
                self.error(OUT_OF_MEMORY);
                return 0;
            };
            if let Some(list) = self
                .lists
                .iter()
                .find(|list| (start..end).contains(&list.id))
            {
                start = list.id + 1;
            } else {
                if self.lists.try_reserve(count as usize).is_err() {
                    self.error(OUT_OF_MEMORY);
                    return 0;
                }
                self.lists.extend((start..end).map(|id| List {
                    id,
                    ..Default::default()
                }));
                self.next = end;
                return start;
            }
        }
    }
    pub fn is_list(&mut self, id: u32) -> bool {
        self.outside() && self.lists.iter().any(|l| l.id == id)
    }
    pub fn new_list(&mut self, id: u32, mode: u32) {
        if self.primitive != 0 || self.recording.is_some() {
            self.error(INVALID_OPERATION)
        } else if id == 0 {
            self.error(INVALID_VALUE)
        } else if !matches!(mode, 0x1300 | 0x1301) {
            self.error(INVALID_ENUM)
        } else {
            self.recording = Some(List {
                id,
                execute: mode == 0x1301,
                ..List::default()
            })
        }
    }
    pub fn end_list(&mut self) {
        if self.recording.as_ref().is_none_or(|r| r.inside) {
            self.error(INVALID_OPERATION);
            return;
        }
        let Some(mut list) = self.recording.take() else {
            return;
        };
        if list.failed {
            return;
        }
        list.plan = display_list::Plan::compile(&list.code);
        if let Some(slot) = self.lists.iter_mut().find(|l| l.id == list.id) {
            *slot = list
        } else if self.lists.try_reserve(1).is_ok() {
            self.lists.push(list)
        } else {
            self.error(OUT_OF_MEMORY)
        }
    }
    pub fn delete_lists(&mut self, id: u32, count: i32) {
        if self.primitive != 0 {
            self.error(INVALID_OPERATION)
        } else if count < 0 {
            self.error(INVALID_VALUE)
        } else {
            self.lists.retain(|l| l.id.wrapping_sub(id) >= count as u32)
        }
    }

    /// WGL keeps the drawable and context paired until resolution or
    /// detachment of an independent swap.
    /// A successful swap saves its sampler for replay. Apply later binding
    /// and filtering commands immediately so queries and errors stay ordered.
    pub fn submit_grouped(&mut self, s: &mut Surface, cmd: Command) -> bool {
        use Command::*;
        if self.recording.is_none() {
            match cmd {
                Enable(0xde1, _)
                | Fixed(crate::Fixed::Bind(0xde1, _))
                | Fixed(crate::Fixed::Parameter(0xde1, 0x2800..=0x2803, _))
                    if self.primitive == 0 && s.presented_lists() =>
                {
                    self.dispatch(s, cmd, 0);
                    return true;
                }
                Begin(4..=9)
                    if self.textures.fixed_mask() == 1 && s.begin_list_batch(self, &[], None) =>
                {
                    self.dispatch(s, cmd, 0);
                    return true;
                }
                Tex(_) | MultiTex(..) | Vertex(_) | Position(_) | Normal(_) | Color(_)
                | Rgba(_) | End
                    if self.primitive != 0 && s.list_pending() =>
                {
                    self.dispatch(s, cmd, 0);
                    s.split_full_batch(self);
                    return true;
                }
                Call(id) => {
                    self.call_list(s, id, 0, true);
                    return s.list_pending();
                }
                Push | Pop | Rotate(..) | Translate(_) | ListBase(_) if s.list_pending() => {
                    self.dispatch(s, cmd, 0);
                    return true;
                }
                _ => {}
            }
        }
        self.submit(s, cmd);
        false
    }

    pub fn submit(&mut self, s: &mut Surface, cmd: Command) {
        if s.list_pending() {
            s.discard_if_overwritten(self, cmd);
            s.finish_list_batch(self);
        }
        if let Some(list) = &mut self.recording {
            // Track Begin/End even after a failed allocation so EndList
            // can discard the new definition and retain its predecessor.
            let execute = list.execute;
            match cmd {
                Command::Begin(_) if !list.inside => list.inside = true,
                Command::End if list.inside => list.inside = false,
                Command::Rect(_)
                | Command::CopyTexImage1D(..)
                | Command::CopyTexSubImage1D(..)
                | Command::CopyTexImage(..)
                | Command::CopyTexSubImage(..)
                    if list.inside =>
                {
                    return self.error(INVALID_OPERATION);
                }
                Command::Begin(_) | Command::End => return self.error(INVALID_OPERATION),
                _ => {}
            }
            if !list.failed {
                if list.code.try_reserve(1).is_err() {
                    list.failed = true;
                    self.error(OUT_OF_MEMORY);
                } else {
                    list.code.push(cmd);
                }
            }
            if !execute {
                return;
            }
        }
        self.dispatch(s, cmd, 0)
    }

    fn dispatch(&mut self, s: &mut Surface, cmd: Command, depth: u8) {
        // A display list can change draw buffers between primitives. Resolve
        // storage for each rendering command using the selectors at replay.
        if self.targets.draw != 0
            && !s.offscreen()
            && matches!(
                cmd,
                Command::Clear(_)
                    | Command::ClearBuffer(..)
                    | Command::ClearStencilBuffer(..)
                    | Command::Begin(_)
                    | Command::End
                    | Command::Position(_)
                    | Command::Rect(_)
                    | Command::Vertex(_)
                    | Command::Attribute(0, _)
                    | Command::IntegerAttribute(0, ..)
            )
        {
            self.with_target(s, framebuffer::Access::Draw, |c, target| {
                c.run(target, cmd, depth)
            });
        } else {
            self.run(s, cmd, depth)
        }
    }

    fn call_list(&mut self, s: &mut Surface, id: u32, depth: u8, defer: bool) {
        if id == 0 {
            return self.error(INVALID_VALUE);
        }
        if depth >= display_list::MAX_NESTING {
            return self.error(0x503);
        }
        let Some(i) = self.lists.iter().position(|l| l.id == id) else {
            return;
        };
        let list = &self.lists[i];
        let batch = s.begin_list_batch(self, &list.code, list.plan);
        if batch && s.reused_list() {
            list.plan.unwrap().apply(self);
            if !defer {
                s.finish_list_batch(self);
            }
            return;
        }
        if !batch {
            s.finish_list_batch(self);
        }
        for j in 0..self.lists[i].code.len() {
            let cmd = self.lists[i].code[j];
            if let Command::Image(index) = cmd {
                self.replay_image(s, i, index);
                continue;
            }
            if let Command::CallLists { start, end } = cmd {
                // A nested list may change the base. Snapshot it once per
                // command and resolve names against the current definitions.
                let base = self.list_base;
                if end > self.lists[i].offsets.len() {
                    return self.error(INVALID_OPERATION);
                }
                for k in start..end {
                    let offset = self.lists[i].offsets[k];
                    self.call_relative(s, base, offset, depth + 1);
                }
                s.finish_list_batch(self);
                continue;
            }
            self.dispatch(s, cmd, depth + 1);
            if batch {
                s.split_full_batch(self);
            }
        }
        if batch && !defer {
            s.finish_list_batch(self);
        }
    }

    fn run(&mut self, s: &mut Surface, cmd: Command, depth: u8) {
        use Command::*;
        let m = if self.mode == 2 {
            2 + self.textures.unit
        } else {
            self.mode
        };
        match cmd {
            Call(id) => self.call_list(s, id, depth, false),
            ListError(code) => self.error(code),
            Normal(n) => self.normal = n,
            Color(c) => {
                self.color = c;
                self.alpha = 1.;
                self.track_material();
            }
            Rgba([r, g, b, a]) => {
                self.color = [r, g, b];
                self.alpha = a;
                self.track_material();
            }
            Tex(v) => self.texcoord[0] = v,
            MultiTex(unit, v) => {
                // Out-of-range MultiTexCoord selectors have undefined behavior.
                if let Some(coord) = self.texcoord.get_mut(unit.wrapping_sub(0x84c0) as usize) {
                    *coord = v;
                }
            }
            Material(face, name, p) => self.set_material(face, name, p),
            Vertex([x, y, z]) if self.primitive != 0 => self.vertex(s, [x, y, z, 1.]),
            Position(p) | Attribute(0, p) if self.primitive != 0 => self.vertex(s, p),
            IntegerAttribute(0, words, signed) if self.primitive != 0 => {
                let position = if self.programs.active().is_some() {
                    words.map(f32::from_bits)
                } else if signed {
                    words.map(|v| v as i32 as f32)
                } else {
                    words.map(|v| v as f32)
                };
                self.vertex(s, position)
            }
            Attribute(0, _) | IntegerAttribute(0, ..) => self.error(INVALID_OPERATION),
            IntegerAttribute(index, words, _) => match self.generic.get_mut(index as usize) {
                Some(dst) => *dst = words.map(f32::from_bits),
                None => self.error(INVALID_VALUE),
            },
            Attribute(index, value) => match self.generic.get_mut(index as usize) {
                Some(dst) => *dst = value,
                None => self.error(INVALID_VALUE),
            },
            End if self.primitive != 0 => {
                if self.primitive == 2
                    && self.used == 1
                    && self.odd
                    && self.rasterize_primitive(&[0, 3])
                {
                    s.segment(self, self.vertices[0], self.first)
                }
                self.primitive = 0;
                self.directional = None;
                self.used = 0
            }
            _ if self.primitive != 0 => self.error(INVALID_OPERATION),
            BeginConditionalRender(id, mode) => {
                if let Err(e) = self.queries.begin_conditional(id, mode) {
                    self.error(e)
                }
            }
            EndConditionalRender => {
                if let Err(e) = self.queries.end_conditional() {
                    self.error(e)
                }
            }
            Rect([x1, y1, x2, y2]) => {
                // Keep Rect atomic in display lists. Replaying a list
                // inside Begin must not append to or end the outer primitive.
                self.run(s, Begin(7), depth);
                if self.primitive != 0 {
                    for [x, y] in [[x1, y1], [x2, y1], [x2, y2], [x1, y2]] {
                        self.vertex(s, [x, y, 0., 1.]);
                    }
                    self.run(s, End, depth);
                }
            }
            Begin(mode @ 0..=9) => {
                if !self.feedback_draw(mode) {
                    return self.error(INVALID_OPERATION);
                }
                if let Some(exe) = self.programs.active()
                    && (!exe.valid()
                        || !self.queries.discard_render()
                            && exe.load_blocks(&self.buffers).is_none())
                {
                    return self.error(INVALID_OPERATION);
                }
                self.primitive = if mode == 0 { 10 } else { mode };
                if mode >= 4 && !self.queries.discard_render() {
                    self.directional = self.directional_rows(s);
                }
                self.odd = false
            }
            ListBase(base) => self.list_base = base,
            RasterPos(v) => self.raster_pos(v),
            WindowPos(v) => self.window_pos(v),
            PixelZoom(v) => self.zoom = v,
            CopyPixels(rect, kind) => self.copy_pixels(s, rect, kind),
            CopyTexImage1D(texture::TEXTURE_1D, level, format, [x, y, w], border) => {
                self.copy_image(s, texture::TEXTURE_1D, level, format, [x, y, w, 1], border)
            }
            CopyTexSubImage1D(texture::TEXTURE_1D, level, offset, [x, y, w]) => {
                self.copy_sub_image(s, texture::TEXTURE_1D, level, [offset, 0], [x, y], [w, 1])
            }
            CopyTexImage1D(..)
            | CopyTexSubImage1D(..)
            | CopyTexImage(texture::TEXTURE_1D, ..)
            | CopyTexSubImage(texture::TEXTURE_1D, ..) => self.error(INVALID_ENUM),
            CopyTexImage(target, level, format, rect, border) => {
                self.copy_image(s, target, level, format, rect, border)
            }
            CopyTexSubImage(target, level, offset, [x, y, w, h]) => {
                self.copy_sub_image(s, target, level, offset, [x, y], [w, h])
            }
            ActiveTexture(unit) => self.active_texture(unit),
            Matrix(_) | MultMatrix(_) | Ortho(_) | Identity | Push | Pop | Translate(_)
            | Rotate(..) | Frustum(_)
                if m >= self.matrices.len() =>
            {
                self.error(INVALID_OPERATION)
            }
            Fixed(v) => self.fixed(v),
            End | Vertex(_) | Position(_) => self.error(INVALID_OPERATION),
            Clear(mask) if mask & !0x4500 == 0 => s.clear(
                self,
                mask,
                None,
                self.clear,
                self.state.clear_z,
                self.state.stencil_clear,
            ),
            ClearBuffer(0x1800, i, v) if (i as usize) < DRAW_BUFFERS => {
                s.clear(self, 0x4000, Some(i as usize), v, 0., 0)
            }
            ClearBuffer(0x1801, 0, v) => s.clear(self, 0x100, None, [0.; 4], v[0].clamp(0., 1.), 0),
            ClearStencilBuffer(z, v) => s.clear(
                self,
                if z.is_some() { 0x500 } else { 0x400 },
                None,
                [0.; 4],
                z.unwrap_or(0.).clamp(0., 1.),
                v,
            ),
            ClearBuffer(0x1800 | 0x1801, ..) => self.error(INVALID_VALUE),
            ClearBuffer(..) => self.error(INVALID_ENUM),
            Clear(_) => self.error(INVALID_VALUE),
            ClearColor([r, g, b]) => self.clear = [r, g, b, 0.].map(|v| v.clamp(0., 1.)),
            ClearRgba(v) => self.clear = v.map(|c| c.clamp(0., 1.)),
            Viewport([_, _, w, h]) if w < 0 || h < 0 => self.error(INVALID_VALUE),
            Viewport(v) => self.viewport = v,
            Mode(0x1700) => self.mode = 0,
            Mode(0x1701) => self.mode = 1,
            Mode(0x1702) => self.mode = 2,
            Matrix(v) | MultMatrix(v) => {
                let a = core::array::from_fn(|i| core::array::from_fn(|j| v[4 * j + i]));
                self.matrices[m] = if matches!(cmd, MultMatrix(_)) {
                    mul(self.matrices[m], a)
                } else {
                    a
                }
            }
            Ortho(f) => {
                if let Some(a) = math::ortho(f) {
                    self.matrices[m] = mul(self.matrices[m], a)
                } else {
                    self.error(INVALID_VALUE)
                }
            }
            Identity => self.matrices[m] = ID,
            Push => {
                let stack = &mut self.stacks[m];
                if stack.len() >= 31 {
                    self.error(0x503)
                } else if stack.try_reserve(1).is_err() {
                    self.error(OUT_OF_MEMORY)
                } else {
                    stack.push(self.matrices[m])
                }
            }
            Pop => {
                if let Some(mat) = self.stacks[m].pop() {
                    self.matrices[m] = mat
                } else {
                    self.error(0x504)
                }
            }
            Translate(t) => {
                let mut a = ID;
                for i in 0..3 {
                    a[i][3] = t[i]
                }
                self.matrices[m] = mul(self.matrices[m], a)
            }
            Rotate(deg, axis) => {
                self.matrices[m] = mul(self.matrices[m], math::rotation(deg, axis))
            }
            Frustum(f) => {
                if let Some(a) = math::frustum(f) {
                    self.matrices[m] = mul(self.matrices[m], a)
                } else {
                    self.error(INVALID_VALUE)
                }
            }
            RestartIndex(index) => self.restart_index = index,
            Enable(0xbe2, yes) => self.state.blend_enabled.fill(yes),
            Enable(target @ (0xde0 | 0xde1), yes) => {
                let bit = 1 << self.textures.unit;
                let enabled = if target == 0xde0 {
                    &mut self.textures.line_enabled
                } else {
                    &mut self.textures.enabled
                };
                if yes {
                    *enabled |= bit
                } else {
                    *enabled &= !bit
                }
            }
            Enable(name @ 0xc60..=0xc63, yes) => {
                let Some(i) = self.coordinate_unit() else {
                    return;
                };
                let bit = 1 << (name - 0xc60);
                if yes {
                    self.legacy.generate[i] |= bit
                } else {
                    self.legacy.generate[i] &= !bit
                }
            }
            Enable(light @ 0x4000..=0x4007, yes) => {
                let bit = 1 << (light - 0x4000);
                if yes {
                    self.lighting.enabled |= bit
                } else {
                    self.lighting.enabled &= !bit
                }
            }
            Enable(name, yes) => {
                let Some(bit) = state::capability(name) else {
                    return self.error(INVALID_ENUM);
                };
                if yes {
                    self.flags |= bit;
                    if bit == legacy::COLOR_MATERIAL {
                        self.track_material();
                    }
                } else {
                    self.flags &= !bit
                }
            }
            Light(light, name, value) => self.set_light(light, name, value),
            LightModel(0xb51, p) => self.lighting.local = p[0] != 0.,
            LightModel(0xb52, p) => self.lighting.two_sided = p[0] != 0.,
            LightModel(0xb53, p) => self.lighting.global = p,
            ColorMaterial(
                face @ (0x404 | 0x405 | 0x408),
                mode @ (0x1200..=0x1202 | 0x1600 | 0x1602),
            ) => {
                self.lighting.face = face;
                self.lighting.track = mode;
                self.track_material()
            }
            TexGen(coord @ 0x2000..=0x2003, 0x2500, mode @ (0x2400 | 0x2401)) => {
                if let Some(i) = self.coordinate_unit() {
                    self.legacy.texgen[i][(coord - 0x2000) as usize] = mode;
                }
            }
            Fog(name, value) => self.fog_param(name, value),
            Shade(0x1d00) => self.flat = true,
            Shade(0x1d01) => self.flat = false,
            _ => self.error(INVALID_ENUM),
        }
    }

    fn vertex(&mut self, s: &mut Surface, position: [f32; 4]) {
        if self.queries.discard_render() {
            return;
        }
        // Compatibility immediate mode uses attribute zero as the vertex
        // command. It consumes current values, never enabled array pointers.
        if let Some(exe) = self.programs.active() {
            let Some(v) = exe.vertex(
                (&self.textures, &self.buffers),
                0,
                0,
                DrawParameters::default(),
                |slot| {
                    Some(if slot == 0 {
                        position
                    } else {
                        self.generic[slot]
                    })
                },
            ) else {
                return self.error(INVALID_OPERATION);
            };
            return self.emit_vertex(s, v);
        }
        if s.object_pending() {
            // Assemble the original polygons. The normal occupies the
            // color field until lighting runs in the vertex shader.
            return self.emit_vertex(
                s,
                Vertex {
                    p: position,
                    rgb: self.normal,
                    uv: self.texcoord[0],
                    ..Vertex::default()
                },
            );
        }
        let eye = transform(self.matrices[0], position);
        let mut vertex = self.fixed_vertex(position, eye, false);
        if self.directional.is_some() && !vertex.can_defer_lighting() {
            // Clip colors, never normals. Resolve the original endpoints
            // before polygon clipping builds any intersection vertices.
            self.finish_directional();
            self.shade_deferred(&mut vertex);
        }
        self.emit_vertex(s, vertex);
    }

    fn fixed_vertex(&self, position: [f32; 4], eye: [f32; 4], raster: bool) -> Vertex {
        let p = transform(self.matrices[1], eye);
        let fog = |rgb| {
            if !raster && self.flags & legacy::FOG != 0 {
                self.legacy.fog(rgb, eye[2].abs())
            } else {
                rgb
            }
        };
        let mut back = [0.; 4];
        let (rgb, alpha) = if raster && self.flags & LIGHTING == 0 {
            // Float raster color queries preserve the input on the reference.
            (self.color, self.alpha)
        } else if self.flags & LIGHTING == 0 {
            // Current color is queryable before clamping. The fixed
            // pipeline clamps each vertex before interpolation.
            (
                self.color.map(|v| v.clamp(0., 1.)),
                self.alpha.clamp(0., 1.),
            )
        } else if !raster && self.directional.is_some() {
            (self.normal, 0.)
        } else {
            let mut n = math::normal(self.matrices[0], self.normal);
            if self.flags & NORMALIZE != 0 {
                n = unit(n);
            }
            if self.lighting.two_sided && self.primitive >= 4 && self.primitive <= 9 {
                let (color, a) = self.lighting.shade(eye, n, true);
                let [r, g, b] = fog(color);
                back = [r, g, b, a];
            }
            self.lighting.shade(eye, n, false)
        };
        let plane = if self.flags & state::CLIP != 0 {
            (0..4).map(|i| eye[i] * self.state.plane[i]).sum()
        } else {
            1.
        };
        let mut vertex = Vertex {
            p,
            rgb: fog(rgb),
            alpha,
            plane,
            ..Default::default()
        };
        // Unit zero uses uv, leaving varying zero free for back RGBA.
        // Clipping interpolates both colors before face selection.
        vertex.vary[0] = back;
        // A later Bitmap can enable units that were disabled at RasterPos.
        let mut mask = if raster {
            (1 << FIXED_UNITS) - 1
        } else {
            self.textures.fixed_mask()
        };
        while mask != 0 {
            let unit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let mut tex = self.texcoord[unit];
            let generate = self.legacy.generate[unit];
            for i in 0..4 {
                if generate & (1 << i) != 0 {
                    tex[i] = if i >= 2 {
                        0.
                    } else if self.legacy.texgen[unit][i] == 0x2400 {
                        eye[i]
                    } else {
                        position[i]
                    };
                }
            }
            let mut coord = transform(self.matrices[2 + unit], tex);
            // Represent the 1D image as one row. Set t/q to its center
            // after the texture matrix so t cannot affect mip selection.
            // RasterPos retains the complete coordinates for later draws.
            if !raster && self.textures.fixed_line(unit) {
                coord[1] = coord[3] * 0.5;
            }
            if unit == 0 {
                vertex.uv = coord;
            } else {
                vertex.vary[unit] = coord;
            }
        }
        vertex
    }

    fn emit_vertex(&mut self, s: &mut Surface, vertex: Vertex) {
        if self.used == 0 {
            self.first = vertex
        }
        self.feedback_vertex();
        self.vertices[self.used] = vertex;
        self.used += 1;
        let [a, b, c, d] = self.vertices;
        match (self.primitive, self.used) {
            (10, _) => {
                if self.rasterize_primitive(&[0]) {
                    s.segment(self, a, a);
                }
                self.used = 0
            }
            (1, 2) => {
                if self.rasterize_primitive(&[0, 1]) {
                    s.segment(self, a, b);
                }
                self.used = 0
            }
            (2 | 3, 2) => {
                if self.rasterize_primitive(&[0, 1]) {
                    s.segment(self, a, b);
                }
                // A line loop closes only after the first complete edge.
                self.odd = true;
                self.feedback_keep(0, 1);
                self.vertices[0] = b;
                self.used = 1
            }
            (4, 3) => {
                if self.rasterize_primitive(&[0, 1, 2]) {
                    s.polygon(&[a, b, c], self, c);
                }
                self.used = 0
            }
            (5, 3) => {
                let tri = if self.odd { [b, a, c] } else { [a, b, c] };
                if self.rasterize_primitive(if self.odd { &[1, 0, 2] } else { &[0, 1, 2] }) {
                    s.polygon(&tri, self, c);
                }
                self.feedback_keep(0, 1);
                self.feedback_keep(1, 2);
                self.odd = !self.odd;
                self.vertices[0] = b;
                self.vertices[1] = c;
                self.used = 2;
            }
            (6 | 9, 3) => {
                if self.rasterize_primitive(&[0, 1, 2]) {
                    s.polygon(&[a, b, c], self, if self.primitive == 9 { a } else { c });
                }
                self.feedback_keep(1, 2);
                self.vertices[1] = c;
                self.used = 2
            }
            (7, 4) => {
                if self.rasterize_primitive(&[0, 1, 2, 3]) {
                    s.polygon(&self.vertices, self, d);
                }
                self.used = 0
            }
            (8, 4) => {
                if self.rasterize_primitive(&[0, 1, 3, 2]) {
                    s.polygon(&[a, b, d, c], self, d);
                }
                self.feedback_keep(0, 2);
                self.feedback_keep(1, 3);
                self.vertices[0] = c;
                self.vertices[1] = d;
                self.used = 2;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
