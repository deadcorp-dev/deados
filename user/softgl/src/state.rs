//! Fixed-function raster state for a double-buffered RGB drawable.
use super::*;
use crate::framebuffer::{COLORS, color_point, outputs};
pub(super) const TEXTURE: u32 = 32;
pub(super) const SCISSOR: u32 = 64;
pub(super) const ALPHA: u32 = 256;
pub(super) const OFFSET: u32 = 512;
pub(super) const CLIP: u32 = 1024;
pub(super) const STENCIL: u32 = 2048;
pub(super) const DITHER: u32 = 4096;
pub(super) const RESTART: u32 = 8192;
pub(super) const DISCARD: u32 = 16384;
pub(super) const FRAMEBUFFER_SRGB: u32 = 32768;

pub(super) fn capability(name: u32) -> Option<u32> {
    Some(match name {
        0xb44 => CULL,
        0xb71 => DEPTH,
        0xb50 => LIGHTING,
        0xb60 => super::legacy::FOG,
        0xb57 => super::legacy::COLOR_MATERIAL,
        0xc60..=0xc63 => super::legacy::GEN_S << (name - 0xc60),
        0x4000 => LIGHT0,
        0xba1 => NORMALIZE,
        0xde1 => TEXTURE,
        0xc11 => SCISSOR,
        0xbc0 => ALPHA,
        0x8037 => OFFSET,
        0x3000 => CLIP,
        0xb90 => STENCIL,
        0xbd0 => DITHER,
        0x8c89 => DISCARD,
        0x8db9 => FRAMEBUFFER_SRGB,
        0x8f9d => RESTART,
        _ => return None,
    })
}
#[derive(Clone, Copy)]
pub enum Fixed {
    Bind(u32, u32),
    Parameter(u32, u32, u32),
    Environment(u32, u32, u32),
    ClearDepth(f64),
    DepthMask(bool),
    DepthFunc(u32),
    DepthRange(f64, f64),
    Alpha(u32, f32),
    Blend(u32, u32),
    BlendSeparate([u32; 4]),
    BlendEquation([u32; 2]),
    BlendColor([f32; 4]),
    ColorMask([bool; 4]),
    ColorMaskAt(u32, [bool; 4]),
    BlendAt(u32, bool),
    Scissor([i32; 4]),
    Cull(u32),
    Front(u32),
    Offset(f32, f32),
    Polygon(u32, u32),
    LineWidth(f32),
    DrawBuffer(u32),
    DrawBuffers([u32; COLORS]),
    Plane(u32, [f64; 4]),
    ClearStencil(i32),
    StencilMask(u32, u32),
    StencilFunc(u32, u32, i32, u32),
    StencilOp(u32, [u32; 3]),
}
#[derive(Clone, Copy)]
pub(super) struct Stencil {
    pub mask: u32,
    pub func: (u32, i32, u32),
    pub op: [u32; 3],
}

pub(super) struct State {
    pub scissor: [i32; 4],
    pub clear_z: f32,
    pub range: [f32; 2],
    pub depth_mask: bool,
    pub depth_func: u32,
    pub alpha: (u32, f32),
    pub blend: [u32; 4],
    pub equation: [u32; 2],
    pub blend_color: [f32; 4],
    pub color_mask: [u32; COLORS],
    pub blend_enabled: [bool; COLORS],
    pub cull: u32,
    pub front: u32,
    pub offset: [f32; 2],
    pub polygon: [u32; 2],
    pub line: f32,
    pub draw: [u32; COLORS],
    pub read: u32,
    pub plane: [f32; 4],
    pub stencil_clear: i32,
    pub stencil: [Stencil; 2],
}
impl State {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            scissor: [0, 0, w as i32, h as i32],
            clear_z: 1.,
            range: [0., 1.],
            depth_mask: true,
            depth_func: 0x201,
            alpha: (0x207, 0.),
            blend: [1, 0, 1, 0],
            equation: [0x8006; 2],
            blend_color: [0.; 4],
            color_mask: [u32::MAX; COLORS],
            blend_enabled: [false; COLORS],
            cull: 0x405,
            front: 0x901,
            offset: [0.; 2],
            polygon: [0x1b02; 2],
            line: 1.,
            draw: outputs(0x405),
            read: 0x405,
            plane: [0.; 4],
            stencil_clear: 0,
            stencil: [Stencil {
                mask: u32::MAX,
                func: (0x207, 0, u32::MAX),
                op: [0x1e00; 3],
            }; 2],
        }
    }
    fn channels(&self, slot: usize) -> [i32; 4] {
        let [a, r, g, b] = self.color_mask[slot].to_be_bytes();
        [r, g, b, a].map(|v| i32::from(v != 0))
    }
}
fn write_mask([r, g, b, a]: [bool; 4]) -> u32 {
    u32::from_be_bytes([a, r, g, b].map(|v| if v { 255 } else { 0 }))
}
impl Context {
    pub fn indexed_query(&mut self, key: u32, index: u32) -> Option<([i32; 4], usize)> {
        if !self.outside() {
            return None;
        }
        let i = index as usize;
        if matches!(key, 0x8c84 | 0x8c85 | 0x8c8f) {
            let Some(v) = self.buffers.feedback_query(key, i) else {
                self.error(INVALID_VALUE);
                return None;
            };
            return Some(([v, 0, 0, 0], 1));
        }
        if matches!(key, 0x8a28..=0x8a2a) {
            let Some(v) = self.buffers.uniform_query(key, i) else {
                self.error(INVALID_VALUE);
                return None;
            };
            return Some(([v, 0, 0, 0], 1));
        }
        if !matches!(key, 0xc23 | 0xbe2) {
            self.error(INVALID_ENUM);
            return None;
        }
        if i >= COLORS {
            self.error(INVALID_VALUE);
            return None;
        }
        Some(if key == 0xc23 {
            (self.state.channels(i), 4)
        } else {
            ([self.state.blend_enabled[i] as i32, 0, 0, 0], 1)
        })
    }
    pub fn outside(&mut self) -> bool {
        if self.primitive != 0 {
            self.error(INVALID_OPERATION);
            false
        } else {
            true
        }
    }
    pub(super) fn fixed(&mut self, cmd: Fixed) {
        use Fixed::*;
        let s = &mut self.state;
        match cmd {
            Bind(t, id) => self.bind_texture(t, id),
            Parameter(t, n, v) => self.parameter(t, n, v),
            Environment(t, n, v) => self.environment(t, n, v),
            ClearDepth(d) => s.clear_z = d.clamp(0., 1.) as f32,
            DepthMask(v) => s.depth_mask = v,
            DepthFunc(f @ 0x200..=0x207) => s.depth_func = f,
            DepthRange(a, b) => s.range = [a.clamp(0., 1.) as f32, b.clamp(0., 1.) as f32],
            Alpha(f @ 0x200..=0x207, r) => s.alpha = (f, r.clamp(0., 1.)),
            Blend(a, b) => self.fixed(BlendSeparate([a, b, a, b])),
            BlendSeparate(factors)
                if factors.iter().enumerate().all(|(i, &f)| {
                    matches!(f,0|1|0x300..=0x307|0x8001..=0x8004) || i % 2 == 0 && f == 0x308
                }) =>
            {
                s.blend = factors
            }
            BlendEquation(modes)
                if modes
                    .iter()
                    .all(|&m| matches!(m, 0x8006..=0x8008 | 0x800a | 0x800b)) =>
            {
                s.equation = modes
            }
            BlendColor(color) => s.blend_color = color.map(|v| v.clamp(0., 1.)),
            ColorMask(mask) => s.color_mask.fill(write_mask(mask)),
            ColorMaskAt(i, mask) if (i as usize) < COLORS => {
                s.color_mask[i as usize] = write_mask(mask)
            }
            BlendAt(i, enable) if (i as usize) < COLORS => s.blend_enabled[i as usize] = enable,
            ColorMaskAt(..) | BlendAt(..) => self.error(INVALID_VALUE),
            Scissor([_, _, w, h]) if w < 0 || h < 0 => self.error(INVALID_VALUE),
            Scissor(rect) => s.scissor = rect,
            Cull(v @ (0x404 | 0x405 | 0x408)) => s.cull = v,
            Front(v @ (0x900 | 0x901)) => s.front = v,
            Offset(f, u) => s.offset = [f, u],
            Polygon(face @ (0x404 | 0x405 | 0x408), mode @ 0x1b00..=0x1b02) => {
                if face != 0x405 {
                    s.polygon[0] = mode
                }
                if face != 0x404 {
                    s.polygon[1] = mode
                }
            }
            LineWidth(w) if w > 0. => s.line = w,
            LineWidth(_) => self.error(INVALID_VALUE),
            DrawBuffer(0) => s.draw = outputs(0),
            DrawBuffer(mode) if color_point(mode) && self.targets.draw != 0 => {
                s.draw = outputs(mode)
            }
            DrawBuffer(v @ (0x402 | 0x405)) if self.targets.draw == 0 => s.draw = outputs(v),
            DrawBuffer(0x400..=0x40c | 0x8ce0..=0x8cff) => self.error(INVALID_OPERATION),
            DrawBuffers(modes) => {
                for (i, &mode) in modes.iter().enumerate() {
                    if mode == 0 {
                        continue;
                    }
                    match mode {
                        0x402 if self.targets.draw == 0 => (),
                        _ if self.targets.draw != 0 && color_point(mode) => (),
                        0x400..=0x403 if self.targets.draw == 0 => {
                            return self.error(INVALID_OPERATION);
                        }
                        0x8ce0..=0x8cff if self.targets.draw != 0 => {
                            return self.error(INVALID_OPERATION);
                        }
                        _ => return self.error(INVALID_ENUM),
                    }
                    if modes[..i].contains(&mode) {
                        return self.error(INVALID_OPERATION);
                    }
                }
                s.draw = modes;
            }
            Plane(0x3000, p) => {
                if let Some(q) = math::plane(self.matrices[0], p) {
                    s.plane = q
                } else {
                    self.error(INVALID_OPERATION)
                }
            }
            ClearStencil(v) => s.stencil_clear = v,
            StencilMask(face, _) | StencilFunc(face, ..) | StencilOp(face, _) => {
                let targets = match face {
                    0x404 => &mut s.stencil[..1],
                    0x405 => &mut s.stencil[1..],
                    0x408 => &mut s.stencil[..],
                    _ => return self.error(INVALID_ENUM),
                };
                for test in targets {
                    match cmd {
                        StencilMask(_, m) => test.mask = m,
                        StencilFunc(_, f @ 0x200..=0x207, r, m) => test.func = (f, r, m),
                        StencilOp(_, op)
                            if op.iter().all(|v| {
                                matches!(v, 0 | 0x150a | 0x1e00..=0x1e03 | 0x8507 | 0x8508)
                            }) =>
                        {
                            test.op = op
                        }
                        _ => return self.error(INVALID_ENUM),
                    }
                }
            }
            _ => self.error(INVALID_ENUM),
        }
    }
    pub fn is_enabled(&mut self, name: u32) -> bool {
        if !self.outside() {
            return false;
        }
        if name == 0xbe2 {
            self.state.blend_enabled[0]
        } else if let Some(bit) = capability(name) {
            self.flags & bit != 0
        } else if let Some(i) = arrays::slot(name) {
            self.buffers.active.fixed[i].enabled
        } else {
            self.error(INVALID_ENUM);
            false
        }
    }

    pub fn integer_values(&mut self, name: u32) -> Option<([i32; 8], usize)> {
        if name == 0x86a3 {
            return self
                .outside()
                .then_some((Self::COMPRESSED, Self::COMPRESSED.len()));
        }
        let (values, n) = self.query(name)?;
        let mut result = [0; 8];
        result[..n].copy_from_slice(&values[..n]);
        Some((result, n))
    }

    const COMPRESSED: [i32; 8] = [
        0x83f0, 0x83f1, 0x83f2, 0x83f3, 0x8c4c, 0x8c4d, 0x8c4e, 0x8c4f,
    ];

    pub fn query(&mut self, name: u32) -> Option<([i32; 4], usize)> {
        if !self.outside() {
            return None;
        }
        let s = &self.state;
        let v = match name {
            0x8f9e => self.restart_index as i32,
            0xd33 => texture::MAX_SIZE as i32,
            0x84e0 => 0x84c0 + self.textures.unit as i32,
            0x84e2 | 0x8871 => 1,
            0x8872 | 0x8b4d | 0x8869 | 0x8b4c => 16,
            0x8b49 => (crate::shader::VARYINGS * 4) as i32,
            0x8b4a | 0x8b4b => 2048,
            0x8c80 => 4,
            0x8c8a => crate::shader::feedback::COMPONENTS as i32,
            0x8c8b => crate::shader::feedback::STREAMS as i32,
            0x8c8f => self.buffers.name(self.buffers.feedback) as i32,
            0x8a28 => self.buffers.name(self.buffers.uniform) as i32,
            0x8a2b | 0x8a2d => crate::shader::STAGE_BLOCKS as i32,
            0x8a2e => 2 * crate::shader::STAGE_BLOCKS as i32,
            0x8a2f => crate::arrays::UNIFORM_SLOTS as i32,
            0x8a30 => crate::shader::BLOCK_BYTES as i32,
            0x8a31 | 0x8a33 => {
                (2048 + crate::shader::STAGE_BLOCKS * crate::shader::BLOCK_BYTES / 4) as i32
            }
            0x8a34 => crate::arrays::UNIFORM_ALIGNMENT as i32,
            0x8b8d => self.programs.current_id() as i32,
            0x85b5 => self.buffers.active.name as i32,
            0x8894 => self.buffers.name(self.buffers.array) as i32,
            0x8895 => self.buffers.name(self.buffers.active.element) as i32,
            0x8f36 => self.buffers.name(self.buffers.copy_read) as i32,
            0x8f37 => self.buffers.name(self.buffers.copy_write) as i32,
            0x86a2 => Self::COMPRESSED.len() as i32,
            0x8824 => COLORS as i32,
            0xd3a => return Some(([4096, 4096, 0, 0], 2)),
            0x8ca6 => self.targets.draw as i32,
            0x8caa => self.targets.read as i32,
            0x8ca7 => self.targets.buffer_name() as i32,
            0x84e8 => texture::MAX_SIZE as i32,
            0x8cdf => super::framebuffer::COLORS as i32,
            0xd52..=0xd57 => self.draw_bits(0x8212 + name - 0xd52),
            0xc33 | 0xc00 => 0,
            // Double-buffered RGBA mode, one light and one user clip plane.
            0xc32 | 0xc31 | 0xd31 | 0xd32 => 1,
            0xba2 => return Some((self.viewport, 4)),
            0xc10 => return Some((s.scissor, 4)),
            0xba0 => 0x1700 + self.mode as i32,
            0x8069 => self.textures.binding() as i32,
            0xb72 => s.depth_mask as i32,
            0xb74 => s.depth_func as i32,
            0xb45 => s.cull as i32,
            0xb46 => s.front as i32,
            0xc01 => s.draw[0] as i32,
            0x8825..=0x882c => s.draw[(name - 0x8825) as usize] as i32,
            0xc02 => s.read as i32,
            0xbc1 => s.alpha.0 as i32,
            0xbe0 | 0x80c8 => s.blend[1] as i32,
            0x80ca => s.blend[3] as i32,
            0x80cb => s.blend[2] as i32,
            0x8009 => s.equation[0] as i32,
            0x883d => s.equation[1] as i32,
            0x8005 => {
                return Some((
                    s.blend_color
                        .map(|v| (v as f64 * i32::MAX as f64 + 0.5) as i32),
                    4,
                ));
            }
            0xbe2 => s.blend_enabled[0] as i32,
            0xbe1 | 0x80c9 => s.blend[0] as i32,
            0xc23 => return Some((s.channels(0), 4)),
            0x8800 => s.stencil[1].func.0 as i32,
            0x8801..=0x8803 => s.stencil[1].op[(name - 0x8801) as usize] as i32,
            0x8ca3 => s.stencil[1].func.1,
            0x8ca4 => s.stencil[1].func.2 as i32,
            0x8ca5 => s.stencil[1].mask as i32,
            0xb91 => s.stencil_clear,
            0xb92 => s.stencil[0].func.0 as i32,
            0xb93 => s.stencil[0].func.2 as i32,
            0xb94..=0xb96 => s.stencil[0].op[(name - 0xb94) as usize] as i32,
            0xb97 => s.stencil[0].func.1,
            0xb98 => s.stencil[0].mask as i32,
            0xd05 => self.pack as i32,
            0xcf5 => self.unpack as i32,
            _ => {
                if let Some(bit) = capability(name) {
                    (self.flags & bit != 0) as i32
                } else if let Some(i) = arrays::slot(name) {
                    self.buffers.active.fixed[i].enabled as i32
                } else {
                    self.error(INVALID_ENUM);
                    return None;
                }
            }
        };
        Some(([v, 0, 0, 0], 1))
    }
    pub fn pixel_store(&mut self, name: u32, value: i32) {
        if !self.outside() {
            return;
        }
        let p = match name {
            0xd05 => &mut self.pack,
            0xcf5 => &mut self.unpack,
            _ => return self.error(INVALID_ENUM),
        };
        if !matches!(value, 1 | 2 | 4 | 8) {
            return self.error(INVALID_VALUE);
        }
        *p = value as usize
    }
    pub fn alignment(&self, read: bool) -> usize {
        if read { self.pack } else { self.unpack }
    }
}

impl Context {
    pub fn read_buffer(&mut self, mode: u32) {
        if !self.outside() {
            return;
        }
        if mode == 0 || super::framebuffer::color_point(mode) && self.targets.read != 0 {
            self.state.read = mode;
            return;
        }
        if self.targets.read != 0 || (0x8ce0..=0x8cff).contains(&mode) {
            return self.error(if matches!(mode,0x400..=0x40c|0x8ce0..=0x8cff) {
                INVALID_OPERATION
            } else {
                INVALID_ENUM
            });
        }
        match mode {
            0x400 | 0x402 | 0x404 | 0x405 | 0x406 => self.state.read = mode,
            0x401 | 0x403 | 0x407 | 0x409..=0x40c => self.error(0x502),
            _ => self.error(INVALID_ENUM),
        }
    }

    pub fn float_values(&mut self, name: u32) -> Option<([f32; 16], usize)> {
        if !self.outside() {
            return None;
        }
        let mut v = [0.; 16];
        let s = &self.state;
        let values: &[f32] = match name {
            0xba6..=0xba8 => {
                let matrix = &self.matrices[(name - 0xba6) as usize];
                return Some((core::array::from_fn(|i| matrix[i % 4][i / 4]), 16));
            }
            0xb00 => &[self.color[0], self.color[1], self.color[2], self.alpha],
            0xb02 => &self.normal,
            0xb03 => &self.texcoord,
            0xb21 => &[s.line],
            0xb12 | 0xb22 => &[1., 1.],
            0xb70 => &s.range,
            0xb73 => &[s.clear_z],
            0xbc2 => &[s.alpha.1],
            0x8005 => &s.blend_color,
            0xc22 => &self.clear,
            _ => {
                let (ints, n) = self.integer_values(name)?;
                for i in 0..n {
                    v[i] = ints[i] as f32
                }
                return Some((v, n));
            }
        };
        v[..values.len()].copy_from_slice(values);
        Some((v, values.len()))
    }
}
