//! Fixed-function and programmable vertex processing and rasterization. Pixel
//! centers lie on integer coordinates and triangle edges follow the
//! top-left fill convention of the Direct3D 9 rasterization rules. The
//! fixed combiner or pixel shader feeds the alpha test, the blender and the color write
//! mask. Alpha rejection precedes depth and stencil writes.
use super::declaration::{Attribute, Format};
use super::device::Device;
use super::resource::{Image, Level, Resource};
use alloc::vec::Vec;
mod color;
pub(super) mod frames;
mod sampler;
#[cfg(target_arch = "x86")]
pub(super) mod vertex7;
use super::shader::Semantic;
use super::*;
use crate::Rect;
use sampler::{Sampler, Selection};

// One interpolated pair per direct read, in shader instruction order.
type Coordinates = [[f32; 2]; 2];

const TOO_MANY_OPERATIONS: i32 = 0x8876081du32 as i32;
/// Sub-pixel precision of triangle setup.
const SUB: i64 = 256;
/// Clip-space guard band: |x| and |y| up to GUARD·w reach setup.
const GUARD: f32 = 3.0;

#[derive(Clone, Copy, Default)]
pub(super) struct Vertex {
    /// Clip-space position, or screen x, y, z and 1/w when pretransformed.
    p: [f32; 4],
    fog: f32,
    /// Diffuse B, G, R, A in 0..=255, matching the pixel word order.
    c: [f32; 4],
    t: Coordinates,
}

#[derive(Clone, Copy)]
struct Screen {
    x: f32,
    y: f32,
    z: f32,
    /// 1/w, for perspective-correct interpolation.
    q: f32,
    fog: f32,
    c: [f32; 4],
    t: Coordinates,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Input {
    pub(super) data: *const u8,
    pub(super) stride: usize,
    pub(super) divisor: usize,
}

impl Input {
    pub(super) fn single(data: *const u8, stride: u32) -> [Self; STREAMS] {
        let mut streams = [Self::default(); STREAMS];
        streams[0] = Self {
            data,
            stride: stride as usize,
            divisor: 0,
        };
        streams
    }
}

/// All referenced streams are checked for the declared vertex window.
/// The user-pointer paths provide only stream zero.
pub(super) struct Source {
    pub(super) instance: usize,
    pub(super) streams: [Input; STREAMS],
    pub(super) vertices: usize,
    /// First permitted index. The data pointer already includes the
    /// signed base and this minimum, so no pointer before storage is needed.
    pub(super) minimum: usize,
    pub(super) indices: *const u8,
    pub(super) wide: bool,
}

impl Source {
    // All attribute extents have been validated by declaration creation.
    // The device checked the stream range and draw checked this index.
    unsafe fn attribute(&self, index: usize, location: Attribute) -> *const u8 {
        let stream = self.streams[location.stream];
        // Nonzero divisors have a window checked against the instance
        // count instead of the vertex count, including partial last groups.
        let index = if stream.divisor == 0 {
            index
        } else {
            self.instance / stream.divisor
        };
        unsafe { stream.data.add(stream.stride * index + location.offset) }
    }
}

fn floor(v: f32) -> i32 {
    let i = v as i32;
    if (i as f32) > v {
        i.saturating_sub(1)
    } else {
        i
    }
}
fn channel(v: f32) -> i32 {
    ((v + 0.5) as i32).clamp(0, 255)
}
/// a·b/255, rounded.
fn mul(a: i32, b: i32) -> i32 {
    let x = a * b + 128;
    (x + (x >> 8)) >> 8
}
fn unpack(word: u32) -> [i32; 4] {
    [
        (word & 0xff) as i32,
        ((word >> 8) & 0xff) as i32,
        ((word >> 16) & 0xff) as i32,
        (word >> 24) as i32,
    ]
}
fn pack(c: [i32; 4]) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16 | (c[3] as u32) << 24
}

/// Row-vector product a × b.
pub(super) fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut m = [[0.0f32; 4]; 4];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            *value = (0..4).map(|k| a.m[i][k] * b.m[k][j]).sum();
        }
    }
    Matrix { m }
}

/// Vertices that `count` primitives of `kind` consume.
pub(super) fn vertex_count(kind: u32, count: u32) -> Option<usize> {
    if count > 0x00ff_ffff {
        return None;
    }
    let n = count as usize;
    match kind {
        1 => Some(n),         // POINTLIST
        2 => Some(n * 2),     // LINELIST
        3 => Some(n + 1),     // LINESTRIP
        4 => Some(n * 3),     // TRIANGLELIST
        5 | 6 => Some(n + 2), // TRIANGLESTRIP, TRIANGLEFAN
        _ => None,
    }
}

/// Bind the shader inputs by semantic once per draw. Restrict outputs to
/// the color and 2D coordinate channels the rasterizer can interpolate.
fn vertex_layout(format: &Format, program: &shader::Program<true>, pixel: &Pixel) -> bool {
    let color = program.outputs[1];
    !format.pretransformed
        && (program.model3 || matches!(color, 0 | 15))
        && pixel
            .reads
            .iter()
            .flatten()
            .all(|r| program.outputs[2 + r.coord] & 3 == 3)
        && program.inputs.iter().flatten().all(|&input| match input {
            Semantic::Position => true,
            Semantic::Normal => format.normal.is_some(),
            Semantic::Color(0) => format.diffuse.is_some(),
            Semantic::Color(1) => format.specular.is_some(),
            Semantic::Texcoord(i) => format.texture[i as usize].is_some(),
            _ => false,
        })
}

/// The draw has checked the index range, stride and declaration. All
/// offsets and component counts come from that validated layout.
unsafe fn programmable(
    source: &Source,
    format: &Format,
    index: usize,
    program: &shader::Program<true>,
    constants: &shader::VertexConstants,
    sets: [usize; 2],
) -> Vertex {
    unsafe {
        let floats = |attribute: Attribute, n: usize| {
            let base = source.attribute(index, attribute);
            core::array::from_fn(|i| {
                if i < n {
                    base.add(4 * i).cast::<f32>().read_unaligned()
                } else if i == 3 {
                    1.0
                } else {
                    0.0
                }
            })
        };
        let [p, color, uv, other] = program.vertex(constants, |input| match input {
            Semantic::Position => floats(format.position, if format.w { 4 } else { 3 }),
            Semantic::Normal => floats(format.normal.unwrap(), 3),
            Semantic::Color(i) => {
                let offset = if i == 0 {
                    format.diffuse
                } else {
                    format.specular
                }
                .unwrap();
                let [b, g, r, a] = unpack(
                    source
                        .attribute(index, offset)
                        .cast::<u32>()
                        .read_unaligned(),
                );
                [r, g, b, a].map(|x| x as f32 / 255.0)
            }
            Semantic::Texcoord(i) => {
                let (offset, n) = format.texture[i as usize].unwrap();
                floats(offset, n)
            }
        });
        let [r, g, b, a] = color;
        let c = if program.outputs[1] == 0 {
            [255.0; 4]
        } else if program.model3 {
            // COLOR0 is an ordinary floating-point interpolator in SM3.
            [b, g, r, a].map(|x| x * 255.)
        } else {
            [b, g, r, a].map(|x| x.clamp(0.0, 1.0) * 255.0)
        };
        Vertex {
            fog: 1.0,
            p,
            c,
            t: sets.map(|i| {
                let v = [uv, other][i];
                [v[0], v[1]]
            }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lighting {
    Off,
    Cpu,
    Directional,
}

unsafe fn fetch(
    source: &Source,
    format: &Format,
    sets: [usize; 2],
    index: usize,
    m: &Matrix,
    state: &device::State,
    light: Lighting,
) -> Vertex {
    unsafe {
        let pos = source.attribute(index, format.position);
        let f = |offset: usize| pos.add(offset).cast::<f32>().read_unaligned();
        let (x, y, z) = (f(0), f(4), f(8));
        let p = if format.pretransformed {
            let rhw = f(12);
            [
                x,
                y,
                z,
                if rhw > 0.0 && rhw < f32::INFINITY {
                    rhw
                } else {
                    1.0
                },
            ]
        } else {
            let w = if format.w { f(12) } else { 1.0 };
            let m = &m.m;
            core::array::from_fn(|j| x * m[0][j] + y * m[1][j] + z * m[2][j] + w * m[3][j])
        };
        let c = match format.diffuse {
            Some(offset) => unpack(
                source
                    .attribute(index, offset)
                    .cast::<u32>()
                    .read_unaligned(),
            )
            .map(|v| v as f32),
            // A vertex without a diffuse color is opaque white.
            None => [255.0; 4],
        };
        let t = sets.map(|set| match format.texture.get(set).copied().flatten() {
            Some((attribute, n)) => {
                let uv = source.attribute(index, attribute).cast::<f32>();
                [
                    uv.read_unaligned(),
                    if n > 1 {
                        uv.add(1).read_unaligned()
                    } else {
                        0.0
                    },
                ]
            }
            None => [0.0; 2],
        });
        let r = &state.render;
        if format.pretransformed || (light == Lighting::Off && r[28] == 0) {
            return Vertex { p, c, t, fog: 1. };
        }
        let world = &state.transforms[256].m;
        let pos = core::array::from_fn(|j| {
            x * world[0][j] + y * world[1][j] + z * world[2][j] + world[3][j]
        });
        let c = if light != Lighting::Off {
            let normal = format.normal.map_or([0.; 3], |a| {
                source
                    .attribute(index, a)
                    .cast::<[f32; 3]>()
                    .read_unaligned()
            });
            if light == Lighting::Directional {
                // In the device stream this attribute carries the normal.
                // A fallback gathers the original inputs again with Cpu.
                let [x, y, z] = normal;
                return Vertex {
                    p,
                    c: [x, y, z, 0.],
                    t,
                    fog: 1.,
                };
            }
            let secondary = format.specular.map(|a| {
                unpack(source.attribute(index, a).cast::<u32>().read_unaligned()).map(|x| x as f32)
            });
            lighting::shade(state, pos, normal, format.diffuse.map(|_| c), secondary)
        } else {
            c
        };
        let fog = if r[28] != 0 {
            let view = &state.transforms[2].m;
            let depth =
                pos[0] * view[0][2] + pos[1] * view[1][2] + pos[2] * view[2][2] + view[3][2];
            let (start, end) = (f32::from_bits(r[36]), f32::from_bits(r[37]));
            ((end - depth.abs()) / (end - start)).clamp(0., 1.)
        } else {
            1.
        };
        Vertex { p, c, t, fog }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Stage {
    op: u32,
    a1: u32,
    a2: u32,
}
/// SELECTARG1(CURRENT): the stage passes its input through.
const PASS: Stage = Stage {
    op: 2,
    a1: 1,
    a2: 1,
};

impl Stage {
    fn reads_texture(&self) -> bool {
        self.op == 13 || self.a1 & 0xf == 2 || self.a2 & 0xf == 2
    }
    /// The result equals the texel when the diffuse color is white.
    fn copies(&self) -> bool {
        match self.op {
            2 => self.a1 == 2,
            3 => self.a2 == 2,
            4 => (self.a1 == 2 && self.a2 <= 1) || (self.a2 == 2 && self.a1 <= 1),
            _ => false,
        }
    }
}

/// Validates one fixed-function operation. Supported operations match
/// D3DCAPS9.TextureOpCaps; arguments are DIFFUSE, CURRENT, TEXTURE and
/// TFACTOR with the COMPLEMENT and ALPHAREPLICATE modifiers.
fn stage(op: u32, a1: u32, a2: u32, op_error: i32, arg_error: i32) -> Result<Stage, i32> {
    if !matches!(op, 1..=8 | 10..=14 | 16) {
        return Err(op_error);
    }
    if op == 1 {
        return Ok(PASS);
    }
    let a1 = if op == 3 { 1 } else { a1 };
    let a2 = if op == 2 { 1 } else { a2 };
    if (a1 & !0x30) > 3 || (a2 & !0x30) > 3 {
        return Err(arg_error);
    }
    Ok(Stage { op, a1, a2 })
}

#[derive(Clone, Copy)]
struct Blend {
    src: u32,
    dst: u32,
    op: u32,
    src_alpha: u32,
    dst_alpha: u32,
    op_alpha: u32,
}

/// Validated pixel pipeline state.
pub(super) struct Pixel {
    shader: *const shader::Shader<false>,
    color: Stage,
    alpha: Stage,
    second: Option<[Stage; 2]>,
    reads: [Option<shader::Read>; 2],
    samplers: [Sampler; 2],
    fog: bool,
    encode: bool,
    factor: [i32; 4],
    test: Option<(u32, i32)>,
    blend: Option<Blend>,
    mask: u32,
    copy: bool,
}

impl Pixel {
    fn precise(&self) -> bool {
        !self.shader.is_null() || self.second.is_some() || self.encode || self.samplers[0].decode
    }
}

/// Validates the texture stage, sampler and render states that pixels
/// depend on, as ValidateDevice reports them.
pub(super) fn pixel_state(d: &Device) -> Result<Pixel, i32> {
    let (r, s) = (&d.state.render, &d.state.stage);
    let mut stages = [[PASS; 2]; 2];
    let mut second = None;
    // SAFETY: the device owns the bound shaders throughout validation.
    let shader = unsafe { d.shader.as_ref() };
    let vertex = unsafe { d.vertex_shader.as_ref() };
    if vertex.is_some_and(|v| !v.value.bounded(&d.state.vertex_constants))
        || shader.is_some_and(|p| !p.value.bounded(&d.state.constants))
        || !shader::linked(
            vertex.map(|v| &v.value),
            shader.map(|p| &p.value),
            d.software,
        )
    {
        return Err(INVALID);
    }
    let mut reads = [None; 2];
    if let Some(shader) = shader {
        reads = shader.value.reads;
    } else {
        for (i, state) in s.iter().enumerate() {
            // Disabling COLOROP terminates the cascade. Later state,
            // including arguments and bound textures, is then irrelevant.
            if state[1] == 1 {
                break;
            }
            if i == stages.len() {
                return Err(TOO_MANY_OPERATIONS);
            }
            if state[28] != 1 {
                return Err(INVALID);
            }
            let color = stage(
                state[1],
                state[2],
                state[3],
                COLOR_OPERATION,
                COLOR_ARGUMENT,
            )?;
            let mut alpha = stage(
                state[4],
                state[5],
                state[6],
                ALPHA_OPERATION,
                ALPHA_ARGUMENT,
            )?;
            if d.textures[i].is_null() {
                if color.reads_texture() {
                    break;
                }
                if alpha.reads_texture() {
                    alpha = PASS;
                }
            }
            if color.reads_texture() || alpha.reads_texture() {
                reads[i] = Some(shader::Read { slot: i, coord: i });
            }
            stages[i] = [color, alpha];
            if i == 1 {
                second = Some(stages[i]);
            }
        }
    }
    let [color, alpha] = stages[0];
    let mut samplers = [Sampler::default(); 2];
    for (i, read) in reads.iter().enumerate() {
        let Some(read) = read else { continue };
        // The fixed-function path supports D3DTTFF_COUNT2 on 2D coordinates.
        let stage = &s[read.coord];
        if d.textures[read.slot].is_null()
            || r[128 + read.coord] != 0
            || (d.vertex_shader.is_null()
                && (!matches!(stage[24], 0 | 2) || stage[11] & 0xffff_0000 != 0))
        {
            return Err(INVALID);
        }
        samplers[i] = Sampler::new(&d.state.sampler[read.slot])?;
    }
    // SM3 implements fog in the shaders. Other paths support linear
    // vertex fog only, without table or range fog.
    let fog = r[28] != 0 && !shader.is_some_and(|p| p.value.model3);
    if fog
        && (r[35] != 0
            || r[140] != 3
            || r[48] != 0
            || r[36] == r[37]
            || shader.is_some()
            || !d.vertex_shader.is_null())
    {
        return Err(INVALID);
    }
    if r[8] != 3 || [29, 151, 152, 167].iter().any(|&i| r[i] != 0) {
        return Err(INVALID);
    }
    let test = if r[15] != 0 {
        if !matches!(r[25], 1..=8) {
            return Err(INVALID);
        }
        Some((r[25], (r[24] & 0xff) as i32))
    } else {
        None
    };
    let blend = if r[27] != 0 {
        let separate = r[206] != 0;
        let b = Blend {
            src: r[19],
            dst: r[20],
            op: r[171],
            src_alpha: if separate { r[207] } else { r[19] },
            dst_alpha: if separate { r[208] } else { r[20] },
            op_alpha: if separate { r[209] } else { r[171] },
        };
        let factors = [b.src, b.dst, b.src_alpha, b.dst_alpha];
        if !factors.iter().all(|f| (1..=10).contains(f))
            || !(1..=5).contains(&b.op)
            || !(1..=5).contains(&b.op_alpha)
        {
            return Err(INVALID);
        }
        // ONE, ZERO, ADD replaces the target.
        let replace = b.src == 2 && b.dst == 1 && b.op == 1;
        let replace_alpha = b.src_alpha == 2 && b.dst_alpha == 1 && b.op_alpha == 1;
        (!(replace && replace_alpha)).then_some(b)
    } else {
        None
    };
    let w = r[168];
    let mask = (if w & 1 != 0 { 0x00ff_0000 } else { 0 })
        | (if w & 2 != 0 { 0x0000_ff00 } else { 0 })
        | (if w & 4 != 0 { 0x0000_00ff } else { 0 })
        | (if w & 8 != 0 { 0xff00_0000 } else { 0 });
    let encode = r[194] != 0;
    let copy = !samplers[0].decode
        && !encode
        && shader.is_none()
        && second.is_none()
        && reads[0].is_some()
        && color.copies()
        && alpha.copies()
        && test.is_none()
        && blend.is_none()
        && mask == u32::MAX;
    Ok(Pixel {
        shader: d.shader,
        color,
        alpha,
        second,
        reads,
        samplers,
        fog,
        encode,
        factor: unpack(r[60]),
        test,
        blend,
        mask,
        copy,
    })
}

fn argument(arg: u32, diffuse: &[i32; 4], texel: &[i32; 4], factor: &[i32; 4]) -> [i32; 4] {
    let mut v = match arg & 0xf {
        0 | 1 => *diffuse, // CURRENT is the diffuse color at stage zero
        2 => *texel,
        _ => *factor,
    };
    if arg & 0x20 != 0 {
        v = [v[3]; 4];
    }
    if arg & 0x10 != 0 {
        v = v.map(|c| 255 - c);
    }
    v
}

fn operate(op: u32, a: i32, b: i32, alpha: i32) -> i32 {
    match op {
        2 => a,
        3 => b,
        4 => mul(a, b),
        5 => (2 * mul(a, b)).min(255),
        6 => (4 * mul(a, b)).min(255),
        7 => (a + b).min(255),
        8 => (a + b - 128).clamp(0, 255),
        10 => (a - b).max(0),
        11 => (a + b - mul(a, b)).min(255),
        // BLENDDIFFUSEALPHA, BLENDTEXTUREALPHA, BLENDFACTORALPHA and
        // BLENDCURRENTALPHA interpolate with the selected alpha.
        _ => (mul(a, alpha) + mul(b, 255 - alpha)).min(255),
    }
}

pub(super) fn compare(func: u32, value: i32, reference: i32) -> bool {
    match func {
        1 => false,
        2 => value < reference,
        3 => value == reference,
        4 => value <= reference,
        5 => value > reference,
        6 => value != reference,
        7 => value >= reference,
        _ => true,
    }
}

fn factor(kind: u32, src: &[i32; 4], dst: &[i32; 4], i: usize) -> i32 {
    match kind {
        1 => 0,
        2 => 255,
        3 => src[i],
        4 => 255 - src[i],
        5 => src[3],
        6 => 255 - src[3],
        7 => dst[3],
        8 => 255 - dst[3],
        9 => dst[i],
        _ => 255 - dst[i],
    }
}

fn combine(op: u32, s: i32, d: i32, fs: i32, fd: i32) -> i32 {
    match op {
        1 => (mul(s, fs) + mul(d, fd)).min(255),
        2 => (mul(s, fs) - mul(d, fd)).max(0),
        3 => (mul(d, fd) - mul(s, fs)).max(0),
        4 => s.min(d), // MIN and MAX ignore the blend factors.
        _ => s.max(d),
    }
}

fn distance(plane: usize, p: &[f32; 4]) -> f32 {
    match plane {
        0 => p[2],          // near: z >= 0
        1 => p[3] - p[2],   // far: z <= w
        2 => p[3] - 1.0e-5, // w > 0
        3 => p[0] + GUARD * p[3],
        4 => GUARD * p[3] - p[0],
        5 => p[1] + GUARD * p[3],
        _ => GUARD * p[3] - p[1],
    }
}
const PLANES: usize = 7;

fn mix(a: &Vertex, b: &Vertex, t: f32) -> Vertex {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Vertex {
        fog: l(a.fog, b.fog),
        p: core::array::from_fn(|i| l(a.p[i], b.p[i])),
        c: core::array::from_fn(|i| l(a.c[i], b.c[i])),
        t: core::array::from_fn(|i| core::array::from_fn(|j| l(a.t[i][j], b.t[i][j]))),
    }
}

fn inside(v: &Vertex) -> bool {
    (0..PLANES).all(|plane| distance(plane, &v.p) >= 0.0)
}

/// Sutherland-Hodgman clipping of one triangle against the view volume
/// and guard band. Each plane adds at most one vertex.
fn clip_polygon(triangle: [&Vertex; 3], out: &mut [Vertex; 12]) -> usize {
    let mut a = [Vertex::default(); 12];
    for (slot, v) in a.iter_mut().zip(triangle) {
        *slot = *v;
    }
    let mut n = 3;
    for plane in 0..PLANES {
        let mut m = 0;
        for i in 0..n {
            let (p, q) = (&a[i], &a[(i + 1) % n]);
            let (dp, dq) = (distance(plane, &p.p), distance(plane, &q.p));
            if dp >= 0.0 {
                out[m] = *p;
                m += 1;
            }
            if (dp >= 0.0) != (dq >= 0.0) {
                out[m] = mix(p, q, dp / (dp - dq));
                m += 1;
            }
        }
        if m < 3 {
            return 0;
        }
        a[..m].copy_from_slice(&out[..m]);
        n = m;
    }
    n
}

fn clip_segment(a: &Vertex, b: &Vertex) -> Option<(Vertex, Vertex)> {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for plane in 0..PLANES {
        let (da, db) = (distance(plane, &a.p), distance(plane, &b.p));
        if da < 0.0 && db < 0.0 {
            return None;
        }
        if da < 0.0 {
            t0 = t0.max(da / (da - db));
        } else if db < 0.0 {
            t1 = t1.min(da / (da - db));
        }
    }
    (t0 <= t1).then(|| (mix(a, b, t0), mix(a, b, t1)))
}

fn fixed(v: f32) -> i64 {
    // Pretransformed coordinates are unclipped; keep setup in range.
    i64::from(floor(v.clamp(-65536.0, 65536.0) * SUB as f32 + 0.5))
}

struct Edge {
    ax: i64,
    ay: i64,
    dx: i64,
    dy: i64,
    bias: i64,
}

fn edge(a: (i64, i64), b: (i64, i64)) -> Edge {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    // With the interior on the positive side, left edges rise and top
    // edges run right; samples exactly on other edges are excluded.
    let inclusive = dy < 0 || (dy == 0 && dx > 0);
    Edge {
        ax: a.0,
        ay: a.1,
        dx,
        dy,
        bias: if inclusive { 0 } else { -1 },
    }
}

struct Raster<'a> {
    depth: Option<depth::Depth<'a>>,
    fog_color: Option<[i32; 4]>,
    fog_plane: [f32; 3],
    z_range: [f32; 2],
    coverage: &'a mut deados_softgl::CoverageSource,
    samples: &'a mut u32,
    pixel: Pixel,
    constants: *const shader::PixelConstants,
    target: *mut u32,
    pitch: usize,
    /// Alpha forced on every store to an X8R8G8B8 target.
    force: u32,
    clip: [i32; 4],
    origin: [f32; 2],
    half: [f32; 2],
    pretransformed: bool,
    cull: u32,
    flat: bool,
    last_pixel: bool,
    textures: [Option<&'a Resource>; 2],
}

impl Raster<'_> {
    fn screen(&self, v: &Vertex) -> Screen {
        if self.pretransformed {
            return Screen {
                x: v.p[0],
                y: v.p[1],
                z: v.p[2],
                q: v.p[3],
                fog: v.fog,
                c: v.c,
                t: v.t,
            };
        }
        let q = 1.0 / v.p[3];
        Screen {
            x: self.origin[0] + (v.p[0] * q + 1.0) * self.half[0],
            y: self.origin[1] + (1.0 - v.p[1] * q) * self.half[1],
            z: self.z_range[0] + v.p[2] * q * self.z_range[1],
            q,
            fog: v.fog,
            c: v.c,
            t: v.t,
        }
    }

    fn fog_factor(&self, x: usize, y: usize) -> f32 {
        let [base, dx, dy] = self.fog_plane;
        (base + dx * x as f32 + dy * y as f32).clamp(0., 1.)
    }

    /// Shades, tests, blends and stores one pixel.
    #[inline]
    unsafe fn shade(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        diffuse: [f32; 4],
        uv: Coordinates,
        selection: [Selection; 2],
    ) {
        unsafe { self.shade_inner::<false>(x, y, z, ccw, diffuse, uv, selection) }
    }

    #[inline]
    unsafe fn shade_inner<const DEPTH_TESTED: bool>(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        diffuse: [f32; 4],
        uv: Coordinates,
        selection: [Selection; 2],
    ) {
        if self.pixel.precise() {
            let samples = core::array::from_fn(|i| {
                self.textures[i].map_or([0.; 4], |t| {
                    let [u, v] = uv[i];
                    selection[i].sample_color(t, &self.pixel.samplers[i], u, v)
                })
            });
            // SAFETY: the draw owns the same clipped sample as below.
            return unsafe {
                self.shade_color_inner::<DEPTH_TESTED>(x, y, z, ccw, diffuse, samples)
            };
        }
        let [u, v] = uv[0];
        let texel = self.textures[0].map_or([0; 4], |t| {
            selection[0].sample(t, &self.pixel.samplers[0], u, v)
        });
        // SAFETY: this is the same clipped sample and retained draw state.
        unsafe {
            self.shade_texel_inner::<DEPTH_TESTED>(x, y, z, ccw, diffuse.map(channel), texel);
        }
    }

    #[inline]
    unsafe fn shade_texel(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        diffuse: [i32; 4],
        texel: [i32; 4],
    ) {
        unsafe { self.shade_texel_inner::<false>(x, y, z, ccw, diffuse, texel) }
    }

    #[inline]
    unsafe fn shade_texel_inner<const DEPTH_TESTED: bool>(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        diffuse: [i32; 4],
        texel: [i32; 4],
    ) {
        let p = &self.pixel;
        let mut src = {
            let select = |op: u32| match op {
                13 => texel[3],
                14 => p.factor[3],
                _ => diffuse[3],
            };
            let c1 = argument(p.color.a1, &diffuse, &texel, &p.factor);
            let c2 = argument(p.color.a2, &diffuse, &texel, &p.factor);
            let a1 = argument(p.alpha.a1, &diffuse, &texel, &p.factor)[3];
            let a2 = argument(p.alpha.a2, &diffuse, &texel, &p.factor)[3];
            let (ca, aa) = (select(p.color.op), select(p.alpha.op));
            [
                operate(p.color.op, c1[0], c2[0], ca),
                operate(p.color.op, c1[1], c2[1], ca),
                operate(p.color.op, c1[2], c2[2], ca),
                operate(p.alpha.op, a1, a2, aa),
            ]
        };
        if let Some(color) = self.fog_color {
            let f = self.fog_factor(x, y);
            for k in 0..3 {
                src[k] = channel(color[k] as f32 + f * (src[k] - color[k]) as f32);
            }
        }
        // SAFETY: the caller has clipped the sample to the target.
        unsafe {
            self.output_inner::<DEPTH_TESTED>(x, y, z, ccw, src[3], |p, old| match p.blend {
                None => pack(src),
                Some(b) => {
                    let dst = unpack(old);
                    let mut c = [0; 4];
                    for i in 0..3 {
                        let (fs, fd) = (factor(b.src, &src, &dst, i), factor(b.dst, &src, &dst, i));
                        c[i] = combine(b.op, src[i], dst[i], fs, fd);
                    }
                    let (fs, fd) = (
                        factor(b.src_alpha, &src, &dst, 3),
                        factor(b.dst_alpha, &src, &dst, 3),
                    );
                    c[3] = combine(b.op_alpha, src[3], dst[3], fs, fd);
                    pack(c)
                }
            })
        }
    }

    #[inline]
    unsafe fn shade_color(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        diffuse: [f32; 4],
        samples: [[f32; 4]; 2],
    ) {
        unsafe { self.shade_color_inner::<false>(x, y, z, ccw, diffuse, samples) }
    }

    #[inline]
    unsafe fn shade_color_inner<const DEPTH_TESTED: bool>(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        diffuse: [f32; 4],
        samples: [[f32; 4]; 2],
    ) {
        // Interpolate before the shader, keeping fractional channels
        // through its texture products. Only the byte combiner needs
        // to round diffuse at the input.
        // SAFETY: the device lock pins both the shader and its constants.
        let shader = unsafe { self.pixel.shader.as_ref() };
        let diffuse = if shader.is_some_and(|p| p.value.model3) {
            diffuse.map(|v| v / 255.)
        } else {
            diffuse.map(|v| (v / 255.).clamp(0., 1.))
        };
        let src = if let Some(shader) = shader {
            shader
                .value
                .shade_linear(unsafe { &*self.constants }, diffuse, samples)
        } else {
            color::fixed(&self.pixel, diffuse, samples)
        };
        // SAFETY: the caller has clipped the sample to the target.
        unsafe { self.merge_color_inner::<DEPTH_TESTED>(x, y, z, ccw, src) }
    }

    #[inline]
    unsafe fn merge_color(&mut self, x: usize, y: usize, z: f32, ccw: bool, src: [f32; 4]) {
        unsafe { self.merge_color_inner::<false>(x, y, z, ccw, src) }
    }

    #[inline]
    unsafe fn merge_color_inner<const DEPTH_TESTED: bool>(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        src: [f32; 4],
    ) {
        let mut src = src.map(|v| v.clamp(0., 1.));
        if let Some(color) = self.fog_color {
            let f = self.fog_factor(x, y);
            for k in 0..3 {
                src[k] = f * src[k] + (1. - f) * color[k] as f32 / 255.;
            }
        }
        // SAFETY: the caller has clipped the sample to the target.
        unsafe {
            self.output_inner::<DEPTH_TESTED>(x, y, z, ccw, channel(src[3] * 255.), |p, old| {
                color::merge(p, old, src)
            })
        }
    }

    #[inline]
    unsafe fn output_inner<const DEPTH_TESTED: bool>(
        &mut self,
        x: usize,
        y: usize,
        z: f32,
        ccw: bool,
        alpha: i32,
        merge: impl FnOnce(&Pixel, u32) -> u32,
    ) {
        let p = &self.pixel;
        if let Some((func, reference)) = p.test {
            if !compare(func, alpha, reference) {
                return;
            }
        }
        if !DEPTH_TESTED
            && let Some(depth) = &mut self.depth
            && !depth.test(x, y, z, ccw)
        {
            return;
        }
        // Count surviving samples even when color writes are disabled.
        *self.samples = self.samples.wrapping_add(1);
        unsafe {
            let target = self.target.add(y * self.pitch + x);
            if p.blend.is_none() && p.mask == u32::MAX {
                *target = merge(p, self.force) | self.force;
            } else {
                let old = *target;
                // Targets without alpha read destination alpha as one.
                let out = merge(p, old | self.force);
                *target = ((out & p.mask) | (old & !p.mask)) | self.force;
            }
        }
    }

    unsafe fn dot(&mut self, x: i32, y: i32, z: f32, c: [f32; 4], t: Coordinates) {
        let [l, top, r, b] = self.clip;
        if x < l || x >= r || y < top || y >= b {
            return;
        }
        unsafe {
            self.shade(
                x as usize,
                y as usize,
                z,
                false,
                c,
                t,
                core::array::from_fn(|i| {
                    self.textures[i].map_or(Selection::default(), |t| {
                        self.pixel.samplers[i].select(t, 0.)
                    })
                }),
            );
        }
    }

    unsafe fn point(&mut self, v: &Vertex) {
        if !self.pretransformed && !(0..3).all(|plane| distance(plane, &v.p) >= 0.0) {
            return;
        }
        let s = self.screen(v);
        unsafe { self.dot(floor(s.x + 0.5), floor(s.y + 0.5), s.z, s.c, s.t) };
    }

    unsafe fn line(&mut self, a: &Vertex, b: &Vertex) {
        let flat = a.c;
        let (a, b) = if self.pretransformed {
            (*a, *b)
        } else {
            match clip_segment(a, b) {
                Some(segment) => segment,
                None => return,
            }
        };
        let (sa, sb) = (self.screen(&a), self.screen(&b));
        let (x0, y0) = (floor(sa.x + 0.5), floor(sa.y + 0.5));
        let (x1, y1) = (floor(sb.x + 0.5), floor(sb.y + 0.5));
        let (dx, dy) = (i64::from(x1) - i64::from(x0), i64::from(y1) - i64::from(y0));
        let steps = dx.abs().max(dy.abs());
        // D3DRS_LASTPIXEL decides whether the final pixel is drawn.
        let count = if self.last_pixel { steps + 1 } else { steps };
        for i in 0..count {
            let x = i64::from(x0) + (2 * dx * i + steps).div_euclid(2 * steps.max(1));
            let y = i64::from(y0) + (2 * dy * i + steps).div_euclid(2 * steps.max(1));
            let t = if steps == 0 {
                0.0
            } else {
                i as f32 / steps as f32
            };
            let q = sa.q + (sb.q - sa.q) * t;
            let l = |x: f32, y: f32, qx: f32, qy: f32| (x * qx + (y * qy - x * qx) * t) / q;
            let c = if self.flat {
                flat
            } else {
                core::array::from_fn(|k| l(sa.c[k], sb.c[k], sa.q, sb.q))
            };
            let uv = core::array::from_fn(|i| {
                core::array::from_fn(|j| l(sa.t[i][j], sb.t[i][j], sa.q, sb.q))
            });
            unsafe { self.dot(x as i32, y as i32, sa.z + (sb.z - sa.z) * t, c, uv) };
        }
    }

    unsafe fn triangle(&mut self, a: &Vertex, b: &Vertex, c: &Vertex, flat: &Vertex) {
        let color = self.flat.then_some(flat.c);
        unsafe {
            if self.pretransformed || (inside(a) && inside(b) && inside(c)) {
                self.fill(&self.screen(a), &self.screen(b), &self.screen(c), color);
                return;
            }
            let mut polygon = [Vertex::default(); 12];
            let n = clip_polygon([a, b, c], &mut polygon);
            if n < 3 {
                return;
            }
            let first = self.screen(&polygon[0]);
            for i in 1..n - 1 {
                self.fill(
                    &first,
                    &self.screen(&polygon[i]),
                    &self.screen(&polygon[i + 1]),
                    color,
                );
            }
        }
    }

    unsafe fn fill(&mut self, a: &Screen, b: &Screen, c: &Screen, flat: Option<[f32; 4]>) {
        let p = [
            (fixed(a.x), fixed(a.y)),
            (fixed(b.x), fixed(b.y)),
            (fixed(c.x), fixed(c.y)),
        ];
        let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[1].1 - p[0].1) * (p[2].0 - p[0].0);
        // Positive area is clockwise on screen.
        if area == 0 || (self.cull == 2 && area > 0) || (self.cull == 3 && area < 0) {
            return;
        }
        let (v, p) = if area > 0 {
            ([a, b, c], p)
        } else {
            ([a, c, b], [p[0], p[2], p[1]])
        };
        let min_y = p[0].1.min(p[1].1).min(p[2].1);
        let max_y = p[0].1.max(p[1].1).max(p[2].1);
        let top = i64::from(self.clip[1]).max(-((-min_y).div_euclid(SUB)));
        let bottom = i64::from(self.clip[3] - 1).min(max_y.div_euclid(SUB));
        if top > bottom {
            return;
        }
        let edges = [edge(p[0], p[1]), edge(p[1], p[2]), edge(p[2], p[0])];

        // D3D9 samples at integer coordinates. Translate the triangle
        // by half a pixel for a device testing half-integer centers.
        // Interpolation still uses the original D3D9 positions.
        let screen = p.map(|(x, y)| [x as f32 / SUB as f32 + 0.5, y as f32 / SUB as f32 + 0.5]);

        // Attribute planes; perspective-correct unless 1/w is constant.
        let perspective = !(v[0].q == v[1].q && v[1].q == v[2].q);
        let attributes = |s: &Screen| -> [f32; 10] {
            let q = if perspective { s.q } else { 1.0 };
            [
                q,
                s.c[0] * q,
                s.c[1] * q,
                s.c[2] * q,
                s.c[3] * q,
                s.t[0][0] * q,
                s.t[0][1] * q,
                s.t[1][0] * q,
                s.t[1][1] * q,
                // Post-divide depth varies linearly across screen space.
                s.z,
            ]
        };
        let (fa, fb, fc) = (attributes(v[0]), attributes(v[1]), attributes(v[2]));
        let point = |q: (i64, i64)| (q.0 as f32 / SUB as f32, q.1 as f32 / SUB as f32);
        let ((ax, ay), (bx, by), (cx, cy)) = (point(p[0]), point(p[1]), point(p[2]));
        let det = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
        if self.fog_color.is_some() {
            // Fog is linearly interpolated in screen space, independent of UVs.
            let (b, c) = (v[1].fog - v[0].fog, v[2].fog - v[0].fog);
            let x = (b * (cy - ay) - c * (by - ay)) / det;
            let y = (c * (bx - ax) - b * (cx - ax)) / det;
            self.fog_plane = [v[0].fog - ax * x - ay * y, x, y];
        }
        let mut dx = [0.0f32; 10];
        let mut dy = [0.0f32; 10];
        for k in 0..10 {
            dx[k] = ((fb[k] - fa[k]) * (cy - ay) - (fc[k] - fa[k]) * (by - ay)) / det;
            dy[k] = ((fc[k] - fa[k]) * (bx - ax) - (fb[k] - fa[k]) * (cx - ax)) / det;
        }

        let textured = self.pixel.reads.iter().any(Option::is_some);
        // The fixed-function combiner consumes byte-valued BGRA diffuse
        // samples. Keep combiner, alpha, depth and stencil state intact.
        if !perspective
            && flat.is_none()
            && !textured
            && self.pixel.shader.is_null()
            && let Some(shaded) = self.coverage.shade(
                screen,
                v.map(|s| {
                    let [b, g, r, a] = s.c;
                    [r, g, b, a].map(|c| c / 255.)
                }),
            )
        {
            let left =
                self.clip[0].max((p.iter().map(|v| v.0).min().unwrap().div_euclid(SUB)) as i32);
            let right = (self.clip[2] - 1)
                .min((p.iter().map(|v| v.0).max().unwrap().div_euclid(SUB)) as i32);
            for y in top as i32..=bottom as i32 {
                for x in left..=right {
                    let Some([r, g, b, a]) = shaded.color(x as usize, y as usize) else {
                        continue;
                    };
                    let diffuse = [b, g, r, a].map(|c| c * 255.);
                    let z = fa[9] + dx[9] * (x as f32 - ax) + dy[9] * (y as f32 - ay);
                    // SAFETY: the same render-target clip and pinned
                    // pipeline state as the software span below.
                    unsafe {
                        self.shade(
                            x as usize,
                            y as usize,
                            z,
                            area < 0,
                            diffuse,
                            [[0.; 2]; 2],
                            [Selection::default(); 2],
                        );
                    }
                }
            }
            return;
        }
        // Divide the homogeneous gradients at the sample. With constant
        // W the result can be reused across the entire triangle.
        let samplers = self.pixel.samplers;
        let textures = self.textures;
        let choose = |i: usize, [u, t]: [f32; 2], inv: f32| {
            let Some(texture) = textures[i] else {
                return Selection::default();
            };
            let squared = |d: &[f32; 10]| {
                let x = (d[5 + 2 * i] - u * d[0]) * inv * texture.image.width as f32;
                let y = (d[6 + 2 * i] - t * d[0]) * inv * texture.image.height as f32;
                x * x + y * y
            };
            samplers[i].select(texture, squared(&dx).max(squared(&dy)))
        };
        let selection: [Selection; 2] = core::array::from_fn(|i| choose(i, v[0].t[i], 1. / fa[0]));
        let varying = perspective
            && (0..2).any(|i| {
                let Some(texture) = textures[i] else {
                    return false;
                };
                if texture.last() > 0 && samplers[i].mip != 0 {
                    return true;
                }
                if samplers[i].linear[0] == samplers[i].linear[1] {
                    return false;
                }
                // With positive q, UV stays in the convex hull of the
                // vertex values. The norm of each gradient numerator is
                // convex in UV. Divide its vertex bounds by the smallest
                // q to prove magnification across the whole triangle.
                let q = v[0].q.min(v[1].q).min(v[2].q);
                q <= 0.
                    || v.iter()
                        .any(|s| choose(i, s.t[i], 1. / q).linear != samplers[i].linear[1])
            });
        let white = match flat {
            Some(color) => color == [255.0; 4],
            None => v.iter().all(|s| s.c == [255.0; 4]),
        };
        let copy = self.fog_color.is_none()
            && self.depth.is_none()
            && self.pixel.copy
            && white
            && !perspective;
        let fast = textures[0]
            .filter(|_| copy && !selection[0].linear && selection[0].fraction == 0.)
            .map(|texture| texture.image_at(selection[0].level));

        let lookup = |source: &mut deados_softgl::CoverageSource, i: usize| {
            selection[i].device(
                source,
                textures[i]?,
                &samplers[i],
                screen,
                v,
                i,
                self.pixel.precise(),
            )
        };
        let staged = if textures[0].is_none() || varying {
            None
        } else if textures[1].is_some() {
            self.coverage
                .sample_inputs([(0, 0), (1, 1)].into_iter(), lookup)
        } else {
            // The paired path can retire early once all point samplers
            // fail. Single reads still select independent linear filters
            // and report any compressed or sRGB fallback at the lookup.
            lookup(self.coverage, 0).and_then(|tile| deados_softgl::SampleTiles::single(0, tile))
        };
        // Lower again per draw so changes to device constants are visible.
        // SAFETY: both the program and the constant bank are pinned by the draw.
        let colors = if textured && !varying {
            self.coverage.pixel_colors(staged.as_ref(), || unsafe {
                self.pixel
                    .shader
                    .as_ref()?
                    .value
                    .pixel_expression(&*self.constants)
            })
        } else {
            None
        };
        if let Some(shaded) = staged.as_ref() {
            let left =
                self.clip[0].max((p.iter().map(|v| v.0).min().unwrap().div_euclid(SUB)) as i32);
            let right = (self.clip[2] - 1)
                .min((p.iter().map(|v| v.0).max().unwrap().div_euclid(SUB)) as i32);
            for y in top as i32..=bottom as i32 {
                for x in left..=right {
                    let attribute =
                        |i: usize| fa[i] + dx[i] * (x as f32 - ax) + dy[i] * (y as f32 - ay);
                    if let Some([r, g, b, a]) = colors
                        .as_ref()
                        .and_then(|c| c.color(x as usize, y as usize))
                    {
                        // SAFETY: only complete readbacks reach the output merger.
                        unsafe {
                            self.merge_color(
                                x as usize,
                                y as usize,
                                attribute(9),
                                area < 0,
                                [b, g, r, a],
                            )
                        };
                        continue;
                    }
                    if let Some([r, g, b, a]) = shaded.color(0, x as usize, y as usize) {
                        // SAFETY: the validated viewport clip bounds both axes.
                        unsafe {
                            let texel = [b, g, r, a].map(|v| channel(v * 255.));
                            if copy {
                                *self.samples = self.samples.wrapping_add(1);
                                *self.target.add(y as usize * self.pitch + x as usize) =
                                    pack(texel) | self.force;
                            } else {
                                let diffuse = flat.unwrap_or_else(|| {
                                    let w = if perspective { 1. / attribute(0) } else { 1. };
                                    core::array::from_fn(|i| attribute(i + 1) * w)
                                });
                                if self.pixel.precise() {
                                    self.shade_color(
                                        x as usize,
                                        y as usize,
                                        attribute(9),
                                        area < 0,
                                        diffuse,
                                        [
                                            [b, g, r, a],
                                            shaded
                                                .color(1, x as usize, y as usize)
                                                .map_or([0.; 4], |[r, g, b, a]| [b, g, r, a]),
                                        ],
                                    );
                                    continue;
                                }
                                self.shade_texel(
                                    x as usize,
                                    y as usize,
                                    attribute(9),
                                    area < 0,
                                    diffuse.map(channel),
                                    texel,
                                );
                            }
                        }
                    }
                }
            }
            return;
        }
        let mask = self.coverage.tile(screen);
        let early_depth = self.pixel.test.is_none() && self.depth.is_some();
        let has_tex1 = textures[1].is_some();
        let ccw = area < 0;
        for y in top as i32..=bottom as i32 {
            let (mut left, mut right) = (self.clip[0], self.clip[2] - 1);
            if let Some(tile) = &mask {
                let Some((lo, hi)) = tile.span(y as usize) else {
                    continue;
                };
                left = left.max(lo as i32);
                right = right.min(hi as i32);
            } else {
                let sy = i64::from(y) * SUB;
                for e in &edges {
                    let c = e.dx * (sy - e.ay) + e.dy * e.ax + e.bias;
                    let limit =
                        |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                    if e.dy == 0 {
                        if c < 0 {
                            left = i32::MAX;
                        }
                    } else if e.dy > 0 {
                        right = right.min(limit(c.div_euclid(SUB * e.dy)));
                    } else {
                        // c - dy * SUB * x >= 0 gives x >= ceil(-c / (-dy * SUB)).
                        left = left.max(limit(-c.div_euclid(-SUB * e.dy)));
                    }
                }
            }
            if left > right {
                continue;
            }
            let (ox, oy) = (left as f32 - ax, y as f32 - ay);
            let f: [f32; 10] = core::array::from_fn(|k| fa[k] + dx[k] * ox + dy[k] * oy);
            unsafe {
                let row = self.target.add(y as usize * self.pitch);
                if let Some(image) = fast {
                    *self.samples = self.samples.wrapping_add((right - left + 1) as u32);
                    let (w, h) = (image.width as f32, image.height as f32);
                    for x in left..=right {
                        let k = (x - left) as f32;
                        let u = (f[5] + dx[5] * k) * w;
                        let v = (f[6] + dx[6] * k) * h;
                        *row.add(x as usize) =
                            sampler::fetch(image, &samplers[0], floor(u), floor(v)) | self.force;
                    }
                    continue;
                }
                for x in left..=right {
                    let k = (x - left) as f32;
                    let g = |i: usize| f[i] + dx[i] * k;
                    let z = g(9);
                    if early_depth
                        && let Some(depth) = &mut self.depth
                        && !depth.test(x as usize, y as usize, z, ccw)
                    {
                        continue;
                    }
                    let inv = if perspective && (flat.is_none() || textured) {
                        1.0 / g(0)
                    } else {
                        1.0
                    };
                    let diffuse = flat.unwrap_or_else(|| core::array::from_fn(|i| g(i + 1) * inv));
                    let uv: Coordinates = if textured {
                        [
                            [g(5) * inv, g(6) * inv],
                            if has_tex1 {
                                [g(7) * inv, g(8) * inv]
                            } else {
                                [0.0, 0.0]
                            },
                        ]
                    } else {
                        [[0.0; 2]; 2]
                    };
                    let selected = if varying {
                        core::array::from_fn(|i| choose(i, uv[i], inv))
                    } else {
                        selection
                    };
                    if early_depth {
                        self.shade_inner::<true>(
                            x as usize, y as usize, z, ccw, diffuse, uv, selected,
                        );
                    } else {
                        self.shade_inner::<false>(
                            x as usize, y as usize, z, ccw, diffuse, uv, selected,
                        );
                    }
                }
            }
        }
    }

    unsafe fn primitives(&mut self, kind: u32, count: usize, v: &[Vertex]) {
        unsafe {
            match kind {
                1 => v.iter().for_each(|p| self.point(p)),
                2 => (0..count).for_each(|i| self.line(&v[2 * i], &v[2 * i + 1])),
                3 => (0..count).for_each(|i| self.line(&v[i], &v[i + 1])),
                4 => (0..count).for_each(|i| {
                    self.triangle(&v[3 * i], &v[3 * i + 1], &v[3 * i + 2], &v[3 * i])
                }),
                // Odd strip triangles reverse their first two vertices to
                // keep one winding; flat shading uses each triangle's first
                // vertex, and a fan's second.
                5 => (0..count).for_each(|i| {
                    if i % 2 == 0 {
                        self.triangle(&v[i], &v[i + 1], &v[i + 2], &v[i]);
                    } else {
                        self.triangle(&v[i + 1], &v[i], &v[i + 2], &v[i]);
                    }
                }),
                _ => (0..count).for_each(|i| self.triangle(&v[0], &v[i + 1], &v[i + 2], &v[i + 1])),
            }
        }
    }
}

/// Viewport ∩ render target ∩ scissor rectangle, as left, top, right,
/// bottom with exclusive ends.
unsafe fn bounds(d: &Device, image: &Image) -> [i32; 4] {
    let v = &d.state.viewport;
    let mut clip = [
        v.x as i32,
        v.y as i32,
        (v.x + v.width).min(image.width) as i32,
        (v.y + v.height).min(image.height) as i32,
    ];
    if d.state.render[174] != 0 {
        let s = &d.state.scissor;
        clip = [
            clip[0].max(s.left),
            clip[1].max(s.top),
            clip[2].min(s.right),
            clip[3].min(s.bottom),
        ];
    }
    clip
}

/// Draws `count` primitives. The caller holds the device lock.
pub(super) unsafe fn draw(
    this: *mut Device,
    kind: u32,
    count: u32,
    source: Source,
    instances: usize,
) -> i32 {
    unsafe { draw_with_format(this, kind, count, source, instances, None) }
}

// D3D7 buffers and strided arrays supply a per-draw layout without
// changing the implicit D3D8/9 stream bindings or vertex declaration.
unsafe fn draw_with_format(
    this: *mut Device,
    kind: u32,
    count: u32,
    mut source: Source,
    instances: usize,
    supplied: Option<(&Format, bool)>,
) -> i32 {
    let Some(needed) = vertex_count(kind, count) else {
        return INVALID;
    };
    if count == 0 {
        return OK;
    }
    if source.indices.is_null() && needed > source.vertices {
        return INVALID;
    }
    unsafe {
        let image = Level::image((*this).target);
        let target = (*image).pixels.as_mut_ptr();
        let pixel = match pixel_state(&*this) {
            Ok(pixel) => pixel,
            Err(e) => return e,
        };
        let bindings = pixel
            .reads
            .map(|r| r.map(|read| (*this).textures[read.slot]));
        // Validate both reads before generating mips or borrowing image
        // storage. Two reads may legally alias the same texture.
        if (*image).locked
            || bindings
                .iter()
                .flatten()
                .any(|&bound| bound == Level::resource((*this).target) || (*bound).locked())
        {
            return INVALID;
        }
        for (binding, sampler) in bindings.into_iter().zip(pixel.samplers) {
            if let Some(bound) = binding
                && sampler.mip != 0
                && !(*bound).generate(&mut (*this).coverage)
            {
                return INVALID;
            }
        }
        let d = &*this;
        let sets = pixel.reads.map(|read| match read {
            Some(r) if d.vertex_shader.is_null() => d.state.stage[r.coord][11] as usize,
            Some(r) => r.coord,
            None => 0,
        });
        let (format, allow_light) = match supplied {
            Some(pair) => pair,
            None => match d.declaration.as_ref() {
                Some(decl) => (&decl.value.format, true),
                None => return INVALID,
            },
        };
        let light = allow_light && d.state.render[137] != 0;
        if format.sizes[format.position.stream] == 0
            || format
                .sizes
                .iter()
                .zip(&source.streams)
                .any(|(&size, input)| {
                    size != 0
                        && (input.data.is_null() || (input.stride != 0 && size > input.stride))
                })
        {
            return INVALID;
        }
        let vertex = d.vertex_shader.as_ref().map(|shader| &shader.value);
        if vertex.is_some_and(|program| !vertex_layout(format, program, &pixel)) {
            return INVALID;
        }
        let r = &d.state.render;
        if (pixel.fog && (kind < 4 || format.pretransformed))
            || (kind == 1 && (r[156] != 0 || r[157] != 0))
        {
            return INVALID;
        }
        let clip = bounds(d, &*image);
        let t = &d.state.transforms;
        let matrix = if vertex.is_some() {
            Matrix::IDENTITY
        } else {
            multiply(&multiply(&t[256], &t[2]), &t[3])
        };
        let v = d.state.viewport;
        // A sampler slot need not equal its coordinate register. Apply
        // each fixed vertex transform to the selected set for that read.
        let mut transforms = [None; 2];
        if vertex.is_none() && !format.pretransformed {
            for (i, read) in pixel.reads.iter().enumerate() {
                if let Some(read) = read
                    && d.state.stage[read.coord][24] == 2
                {
                    if !matches!(format.texture.get(sets[i]), Some(Some((_, 2)))) {
                        return INVALID;
                    }
                    transforms[i] = Some(&t[16 + read.coord].m);
                }
            }
        }
        let mut vertices = core::mem::take(&mut (*this).scratch);
        vertices.clear();
        if vertices.try_reserve(needed).is_err() {
            (*this).scratch = vertices;
            return MEMORY;
        }
        // Process a whole primitive sequence per instance, preserving
        // draw order and limiting scratch storage to one sequence.
        // Copies of the raw device pointer and the read-only inputs, so
        // device and CPU rasterization can borrow the device meanwhile.
        let ordinary = if light { Lighting::Cpu } else { Lighting::Off };
        let gather = move |source: &Source, vertices: &mut Vec<Vertex>, mode: Lighting| -> bool {
            vertices.clear();
            for i in 0..needed {
                let index = if source.indices.is_null() {
                    i
                } else if source.wide {
                    source.indices.cast::<u32>().add(i).read_unaligned() as usize
                } else {
                    usize::from(source.indices.cast::<u16>().add(i).read_unaligned())
                };
                let index = index.wrapping_sub(source.minimum);
                if index >= source.vertices {
                    return false;
                }
                vertices.push(match vertex {
                    Some(program) => programmable(
                        source,
                        format,
                        index,
                        program,
                        &(*this).state.vertex_constants,
                        sets,
                    ),
                    None => {
                        let mut v =
                            fetch(source, format, sets, index, &matrix, &(*this).state, mode);
                        for (coord, transform) in v.t.iter_mut().zip(transforms) {
                            if let Some(uv) = transform {
                                // Two-component input extends to (u, v, 1, 0).
                                let [u, t] = *coord;
                                *coord = core::array::from_fn(|j| {
                                    u * uv[0][j] + t * uv[1][j] + uv[2][j]
                                });
                            }
                        }
                        v
                    }
                });
            }
            true
        };
        let drawn = clip[0] < clip[2] && clip[1] < clip[3];
        let mut first = 0;
        if drawn {
            (*Level::resource((*this).target)).frame = None;
        }
        if drawn
            && let Some(mut plan) =
                frames::plan(d, &pixel, format.pretransformed, kind, clip, bindings)
            && frames::begin(&mut *this, &mut plan)
        {
            let lights = if light && vertex.is_none() && format.normal.is_some() {
                plan.directional(
                    &(*this).state,
                    format.diffuse.is_some(),
                    format.specular.is_some(),
                )
            } else {
                None
            };
            let mode = if lights.is_some() {
                Lighting::Directional
            } else {
                ordinary
            };
            while first < instances {
                source.instance = first;
                if !gather(&source, &mut vertices, mode) {
                    (*this).scratch = vertices;
                    return INVALID;
                }
                if !frames::draw(
                    &mut *this,
                    &plan,
                    kind,
                    count as usize,
                    &vertices,
                    lights.as_ref(),
                ) {
                    break;
                }
                first += 1;
            }
            (*image).changed |= first != 0;
        }
        if first == instances {
            (*this).scratch = vertices;
            return OK;
        }
        if drawn
            && (!frames::demote(&mut *this)
                || bindings
                    .into_iter()
                    .zip(pixel.samplers)
                    .any(|(binding, sampler)| {
                        binding.is_some_and(|texture| {
                            let levels = if sampler.mip == 0 {
                                1
                            } else {
                                (*texture).last() + 1
                            };
                            !(*texture).snapshot_levels(levels)
                        })
                    }))
        {
            (*this).scratch = vertices;
            return DEVICE_LOST;
        }
        // The depth attachment is a separate, non-texturable resource
        // held by the device lock for the entire draw.
        let depth = if d.depth.is_null() || (r[7] == 0 && r[52] == 0) {
            None
        } else {
            let attachment = &mut *Level::image(d.depth);
            match depth::Depth::new(attachment, r, (*image).width, (*image).height) {
                Ok(z) => Some(z),
                Err(e) => {
                    (*this).scratch = vertices;
                    return e;
                }
            }
        };
        let mut raster = Raster {
            constants: &raw const (*this).state.constants,
            depth,
            fog_color: pixel.fog.then(|| unpack(r[34])),
            fog_plane: [1., 0., 0.],
            z_range: [v.min_z, v.max_z - v.min_z],
            coverage: &mut (*this).coverage,
            samples: &mut (*this).samples,
            target,
            pitch: (*image).width as usize,
            force: Image::fill((*image).format),
            clip,
            origin: [v.x as f32, v.y as f32],
            half: [v.width as f32 / 2.0, v.height as f32 / 2.0],
            pretransformed: format.pretransformed,
            cull: r[22],
            flat: r[9] == 1,
            last_pixel: r[16] != 0,
            textures: bindings.map(|binding| binding.map(|ptr| &*ptr)),
            pixel,
        };

        for instance in first..instances {
            source.instance = instance;
            if !gather(&source, &mut vertices, ordinary) {
                (*this).scratch = vertices;
                return INVALID;
            }
            if drawn {
                (*image).changed = true;
                raster.primitives(kind, count as usize, &vertices);
            }
        }
        (*this).scratch = vertices;
    }
    OK
}

/// Clears the render target within the viewport and, when enabled, the
/// scissor rectangle. Validate all attachments before modifying any.
pub(super) unsafe fn clear(
    this: *mut Device,
    count: u32,
    rects: *const Rect,
    flags: u32,
    color: u32,
    z: f32,
    stencil: u32,
) -> i32 {
    if flags & !7 != 0 || (count == 0) != rects.is_null() {
        return INVALID;
    }
    if flags == 0 {
        return OK;
    }
    unsafe {
        let image = Level::image((*this).target);
        if (*image).locked {
            return INVALID;
        }
        let clip = bounds(&*this, &*image);
        if flags & 1 != 0 {
            (*Level::resource((*this).target)).frame = None;
        }
        let mut areas = Vec::new();
        if areas.try_reserve(count.max(1) as usize).is_ok() {
            let mut add = |r: [i32; 4]| {
                let area = [
                    r[0].max(clip[0]),
                    r[1].max(clip[1]),
                    r[2].min(clip[2]),
                    r[3].min(clip[3]),
                ];
                if area[0] < area[2] && area[1] < area[3] {
                    areas.push(area);
                }
            };
            if rects.is_null() {
                add(clip);
            } else {
                for i in 0..count as usize {
                    let r = rects.add(i).read_unaligned();
                    add([r.left, r.top, r.right, r.bottom]);
                }
            }
            if areas.is_empty() {
                return OK;
            }
            if frames::clear(&mut *this, &areas, flags, color, z, stencil) {
                (*image).changed |= flags & 1 != 0;
                return OK;
            }
        }
        if !frames::demote(&mut *this) {
            return DEVICE_LOST;
        }
        let image = &mut *image;
        let mut attachment = if flags & 6 != 0 {
            if (*this).depth.is_null() {
                return INVALID;
            }
            let ds = &mut *Level::image((*this).depth);
            if ds.locked
                || ds.width < image.width
                || ds.height < image.height
                || (flags & 4 != 0 && ds.format != FMT_D24S8)
            {
                return INVALID;
            }
            Some(ds)
        } else {
            None
        };
        let color = if flags & 1 != 0 && (*this).state.render[194] != 0 {
            color::pack(color::unpack(color, false), true)
        } else {
            color
        };
        let mut apply = |r: [i32; 4]| {
            let area = [
                r[0].max(clip[0]),
                r[1].max(clip[1]),
                r[2].min(clip[2]),
                r[3].min(clip[3]),
            ];
            if area[0] < area[2] && area[1] < area[3] {
                let area = area.map(|v| v as u32);
                if flags & 1 != 0 {
                    fill(image, area, color);
                }
                if let Some(ds) = attachment.as_deref_mut() {
                    depth::clear(ds, area, flags, z, stencil);
                }
            }
        };
        if rects.is_null() {
            apply(clip);
        } else {
            for i in 0..count as usize {
                let r = rects.add(i).read_unaligned();
                apply([r.left, r.top, r.right, r.bottom]);
            }
        }
    }
    OK
}

/// Fills `area` (left, top, right, bottom) with a D3DCOLOR value.
pub(super) fn fill(image: &mut Image, area: [u32; 4], color: u32) {
    image.changed = true;
    let value = color | Image::fill(image.format);
    let width = image.width as usize;
    for y in area[1] as usize..area[3] as usize {
        image.pixels[y * width + area[0] as usize..y * width + area[2] as usize].fill(value);
    }
}

/// Scales `from` of `source` onto `to` of `target` with point or bilinear
/// filtering, sampling at texel centers.
pub(super) fn stretch(
    source: &Image,
    from: [u32; 4],
    target: &mut Image,
    to: [u32; 4],
    linear: bool,
) {
    target.changed = true;
    let (fw, fh) = (u64::from(from[2] - from[0]), u64::from(from[3] - from[1]));
    let (tw, th) = (u64::from(to[2] - to[0]), u64::from(to[3] - to[1]));
    let force = Image::fill(target.format) | Image::fill(source.format);
    let (sw, dw) = (source.width as usize, target.width as usize);
    let at = |x: u64, y: u64| source.pixels[y as usize * sw + x as usize];
    let same = fw == tw && fh == th;
    for y in 0..th {
        let row = (u64::from(to[1]) + y) as usize * dw + to[0] as usize;
        if !linear || same {
            let sy = u64::from(from[1]) + (2 * y + 1) * fh / (2 * th);
            for x in 0..tw {
                let sx = u64::from(from[0]) + (2 * x + 1) * fw / (2 * tw);
                target.pixels[row + x as usize] = at(sx, sy) | force;
            }
            continue;
        }
        // 16.16 source position of the destination texel center.
        let position = |i: u64, n: u64, m: u64, base: u32| -> (u64, u64, u64) {
            let p = (((2 * i + 1) * m) << 16) / (2 * n);
            let p = p.saturating_sub(1 << 15);
            let whole = (p >> 16).min(m - 1);
            let next = (whole + 1).min(m - 1);
            (
                u64::from(base) + whole,
                u64::from(base) + next,
                if whole == m - 1 { 0 } else { (p >> 8) & 0xff },
            )
        };
        let (y0, y1, ay) = position(y, th, fh, from[1]);
        for x in 0..tw {
            let (x0, x1, ax) = position(x, tw, fw, from[0]);
            let t = [
                unpack(at(x0, y0)),
                unpack(at(x1, y0)),
                unpack(at(x0, y1)),
                unpack(at(x1, y1)),
            ];
            let (ax, ay) = (ax as i32, ay as i32);
            let c: [i32; 4] = core::array::from_fn(|i| {
                let top = t[0][i] * (256 - ax) + t[1][i] * ax;
                let bottom = t[2][i] * (256 - ax) + t[3][i] * ax;
                (top * (256 - ay) + bottom * ay + (1 << 15)) >> 16
            });
            target.pixels[row + x as usize] = pack(c) | force;
        }
    }
}
