//! Fixed-function raster state for a double-buffered RGB drawable.
use super::*;
use crate::framebuffer::{COLORS, color_point, outputs};
pub(super) const SCISSOR: u32 = 64;
pub(super) const ALPHA: u32 = 256;
pub(super) const OFFSET: u32 = 512;
pub(super) const CLIP: u32 = 1024;
pub(super) const STENCIL: u32 = 2048;
pub(super) const DITHER: u32 = 4096;
pub(super) const RESTART: u32 = 8192;
pub(super) const DISCARD: u32 = 16384;
pub(super) const FRAMEBUFFER_SRGB: u32 = 32768;
pub(super) const MULTISAMPLE: u32 = 1 << 22;
pub(super) const ALPHA_TO_COVERAGE: u32 = 1 << 23;
pub(super) const ALPHA_TO_ONE: u32 = 1 << 24;
pub(super) const SAMPLE_COVERAGE: u32 = 1 << 25;
pub(super) const SAMPLE_MASK: u32 = 1 << 26;
pub(super) const FIXED_RESTART: u32 = 1 << 27;

pub(super) fn capability(name: u32) -> Option<u32> {
    Some(match name {
        0xb44 => CULL,
        0xb71 => DEPTH,
        0xb50 => LIGHTING,
        0xb60 => super::legacy::FOG,
        0xb57 => super::legacy::COLOR_MATERIAL,
        0xba1 => NORMALIZE,
        0xc11 => SCISSOR,
        0xbc0 => ALPHA,
        0x8037 => OFFSET,
        0x3000 => CLIP,
        0xb90 => STENCIL,
        0xbd0 => DITHER,
        0x8c89 => DISCARD,
        0x8db9 => FRAMEBUFFER_SRGB,
        0x809d => MULTISAMPLE,
        0x809e => ALPHA_TO_COVERAGE,
        0x809f => ALPHA_TO_ONE,
        0x80a0 => SAMPLE_COVERAGE,
        0x8e51 => SAMPLE_MASK,
        0x8f9d => RESTART,
        0x8d69 => FIXED_RESTART,
        _ => return None,
    })
}
#[derive(Clone, Copy)]
pub enum Fixed {
    Bind(u32, u32),
    BindSampler(u32, u32),
    SamplerParameter(u32, u32, crate::SamplerValue),
    TextureSampling(u32, u32, crate::SamplerValue),
    Parameter(u32, u32, u32),
    Environment(u32, u32, crate::SamplerValue),
    ClearDepth(f64),
    DepthMask(bool),
    DepthFunc(u32),
    DepthRange(f64, f64),
    Alpha(u32, f32),
    Blend(u32, u32),
    BlendSeparate([u32; 4]),
    BlendEquation([u32; 2]),
    BlendSeparateAt(u32, [u32; 4]),
    BlendEquationAt(u32, [u32; 2]),
    BlendColor([f32; 4]),
    SampleCoverage(f32, bool),
    SampleMask(u32, u32),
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
    // Indexed by draw buffer slot, independent of the attachment routed to it.
    pub blend: [[u32; 4]; COLORS],
    pub equation: [[u32; 2]; COLORS],
    pub blend_color: [f32; 4],
    pub sample_coverage: (f32, bool),
    pub sample_mask: u32,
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
            blend: [[1, 0, 1, 0]; COLORS],
            equation: [[0x8006; 2]; COLORS],
            blend_color: [0.; 4],
            sample_coverage: (1., false),
            sample_mask: u32::MAX,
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
    pub fn multisample_position(&mut self, key: u32, index: u32) -> Option<[f32; 2]> {
        if !self.outside() {
            return None;
        }
        if key != 0x8e50 {
            self.error(INVALID_ENUM);
            return None;
        }
        let samples = self.draw_samples();
        if index as usize >= samples {
            self.error(INVALID_VALUE);
            return None;
        }
        // The coverage pattern uses top-down offsets from the pixel center.
        let [x, y] = Surface::sample_offsets(samples, true)[index as usize];
        Some([0.5 + x, 0.5 - y])
    }

    pub fn indexed_query(&mut self, key: u32, index: u32) -> Option<([i32; 4], usize)> {
        let (values, n) = self.indexed_query64(key, index)?;
        // OpenGL 4.6 section 2.2 clamps unrepresentable ranges.
        // Bitmasks have already been interpreted as signed integers.
        Some((
            values.map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32),
            n,
        ))
    }

    pub fn indexed_query64(&mut self, key: u32, index: u32) -> Option<([i64; 4], usize)> {
        if !self.outside() {
            return None;
        }
        let i = index as usize;
        if matches!(key, 0x91be | 0x91bf) {
            use crate::shader::compute::{MAX_GROUPS, MAX_SIZE};
            let limits = if key == 0x91be { MAX_GROUPS } else { MAX_SIZE };
            let Some(&v) = limits.get(i) else {
                self.error(INVALID_VALUE);
                return None;
            };
            return Some(([i64::from(v), 0, 0, 0], 1));
        }
        if matches!(key, 0x82d6..=0x82d8 | 0x8f4f) {
            let v = self.vertex_binding_parameter(None, index, key)?;
            return Some(([v, 0, 0, 0], 1));
        }
        if key == 0x8919 {
            let Some(&v) = self.textures.bound_samplers.get(i) else {
                self.error(INVALID_VALUE);
                return None;
            };
            return Some(([i64::from(v as i32), 0, 0, 0], 1));
        }
        if key == 0x8e52 {
            if i != 0 {
                self.error(INVALID_VALUE);
                return None;
            }
            return Some(([i64::from(self.state.sample_mask as i32), 0, 0, 0], 1));
        }
        if matches!(key, 0x8c84 | 0x8c85 | 0x8c8f | 0x8a28..=0x8a2a | 0x90d3..=0x90d5 | 0x92c1..=0x92c3)
        {
            let Some(v) = self.buffers.indexed_value(key, i) else {
                self.error(INVALID_VALUE);
                return None;
            };
            return Some(([v, 0, 0, 0], 1));
        }
        if !matches!(key, 0xc23 | 0xbe2 | 0x80c8..=0x80cb | 0x8009 | 0x883d) {
            self.error(INVALID_ENUM);
            return None;
        }
        if i >= COLORS {
            self.error(INVALID_VALUE);
            return None;
        }
        let s = &self.state;
        let v = match key {
            0xc23 => return Some((s.channels(i).map(i64::from), 4)),
            0xbe2 => u32::from(s.blend_enabled[i]),
            0x80c9 => s.blend[i][0],
            0x80c8 => s.blend[i][1],
            0x80cb => s.blend[i][2],
            0x80ca => s.blend[i][3],
            0x8009 => s.equation[i][0],
            0x883d => s.equation[i][1],
            _ => unreachable!(),
        };
        Some(([i64::from(v as i32), 0, 0, 0], 1))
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
            BindSampler(unit, name) => self.bind_sampler(unit, name),
            SamplerParameter(id, key, value) => self.sampler_parameter(id, key, value),
            TextureSampling(t, key, value) => self.texture_sampling(t, key, value),
            Parameter(t, n, v) => self.parameter(t, n, v),
            Environment(t, n, v) => self.environment(t, n, v),
            ClearDepth(d) => s.clear_z = d.clamp(0., 1.) as f32,
            DepthMask(v) => s.depth_mask = v,
            DepthFunc(f @ 0x200..=0x207) => s.depth_func = f,
            DepthRange(a, b) => s.range = [a.clamp(0., 1.) as f32, b.clamp(0., 1.) as f32],
            Alpha(f @ 0x200..=0x207, r) => s.alpha = (f, r.clamp(0., 1.)),
            Blend(a, b) => self.fixed(BlendSeparate([a, b, a, b])),
            BlendSeparateAt(i, _) | BlendEquationAt(i, _) if i as usize >= COLORS => {
                self.error(INVALID_VALUE)
            }
            BlendSeparate(factors) | BlendSeparateAt(_, factors)
                if factors
                    .iter()
                    .all(|&f| matches!(f, 0 | 1 | 0x300..=0x308 | 0x8001..=0x8004)) =>
            {
                if let BlendSeparateAt(i, _) = cmd {
                    s.blend[i as usize] = factors;
                } else {
                    s.blend.fill(factors);
                }
            }
            BlendEquation(modes) | BlendEquationAt(_, modes)
                if modes
                    .iter()
                    .all(|&m| matches!(m, 0x8006..=0x8008 | 0x800a | 0x800b)) =>
            {
                if let BlendEquationAt(i, _) = cmd {
                    s.equation[i as usize] = modes;
                } else {
                    s.equation.fill(modes);
                }
            }
            BlendColor(color) => s.blend_color = color.map(|v| v.clamp(0., 1.)),
            SampleCoverage(value, invert) => s.sample_coverage = (value.clamp(0., 1.), invert),
            SampleMask(0, mask) => s.sample_mask = mask,
            SampleMask(..) => self.error(INVALID_VALUE),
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
    pub(super) fn coordinate_unit(&mut self) -> Option<usize> {
        if self.textures.unit >= FIXED_UNITS {
            self.error(INVALID_OPERATION);
            return None;
        }
        Some(self.textures.unit)
    }

    pub fn is_enabled(&mut self, name: u32) -> bool {
        if !self.outside() {
            return false;
        }
        self.enabled(name).unwrap_or(false)
    }

    fn enabled(&mut self, name: u32) -> Option<bool> {
        Some(if name == 0xbe2 {
            self.state.blend_enabled[0]
        } else if name == 0xde0 {
            self.textures.line_enabled & (1 << self.textures.unit) != 0
        } else if name == 0xde1 {
            self.textures.enabled & (1 << self.textures.unit) != 0
        } else if (0xc60..=0xc63).contains(&name) {
            let i = self.coordinate_unit()?;
            self.legacy.generate[i] & (1 << (name - 0xc60)) != 0
        } else if (0x4000..=0x4007).contains(&name) {
            self.lighting.enabled & (1 << (name - 0x4000)) != 0
        } else if let Some(bit) = capability(name) {
            self.flags & bit != 0
        } else if let Some(i) = arrays::slot(name, self.client_unit) {
            self.buffers.active.fixed[i].enabled
        } else {
            self.error(INVALID_ENUM);
            return None;
        })
    }

    pub fn integer64_values(&mut self, name: u32) -> Option<([i64; 16], usize)> {
        if !self.outside() {
            return None;
        }
        let mut result = [0; 16];
        let count = match name {
            0x9111 => {
                // A fence completes before publication. No finite server
                // wait is needed for MAX_SERVER_WAIT_TIMEOUT.
                result[0] = i64::MAX;
                1
            }
            0xb32 | 0xb33 => {
                result[0] = i64::from(self.query(name)?.0[0] as u32);
                1
            }
            0x86a3 => {
                for (out, format) in result.iter_mut().zip(Self::COMPRESSED) {
                    *out = i64::from(format);
                }
                Self::COMPRESSED.len()
            }
            0xba6..=0xba8 | 0x84e3..=0x84e5 => {
                result = self.matrix_elements(name)?.map(|v| {
                    // Matrices use ordinary rounding, without color scaling.
                    (f64::from(v) + if v < 0. { -0.5 } else { 0.5 }) as i64
                });
                16
            }
            _ => {
                let (v, n) = self.query(name)?;
                for (dst, x) in result.iter_mut().zip(v) {
                    *dst = i64::from(x)
                }
                n
            }
        };
        Some((result, count))
    }

    pub fn integer_values(&mut self, name: u32) -> Option<([i32; 16], usize)> {
        // List names occupy all 32 bits. A GLint query keeps the bit
        // pattern, while wider and real-valued queries see unsigned names.
        if matches!(name, 0xb32 | 0xb33) {
            let mut values = [0; 16];
            values[0] = self.query(name)?.0[0];
            return Some((values, 1));
        }
        let (values, n) = self.integer64_values(name)?;
        Some((
            values.map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32),
            n,
        ))
    }

    // The transpose selectors read the same stack, including the active
    // server texture unit, and change only the order of the returned values.
    fn matrix_elements(&mut self, name: u32) -> Option<[f32; 16]> {
        let transpose = name >= 0x84e3;
        let slot = name - if transpose { 0x84e3 } else { 0xba6 };
        let index = if slot == 2 {
            2 + self.coordinate_unit()?
        } else {
            slot as usize
        };
        let matrix = &self.matrices[index];
        Some(core::array::from_fn(|i| {
            if transpose {
                matrix[i / 4][i % 4]
            } else {
                matrix[i % 4][i / 4]
            }
        }))
    }

    const COMPRESSED: [i32; 8] = [
        0x83f0, 0x83f1, 0x83f2, 0x83f3, 0x8c4c, 0x8c4d, 0x8c4e, 0x8c4f,
    ];

    // OpenGL 3.1 section 6.1.5. Keep the compatibility extension set
    // identical to glGetString(GL_EXTENSIONS), independent of the device.
    const EXTENSIONS: [&'static core::ffi::CStr; 2] =
        [c"GL_ARB_multitexture", c"GL_ARB_transpose_matrix"];

    pub fn indexed_string(&mut self, name: u32, index: u32) -> Option<&'static core::ffi::CStr> {
        if !self.outside() {
            return None;
        }
        if name != 0x1f03 {
            self.error(INVALID_ENUM);
            return None;
        }
        let value = Self::EXTENSIONS.get(index as usize).copied();
        if value.is_none() {
            self.error(INVALID_VALUE);
        }
        value
    }

    pub fn query(&mut self, name: u32) -> Option<([i32; 4], usize)> {
        if !self.outside() {
            return None;
        }
        let s = &self.state;
        let v = match name {
            0xb04..=0xb09 => {
                let (v, n) = self.raster_values(name)?;
                return Some((v.map(|x| LegacyParameter::integer(name, x)), n));
            }
            0xd16..=0xd17 => LegacyParameter::integer(name, self.zoom[(name - 0xd16) as usize]),
            0xb30 => self
                .recording
                .as_ref()
                .map_or(0, |l| 0x1300 + i32::from(l.execute)),
            0xb31 => i32::from(crate::display_list::MAX_NESTING),
            0xb32 => self.list_base as i32,
            0xb33 => self.recording.as_ref().map_or(0, |l| l.id as i32),
            0x8f9e => self.restart_index as i32,
            0x821d => Self::EXTENSIONS.len() as i32,
            0xd33 | 0x84f8 => texture::MAX_SIZE as i32,
            0x84e0 => 0x84c0 + self.textures.unit as i32,
            0x84e1 => 0x84c0 + self.client_unit as i32,
            0x84e2 | 0x8871 => FIXED_UNITS as i32,
            0x807a..=0x807c
            | 0x807e..=0x807f
            | 0x8081..=0x8083
            | 0x8088..=0x808a
            | 0x8896..=0x8898
            | 0x889a => self.array_query(name),
            0xba3..=0xba5 => {
                let index = if name == 0xba5 {
                    2 + self.coordinate_unit()?
                } else {
                    (name - 0xba3) as usize
                };
                1 + self.stacks[index].len() as i32
            }
            0xd36 | 0xd38 | 0xd39 => 32,
            0x8872 | 0x8b4d | 0x8b4c => crate::shader::TEXTURE_UNITS as i32,
            0x8869 => 16,
            0x8b49 => (crate::shader::VARYINGS * 4) as i32,
            0x8b4a | 0x8b4b => crate::shader::UNIFORM_COMPONENTS as i32,
            0x826e => crate::shader::UNIFORM_LOCATIONS as i32,
            0x8c80 => 4,
            0x8c8a => crate::shader::feedback::COMPONENTS as i32,
            0x8c8b => crate::shader::feedback::STREAMS as i32,
            0x8c8f => self.buffers.name(self.buffers.feedback) as i32,
            0x8e23..=0x8e25 | 0x8e70 | 0x8e71 => self.current_feedback_state(name)?,
            0x8a28 => self.buffers.name(self.buffers.uniform) as i32,
            0x90d3 => self.buffers.name(self.buffers.storage) as i32,
            0x90dd => crate::arrays::STORAGE_SLOTS as i32,
            0x90df => crate::arrays::STORAGE_ALIGNMENT as i32,
            0x92c1 => self.buffers.name(self.buffers.counter) as i32,
            0x92dc => crate::arrays::COUNTER_SLOTS as i32,
            0x8a2b | 0x8a2d => crate::shader::STAGE_BLOCKS as i32,
            0x8a2e => 2 * crate::shader::STAGE_BLOCKS as i32,
            0x8a2f => crate::arrays::UNIFORM_SLOTS as i32,
            0x8a30 => crate::shader::BLOCK_BYTES as i32,
            0x8a31 | 0x8a33 => {
                (crate::shader::UNIFORM_COMPONENTS
                    + crate::shader::STAGE_BLOCKS * crate::shader::BLOCK_BYTES / 4)
                    as i32
            }
            0x8a34 => crate::arrays::UNIFORM_ALIGNMENT as i32,
            0x90bc => crate::arrays::storage::ALIGNMENT as i32,
            0x8b8d => self.programs.current_id() as i32,
            0x82d9 => crate::arrays::vertex::MAX_RELATIVE as i32,
            0x82da => crate::arrays::vertex::MAX_BINDINGS as i32,
            0x82e5 => crate::arrays::vertex::MAX_STRIDE,
            0x85b5 => self.buffers.active.name as i32,
            0x8894 => self.buffers.name(self.buffers.array) as i32,
            0x8895 => self.buffers.name(self.buffers.active.element) as i32,
            0x8f36 => self.buffers.name(self.buffers.copy_read) as i32,
            0x8f37 => self.buffers.name(self.buffers.copy_write) as i32,
            0x8f43 => self.buffers.name(self.buffers.indirect) as i32,
            0x80ef => self.buffers.name(self.buffers.parameter) as i32,
            0x90ef => self.buffers.name(self.buffers.dispatch) as i32,
            0x90eb => crate::shader::compute::MAX_INVOCATIONS as i32,
            0x86a2 => Self::COMPRESSED.len() as i32,
            0x8824 => COLORS as i32,
            0xd3a => return Some(([4096, 4096, 0, 0], 2)),
            0x8ca6 => self.targets.draw as i32,
            0x8caa => self.targets.read as i32,
            0x8ca7 => self.targets.buffer_name() as i32,
            0x84e8 => texture::MAX_SIZE as i32,
            0x8cdf => super::framebuffer::COLORS as i32,
            0x8d57 | 0x910e | 0x910f => super::framebuffer::MAX_SAMPLES,
            0x8e59 => 1,
            0x9111 => i32::MAX,
            0x80a8 => i32::from(self.draw_samples() != 0),
            0x80a9 => self.draw_samples() as i32,
            0x80aa => (s.sample_coverage.0 + 0.5) as i32,
            0x80ab => s.sample_coverage.1 as i32,
            0xd52..=0xd57 => self.draw_bits(0x8212 + name - 0xd52),
            0xc33 | 0xc00 => 0,
            // Double-buffered RGBA mode with one user clip plane.
            0xc32 | 0xc31 | 0xd32 => 1,
            0xd31 => 8,
            0xb51 => self.lighting.local as i32,
            0xb52 => self.lighting.two_sided as i32,
            0xb54 => {
                if self.flat {
                    0x1d00
                } else {
                    0x1d01
                }
            }
            0xb55 => self.lighting.face as i32,
            0xb56 => self.lighting.track as i32,
            0xb65 => self.legacy.fog_mode() as i32,
            0xb53 | 0xb61..=0xb64 | 0xb66 => {
                let v = if name == 0xb53 {
                    &self.lighting.global[..]
                } else {
                    self.legacy.fog_values(name)
                };
                let mut out = [0; 4];
                for (dst, &x) in out.iter_mut().zip(v) {
                    *dst = LegacyParameter::integer(name, x);
                }
                return Some((out, v.len()));
            }
            0xba2 => return Some((self.viewport, 4)),
            0xc10 => return Some((s.scissor, 4)),
            0xba0 => 0x1700 + self.mode as i32,
            crate::texture::TEXTURE_BUFFER => self.buffers.name(self.buffers.texture) as i32,
            0x8c2b => crate::texture::buffer::MAX_TEXELS as i32,
            0x8c2c => self.textures.buffer_binding() as i32,
            0x919f => crate::texture::buffer::ALIGNMENT as i32,
            0x84f6 => self.textures.rect_binding() as i32,
            0x8068 => self.textures.line_binding() as i32,
            0x8069 => self.textures.binding() as i32,
            0x8919 => self.textures.bound_samplers[self.textures.unit] as i32,
            0x84fd => texture::samplers::MAX_BIAS,
            0x9104 => self.textures.multisample_binding() as i32,
            0xb72 => s.depth_mask as i32,
            0xb74 => s.depth_func as i32,
            0xb45 => s.cull as i32,
            0xb46 => s.front as i32,
            0xc01 => s.draw[0] as i32,
            0x8825..=0x882c => s.draw[(name - 0x8825) as usize] as i32,
            0xc02 => s.read as i32,
            0xbc1 => s.alpha.0 as i32,
            // Non-indexed queries read the state of draw buffer zero.
            0xbe0 => return self.indexed_query(0x80c8, 0),
            0xbe1 => return self.indexed_query(0x80c9, 0),
            0x80c8..=0x80cb | 0x8009 | 0x883d | 0xbe2 | 0xc23 => {
                return self.indexed_query(name, 0);
            }
            0x8005 => {
                return Some((
                    s.blend_color
                        .map(|v| (v as f64 * i32::MAX as f64 + 0.5) as i32),
                    4,
                ));
            }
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
            0x88ed => self.buffers.name(self.buffers.pack) as i32,
            0x88ef => self.buffers.name(self.buffers.unpack) as i32,
            0xd00..=0xd05 | 0x806b..=0x806c => self.pack.get(name),
            0xcf0..=0xcf5 | 0x806d..=0x806e => self.unpack.get(name),
            _ => self.enabled(name)? as i32,
        };
        Some(([v, 0, 0, 0], 1))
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

    pub fn double_values(&mut self, name: u32) -> Option<([f64; 16], usize)> {
        self.real_values(name, f64::from, |v| v as f64, i64::MAX as f64)
    }

    pub fn float_values(&mut self, name: u32) -> Option<([f32; 16], usize)> {
        self.real_values(name, |v| v, |v| v as f32, i64::MAX as f32)
    }

    // Preserve all integer bits when a double-precision query requests
    // names, masks or offsets. Matrix and conventional state use f32.
    fn real_values<T: Copy + Default>(
        &mut self,
        name: u32,
        float: impl Fn(f32) -> T,
        integer: impl Fn(i64) -> T,
        max_wait: T,
    ) -> Option<([T; 16], usize)> {
        if !self.outside() {
            return None;
        }
        let mut v = [T::default(); 16];
        let s = &self.state;
        let values: &[f32] = match name {
            0xba6..=0xba8 | 0x84e3..=0x84e5 => {
                return Some((self.matrix_elements(name)?.map(float), 16));
            }
            0xd16..=0xd17 => &[self.zoom[(name - 0xd16) as usize]],
            0xb00 => &[self.color[0], self.color[1], self.color[2], self.alpha],
            0xb02 => &self.normal,
            0xb03 => {
                let unit = self.coordinate_unit()?;
                &self.texcoord[unit]
            }
            0xb04..=0xb09 => {
                let (data, n) = self.raster_values(name)?;
                v[..4].copy_from_slice(&data.map(float));
                return Some((v, n));
            }
            0xb53 => &self.lighting.global,
            0xb61..=0xb64 | 0xb66 => self.legacy.fog_values(name),
            0xb21 => &[s.line],
            0xb12 | 0xb22 => &[1., 1.],
            0xb70 => &s.range,
            0xb73 => &[s.clear_z],
            0xbc2 => &[s.alpha.1],
            0x8005 => &s.blend_color,
            0x80aa => &[s.sample_coverage.0],
            0x9111 => {
                v[0] = max_wait;
                return Some((v, 1));
            }
            0xc22 => &self.clear,
            _ => {
                let (ints, n) = self.integer64_values(name)?;
                for i in 0..n {
                    v[i] = integer(ints[i])
                }
                return Some((v, n));
            }
        };
        for (dst, &src) in v.iter_mut().zip(values) {
            *dst = float(src);
        }
        Some((v, values.len()))
    }
}
