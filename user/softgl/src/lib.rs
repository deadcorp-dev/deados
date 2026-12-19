//! Fixed-function and programmable software OpenGL subsets. Contexts own GL state and
//! display lists. Drawables own color and depth across context switches.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
mod arrays;
mod block;
pub use block::BlockFormat;
mod coverage;
mod display_list;
mod frame;
pub use frame::{FrameApi, FrameStats, Present, flush_device, frame_stats};
/// The process-wide frame stream, for providers that rasterize outside
/// a softgl drawable.
pub mod frames {
    pub use crate::frame::{
        DeviceTexture, StateWords, TRIANGLE, clear, count, create_texture, discard, install, record,
    };
}
mod framebuffer;
pub use framebuffer::COLORS as DRAW_BUFFERS;
mod query;
mod shader;
pub use shader::{Programs, mip_lod};
mod legacy;
mod math;
mod simd;
pub mod srgb;
mod state;
mod texture;
pub use state::Fixed;
use state::{DITHER, State};
use texture::Textures;
mod raster;
pub use coverage::{
    Coverage, CoverageSource, MipFilter, PixelColors, PixelExpr, PixelOp, SampleTiles, Shaded,
};
use math::{ID, Matrix, mul, transform, unit};
pub use raster::Surface;
/// Exclusive vertex end followed by ten binary32 constant vectors.
pub type LitGroup = [u32; 41];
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
const LIGHT0: u32 = 8;
const NORMALIZE: u32 = 16;

#[derive(Clone, Copy)]
pub enum Command {
    Fixed(Fixed),
    Position([f32; 4]),
    Attribute(u32, [f32; 4]),
    Tex([f32; 4]),
    Rgba([f32; 4]),
    Matrix([f32; 16]),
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
    LightScalar(u32, u32, f32),
    LightModel([f32; 4]),
    ColorMaterial(u32, u32),
    TexGen(u32, u32, u32),
    Fog(u32, [f32; 4]),
    Material(u32, u32, [f32; 4]),
    Shade(u32),
    Color([f32; 3]),
    Normal([f32; 3]),
    Begin(u32),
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
}

#[derive(Default)]
struct List {
    id: u32,
    code: Vec<Command>,
    plan: Option<display_list::Plan>,
    inside: bool,
    failed: bool,
}

pub struct Context {
    error: u32,
    buffers: arrays::Buffers,
    generic: [[f32; 4]; 16],
    queries: query::Queries,
    textures: Textures,
    targets: framebuffer::Targets,
    pub programs: Programs,
    state: State,
    pack: usize,
    unpack: usize,
    texcoord: [f32; 4],
    alpha: f32,
    odd: bool,
    first: Vertex,
    viewport: [i32; 4],
    flags: u32,
    restart_index: u32,
    clear: [f32; 4],
    legacy: legacy::Legacy,
    light: [f32; 3],
    ambient: [f32; 3],
    diffuse: [f32; 3],
    color: [f32; 3],
    normal: [f32; 3],
    flat: bool,
    matrices: [Matrix; 3],
    stacks: [Vec<Matrix>; 3],
    mode: usize,
    primitive: u32,
    vertices: [Vertex; 4],
    used: usize,
    lists: Vec<List>,
    next: u32,
    recording: Option<List>,
}

impl Context {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            error: 0,
            viewport: [0, 0, w as i32, h as i32],
            flags: DITHER,
            restart_index: 0,
            state: State::new(w, h),
            textures: Default::default(),
            targets: Default::default(),
            buffers: Default::default(),
            generic: [[0., 0., 0., 1.]; 16],
            queries: Default::default(),
            programs: Default::default(),
            pack: 4,
            unpack: 4,
            texcoord: [0., 0., 0., 1.],
            alpha: 1.,
            odd: false,
            first: Vertex::default(),
            clear: [0.; 4],
            legacy: Default::default(),
            light: [0., 0., 1.],
            ambient: [0.2; 3],
            diffuse: [0.8; 3],
            color: [1.; 3],
            normal: [0., 0., 1.],
            flat: false,
            matrices: [ID; 3],
            stacks: Default::default(),
            mode: 0,
            primitive: 0,
            vertices: [Vertex::default(); 4],
            used: 0,
            lists: Vec::new(),
            next: 1,
            recording: None,
        }
    }

    pub fn error(&mut self, code: u32) {
        if self.error == 0 {
            self.error = code
        }
    }
    pub fn take_error(&mut self) -> u32 {
        core::mem::take(&mut self.error)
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
                self.next = end;
                return start;
            }
        }
    }
    pub fn new_list(&mut self, id: u32, mode: u32) {
        if self.primitive != 0 || self.recording.is_some() {
            self.error(INVALID_OPERATION)
        } else if id == 0 {
            self.error(INVALID_VALUE)
        } else if mode != 0x1300 {
            self.error(INVALID_ENUM)
        } else {
            self.recording = Some(List {
                id,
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
                    if self.flags & state::TEXTURE != 0 && s.begin_list_batch(self, &[], None) =>
                {
                    self.dispatch(s, cmd, 0);
                    return true;
                }
                Tex(_) | Vertex(_) | Position(_) | Normal(_) | Color(_) | Rgba(_) | End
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
                Push | Pop | Rotate(..) | Translate(_) if s.list_pending() => {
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
            if list.failed {
                return;
            }
            match cmd {
                Command::Begin(_) if !list.inside => list.inside = true,
                Command::End if list.inside => list.inside = false,
                Command::Begin(_) | Command::End => return self.error(INVALID_OPERATION),
                _ => {}
            }
            if list.code.try_reserve(1).is_err() {
                list.failed = true;
                return self.error(OUT_OF_MEMORY);
            }
            list.code.push(cmd);
        } else {
            self.dispatch(s, cmd, 0)
        }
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
                    | Command::Vertex(_)
                    | Command::Attribute(0, _)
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
        if depth >= 64 {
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
        let m = self.mode;
        match cmd {
            Call(id) => self.call_list(s, id, depth, false),
            Normal(n) => self.normal = n,
            Color(c) => {
                self.color = c.map(|f| f.clamp(0., 1.));
                self.alpha = 1.;
                self.track_material();
            }
            Rgba([r, g, b, a]) => {
                self.color = [r, g, b].map(|v| v.clamp(0., 1.));
                self.alpha = a.clamp(0., 1.);
                self.track_material();
            }
            Tex(v) => self.texcoord = v,
            Material(0x404 | 0x408, 0x1602, [r, g, b, _]) => {
                self.ambient = [r, g, b];
                self.diffuse = self.ambient
            }
            Vertex([x, y, z]) if self.primitive != 0 => self.vertex(s, [x, y, z, 1.]),
            Position(p) | Attribute(0, p) if self.primitive != 0 => self.vertex(s, p),
            Attribute(0, _) => self.error(INVALID_OPERATION),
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
                self.used = 0
            }
            _ if self.primitive != 0 => self.error(INVALID_OPERATION),
            Begin(mode @ 0..=9) => {
                if !self.feedback_draw(mode) {
                    return self.error(INVALID_OPERATION);
                }
                if let Some(exe) = self.programs.active()
                    && exe.load_blocks(&self.buffers).is_none()
                {
                    return self.error(INVALID_OPERATION);
                }
                self.primitive = if mode == 0 { 10 } else { mode };
                self.odd = false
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
            Matrix(v) => {
                self.matrices[m] = core::array::from_fn(|i| core::array::from_fn(|j| v[4 * j + i]))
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
            Light(0x4000, 0x1203, p) if p[3] == 0. => {
                let [x, y, z, _] = transform(self.matrices[0], p);
                self.light = unit([x, y, z]);
            }
            LightModel(value) => self.legacy.global = value,
            LightScalar(light, name, value) => self.light_param(light, name, value),
            ColorMaterial(0x404 | 0x408, mode @ (0x1200 | 0x1201 | 0x1602)) => {
                self.legacy.track = mode;
                self.track_material()
            }
            TexGen(coord @ 0x2000..=0x2003, 0x2500, mode @ (0x2400 | 0x2401)) => {
                self.legacy.texgen[(coord - 0x2000) as usize] = mode;
            }
            Fog(name, value) => self.fog_param(name, value),
            Shade(0x1d00) => self.flat = true,
            Shade(0x1d01) => self.flat = false,
            _ => self.error(INVALID_ENUM),
        }
    }

    fn vertex(&mut self, s: &mut Surface, position: [f32; 4]) {
        // Compatibility immediate mode uses attribute zero as the vertex
        // command. It consumes current values, never enabled array pointers.
        if let Some(exe) = self.programs.active() {
            let Some(v) = exe.vertex(&self.textures, 0, 0, |slot| {
                Some(if slot == 0 {
                    position
                } else {
                    self.generic[slot]
                })
            }) else {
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
                    uv: self.texcoord,
                    ..Vertex::default()
                },
            );
        }
        let eye = transform(self.matrices[0], position);
        let p = transform(self.matrices[1], eye);
        let rgb = if self.flags & LIGHTING == 0 {
            self.color
        } else {
            let [x, y, z] = math::normal(self.matrices[0], self.normal);
            let n = if self.flags & NORMALIZE != 0 {
                unit([x, y, z])
            } else {
                [x, y, z]
            };
            let l = self.light;
            let d = if self.flags & LIGHT0 != 0 {
                (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.)
            } else {
                0.
            };
            core::array::from_fn(|i| {
                (self.legacy.global[i] * self.ambient[i] + d * self.diffuse[i]).clamp(0., 1.)
            })
        };

        let rgb = if self.flags & legacy::FOG != 0 {
            self.legacy.fog(rgb, eye[2].abs())
        } else {
            rgb
        };
        let mut tex = self.texcoord;
        for i in 0..4 {
            if self.flags & (legacy::GEN_S << i) != 0 {
                tex[i] = if i >= 2 {
                    0.
                } else if self.legacy.texgen[i] == 0x2400 {
                    eye[i]
                } else {
                    position[i]
                };
            }
        }
        let uv = transform(self.matrices[2], tex);
        let plane = if self.flags & state::CLIP != 0 {
            (0..4).map(|i| eye[i] * self.state.plane[i]).sum()
        } else {
            1.
        };
        let vertex = Vertex {
            p,
            rgb,
            alpha: self.alpha,
            uv,
            plane,
            ..Default::default()
        };
        self.emit_vertex(s, vertex);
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
