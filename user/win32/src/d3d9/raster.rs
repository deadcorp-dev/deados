//! Fixed-function vertex processing and rasterization on the CPU. Pixel
//! centers lie on integer coordinates and triangle edges follow the
//! top-left fill convention of the Direct3D 9 rasterization rules. One
//! texture stage feeds the alpha test, the blender and the color write
//! mask; there is no depth, stencil or fog stage.
use super::device::Device;
use super::resource::{Image, Level};
use super::*;
use crate::Rect;

const TOO_MANY_OPERATIONS: i32 = 0x8876081du32 as i32;
/// Sub-pixel precision of triangle setup.
const SUB: i64 = 256;
/// Clip-space guard band: |x| and |y| up to GUARD·w reach setup.
const GUARD: f32 = 3.0;

#[derive(Clone, Copy, Default)]
pub(super) struct Vertex {
    /// Clip-space position, or screen x, y, z and 1/w when pretransformed.
    p: [f32; 4],
    /// Diffuse B, G, R, A in 0..=255, matching the pixel word order.
    c: [f32; 4],
    t: [f32; 2],
}

#[derive(Clone, Copy)]
struct Screen {
    x: f32,
    y: f32,
    /// 1/w, for perspective-correct interpolation.
    q: f32,
    c: [f32; 4],
    t: [f32; 2],
}

/// Vertex stream zero of one draw. `vertices` bounds every fetch.
pub(super) struct Source {
    pub(super) data: *const u8,
    pub(super) stride: usize,
    pub(super) vertices: usize,
    pub(super) indices: *const u8,
    pub(super) wide: bool,
}

fn floor(v: f32) -> i32 {
    let i = v as i32;
    if (i as f32) > v { i - 1 } else { i }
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

/// Byte offsets of the elements the pipeline reads from an FVF vertex.
struct Format {
    pretransformed: bool,
    w: bool,
    diffuse: Option<usize>,
    texture: Option<(usize, usize)>,
    size: usize,
}

fn format(fvf: u32, set: u32) -> Result<Format, i32> {
    // Position, NORMAL, PSIZE, DIFFUSE, SPECULAR, TEXCOUNT, LASTBETA
    // flags and texture coordinate sizes.
    if fvf & !(0x400e | 0xf0 | 0xf00 | 0x1000 | 0x8000 | 0xffff_0000) != 0 {
        return Err(INVALID);
    }
    let position = fvf & 0x400e;
    let (mut size, pretransformed, w) = match position {
        0x002 => (12, false, false),
        0x004 => (16, true, false),
        // XYZB1-XYZB5: blend weights are ignored while VERTEXBLEND is off.
        0x006..=0x00e => (12 + 4 * ((position as usize - 4) / 2), false, false),
        0x4002 => (16, false, true),
        _ => return Err(INVALID),
    };
    if fvf & 0x10 != 0 {
        size += 12;
    }
    if fvf & 0x20 != 0 {
        size += 4;
    }
    let diffuse = (fvf & 0x40 != 0).then(|| {
        size += 4;
        size - 4
    });
    if fvf & 0x80 != 0 {
        size += 4;
    }
    let count = (fvf >> 8) & 0xf;
    if count > 8 {
        return Err(INVALID);
    }
    let mut texture = None;
    for i in 0..count {
        let components = match (fvf >> (16 + 2 * i)) & 3 {
            0 => 2,
            1 => 3,
            2 => 4,
            _ => 1,
        };
        if i == set {
            texture = Some((size, components));
        }
        size += 4 * components;
    }
    Ok(Format {
        pretransformed,
        w,
        diffuse,
        texture,
        size,
    })
}

unsafe fn fetch(source: &Source, format: &Format, index: usize, m: &Matrix) -> Vertex {
    unsafe {
        let base = source.data.add(index * source.stride);
        let f = |offset: usize| base.add(offset).cast::<f32>().read_unaligned();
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
            Some(offset) => {
                unpack(base.add(offset).cast::<u32>().read_unaligned()).map(|v| v as f32)
            }
            // A vertex without a diffuse color is opaque white.
            None => [255.0; 4],
        };
        let t = match format.texture {
            Some((offset, n)) => [f(offset), if n > 1 { f(offset + 4) } else { 0.0 }],
            None => [0.0; 2],
        };
        Vertex { p, c, t }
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

/// Validates one stage-0 operation. Supported operations match
/// D3DCAPS9.TextureOpCaps; arguments are DIFFUSE, CURRENT, TEXTURE and
/// TFACTOR with the COMPLEMENT and ALPHAREPLICATE modifiers.
fn stage(
    op: u32,
    a1: u32,
    a2: u32,
    bound: bool,
    op_error: i32,
    arg_error: i32,
) -> Result<Stage, i32> {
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
    let stage = Stage { op, a1, a2 };
    // A stage that reads a missing texture passes the current color
    // through. Wine's fixed-function pipeline does the same, matching
    // Windows drivers, and 2D presenters rely on it for untextured fills.
    if stage.reads_texture() && !bound {
        return Ok(PASS);
    }
    Ok(stage)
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
    color: Stage,
    alpha: Stage,
    texture: *const Image,
    /// Filters for minification and magnification.
    linear: [bool; 2],
    address: [u32; 2],
    border: u32,
    factor: [i32; 4],
    test: Option<(u32, i32)>,
    blend: Option<Blend>,
    mask: u32,
    copy: bool,
}

/// Validates the texture stage, sampler and render states that pixels
/// depend on, as ValidateDevice reports them.
pub(super) fn pixel_state(d: &Device) -> Result<Pixel, i32> {
    let (r, s, sampler) = (&d.state.render, &d.state.stage, &d.state.sampler[0]);
    let texture = d.textures[0];
    // MaxTextureBlendStages is one.
    if s[1][1] != 1 {
        return Err(TOO_MANY_OPERATIONS);
    }
    let bound = !texture.is_null();
    let (color, alpha) = if s[0][1] == 1 {
        (PASS, PASS)
    } else {
        (
            stage(
                s[0][1],
                s[0][2],
                s[0][3],
                bound,
                COLOR_OPERATION,
                COLOR_ARGUMENT,
            )?,
            stage(
                s[0][4],
                s[0][5],
                s[0][6],
                bound,
                ALPHA_OPERATION,
                ALPHA_ARGUMENT,
            )?,
        )
    };
    // RESULTARG TEMP, texture transforms and generated coordinates.
    if s[0][28] != 1 || s[0][24] != 0 || s[0][11] & 0xffff_0000 != 0 {
        return Err(INVALID);
    }
    let textured = color.reads_texture() || alpha.reads_texture();
    if textured {
        if !matches!(sampler[5], 1 | 2) || !matches!(sampler[6], 1 | 2) || sampler[7] > 2 {
            return Err(TEXTURE_FILTER);
        }
        // Address modes WRAP through BORDER; no sRGB reads or WRAP0.
        if !matches!(sampler[1], 1..=4)
            || !matches!(sampler[2], 1..=4)
            || sampler[11] != 0
            || r[128] != 0
        {
            return Err(INVALID);
        }
    }
    // Solid fill only; no fog, specular, stencil, vertex blending, user
    // clip planes or sRGB writes.
    if r[8] != 3 || [28, 29, 52, 151, 152, 167, 194].iter().any(|&i| r[i] != 0) {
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
    let copy = textured
        && color.copies()
        && alpha.copies()
        && test.is_none()
        && blend.is_none()
        && mask == u32::MAX;
    Ok(Pixel {
        color,
        alpha,
        texture: if textured {
            unsafe { &raw const (*texture).image }
        } else {
            ptr::null()
        },
        linear: [sampler[6] == 2, sampler[5] == 2],
        address: [sampler[1], sampler[2]],
        border: sampler[4],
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

fn compare(func: u32, value: i32, reference: i32) -> bool {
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
        p: core::array::from_fn(|i| l(a.p[i], b.p[i])),
        c: core::array::from_fn(|i| l(a.c[i], b.c[i])),
        t: core::array::from_fn(|i| l(a.t[i], b.t[i])),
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

struct Raster {
    pixel: Pixel,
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
    texels: *const u32,
    size: [i32; 2],
    texel_force: u32,
}

impl Raster {
    fn screen(&self, v: &Vertex) -> Screen {
        if self.pretransformed {
            return Screen {
                x: v.p[0],
                y: v.p[1],
                q: v.p[3],
                c: v.c,
                t: v.t,
            };
        }
        let q = 1.0 / v.p[3];
        Screen {
            x: self.origin[0] + (v.p[0] * q + 1.0) * self.half[0],
            y: self.origin[1] + (1.0 - v.p[1] * q) * self.half[1],
            q,
            c: v.c,
            t: v.t,
        }
    }

    unsafe fn texel(&self, x: i32, y: i32) -> u32 {
        let wrap = |mode: u32, i: i32, n: i32| -> Option<i32> {
            match mode {
                1 => Some(i.rem_euclid(n)),
                2 => {
                    let m = i.rem_euclid(2 * n);
                    Some(if m >= n { 2 * n - 1 - m } else { m })
                }
                3 => Some(i.clamp(0, n - 1)),
                _ => (0..n).contains(&i).then_some(i),
            }
        };
        let (Some(x), Some(y)) = (
            wrap(self.pixel.address[0], x, self.size[0]),
            wrap(self.pixel.address[1], y, self.size[1]),
        ) else {
            return self.pixel.border;
        };
        unsafe {
            *self
                .texels
                .add(y as usize * self.size[0] as usize + x as usize)
                | self.texel_force
        }
    }

    unsafe fn sample(&self, u: f32, v: f32, linear: bool) -> [i32; 4] {
        let (w, h) = (self.size[0] as f32, self.size[1] as f32);
        unsafe {
            if !linear {
                return unpack(self.texel(floor(u * w), floor(v * h)));
            }
            let (fu, fv) = (u * w - 0.5, v * h - 0.5);
            let (x, y) = (floor(fu), floor(fv));
            let ax = ((fu - x as f32) * 256.0) as i32;
            let ay = ((fv - y as f32) * 256.0) as i32;
            let t = [
                unpack(self.texel(x, y)),
                unpack(self.texel(x + 1, y)),
                unpack(self.texel(x, y + 1)),
                unpack(self.texel(x + 1, y + 1)),
            ];
            core::array::from_fn(|i| {
                let top = t[0][i] * (256 - ax) + t[1][i] * ax;
                let bottom = t[2][i] * (256 - ax) + t[3][i] * ax;
                (top * (256 - ay) + bottom * ay + (1 << 15)) >> 16
            })
        }
    }

    /// Shades, tests, blends and stores one pixel.
    unsafe fn shade(&self, target: *mut u32, diffuse: [i32; 4], u: f32, v: f32, linear: bool) {
        let p = &self.pixel;
        let texel = if p.texture.is_null() {
            [0; 4]
        } else {
            unsafe { self.sample(u, v, linear) }
        };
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
        let src = [
            operate(p.color.op, c1[0], c2[0], ca),
            operate(p.color.op, c1[1], c2[1], ca),
            operate(p.color.op, c1[2], c2[2], ca),
            operate(p.alpha.op, a1, a2, aa),
        ];
        if let Some((func, reference)) = p.test {
            if !compare(func, src[3], reference) {
                return;
            }
        }
        unsafe {
            let old = *target;
            let out = match p.blend {
                None => pack(src),
                Some(b) => {
                    // Targets without alpha read destination alpha as one.
                    let dst = unpack(old | self.force);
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
            };
            *target = ((out & p.mask) | (old & !p.mask)) | self.force;
        }
    }

    unsafe fn dot(&self, x: i32, y: i32, c: [f32; 4], t: [f32; 2]) {
        let [l, top, r, b] = self.clip;
        if x < l || x >= r || y < top || y >= b {
            return;
        }
        unsafe {
            let target = self.target.add(y as usize * self.pitch + x as usize);
            self.shade(target, c.map(channel), t[0], t[1], self.pixel.linear[1]);
        }
    }

    unsafe fn point(&self, v: &Vertex) {
        if !self.pretransformed && !(0..3).all(|plane| distance(plane, &v.p) >= 0.0) {
            return;
        }
        let s = self.screen(v);
        unsafe { self.dot(floor(s.x + 0.5), floor(s.y + 0.5), s.c, s.t) };
    }

    unsafe fn line(&self, a: &Vertex, b: &Vertex) {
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
            let uv = [
                l(sa.t[0], sb.t[0], sa.q, sb.q),
                l(sa.t[1], sb.t[1], sa.q, sb.q),
            ];
            unsafe { self.dot(x as i32, y as i32, c, uv) };
        }
    }

    unsafe fn triangle(&self, a: &Vertex, b: &Vertex, c: &Vertex, flat: &Vertex) {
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

    unsafe fn fill(&self, a: &Screen, b: &Screen, c: &Screen, flat: Option<[f32; 4]>) {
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

        // Attribute planes; perspective-correct unless 1/w is constant.
        let perspective = !(v[0].q == v[1].q && v[1].q == v[2].q);
        let attributes = |s: &Screen| -> [f32; 7] {
            let q = if perspective { s.q } else { 1.0 };
            [
                q,
                s.c[0] * q,
                s.c[1] * q,
                s.c[2] * q,
                s.c[3] * q,
                s.t[0] * q,
                s.t[1] * q,
            ]
        };
        let (fa, fb, fc) = (attributes(v[0]), attributes(v[1]), attributes(v[2]));
        let point = |q: (i64, i64)| (q.0 as f32 / SUB as f32, q.1 as f32 / SUB as f32);
        let ((ax, ay), (bx, by), (cx, cy)) = (point(p[0]), point(p[1]), point(p[2]));
        let det = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
        let mut dx = [0.0f32; 7];
        let mut dy = [0.0f32; 7];
        for k in 0..7 {
            dx[k] = ((fb[k] - fa[k]) * (cy - ay) - (fc[k] - fa[k]) * (by - ay)) / det;
            dy[k] = ((fc[k] - fa[k]) * (bx - ax) - (fb[k] - fa[k]) * (cx - ax)) / det;
        }

        let textured = !self.pixel.texture.is_null();
        let linear = textured && {
            let (w, h) = (self.size[0] as f32, self.size[1] as f32);
            let (q, u, t) = (fa[0], fa[5], fa[6]);
            let derivative = |d: &[f32; 7], k: usize, value: f32| {
                if perspective {
                    (d[k] - value / q * d[0]) / q
                } else {
                    d[k]
                }
            };
            let (ux, vx) = (derivative(&dx, 5, u) * w, derivative(&dx, 6, t) * h);
            let (uy, vy) = (derivative(&dy, 5, u) * w, derivative(&dy, 6, t) * h);
            let scale = (ux * ux + vx * vx).max(uy * uy + vy * vy);
            self.pixel.linear[if scale > 1.001 { 0 } else { 1 }]
        };
        let white = match flat {
            Some(color) => color == [255.0; 4],
            None => v.iter().all(|s| s.c == [255.0; 4]),
        };
        let fast = self.pixel.copy && white && !perspective && !linear;

        for y in top as i32..=bottom as i32 {
            let (mut left, mut right) = (self.clip[0], self.clip[2] - 1);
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
                    left = left.max(limit(-((-c).div_euclid(-SUB * e.dy))));
                }
            }
            if left > right {
                continue;
            }
            let (ox, oy) = (left as f32 - ax, y as f32 - ay);
            let f: [f32; 7] = core::array::from_fn(|k| fa[k] + dx[k] * ox + dy[k] * oy);
            unsafe {
                let row = self.target.add(y as usize * self.pitch);
                if fast {
                    let (w, h) = (self.size[0] as f32, self.size[1] as f32);
                    for x in left..=right {
                        let k = (x - left) as f32;
                        let u = (f[5] + dx[5] * k) * w;
                        let v = (f[6] + dx[6] * k) * h;
                        *row.add(x as usize) = self.texel(floor(u), floor(v)) | self.force;
                    }
                    continue;
                }
                for x in left..=right {
                    let k = (x - left) as f32;
                    let g = |i: usize| f[i] + dx[i] * k;
                    let inv = if perspective { 1.0 / g(0) } else { 1.0 };
                    let diffuse = match flat {
                        Some(color) => color.map(channel),
                        None => [
                            channel(g(1) * inv),
                            channel(g(2) * inv),
                            channel(g(3) * inv),
                            channel(g(4) * inv),
                        ],
                    };
                    self.shade(row.add(x as usize), diffuse, g(5) * inv, g(6) * inv, linear);
                }
            }
        }
    }

    unsafe fn primitives(&self, kind: u32, count: usize, v: &[Vertex]) {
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
pub(super) unsafe fn draw(this: *mut Device, kind: u32, count: u32, source: &Source) -> i32 {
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
        let d = &*this;
        let set = d.state.stage[0][11] & 0xffff;
        let format = match format(d.state.fvf, set) {
            Ok(format) => format,
            Err(e) => return e,
        };
        if format.size > source.stride {
            return INVALID;
        }
        let pixel = match pixel_state(d) {
            Ok(pixel) => pixel,
            Err(e) => return e,
        };
        let r = &d.state.render;
        // Lighting and point sprites or scaling are unsupported.
        if (r[137] != 0 && !format.pretransformed) || (kind == 1 && (r[156] != 0 || r[157] != 0)) {
            return INVALID;
        }
        if (*image).locked || (!pixel.texture.is_null() && (*pixel.texture).locked) {
            return INVALID;
        }
        let clip = bounds(d, &*image);
        let t = &d.state.transforms;
        let matrix = multiply(&multiply(&t[256], &t[2]), &t[3]);
        let v = d.state.viewport;
        let (texels, size, texel_force) = match pixel.texture.as_ref() {
            Some(texture) => (
                texture.pixels.as_ptr(),
                [texture.width as i32, texture.height as i32],
                Image::fill(texture.format),
            ),
            None => (ptr::null(), [1, 1], 0),
        };
        let raster = Raster {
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
            texels,
            size,
            texel_force,
            pixel,
        };

        let mut vertices = core::mem::take(&mut (*this).scratch);
        vertices.clear();
        if vertices.try_reserve(needed).is_err() {
            return MEMORY;
        }
        for i in 0..needed {
            let index = if source.indices.is_null() {
                i
            } else if source.wide {
                source.indices.cast::<u32>().add(i).read_unaligned() as usize
            } else {
                usize::from(source.indices.cast::<u16>().add(i).read_unaligned())
            };
            if index >= source.vertices {
                (*this).scratch = vertices;
                return INVALID;
            }
            vertices.push(fetch(source, &format, index, &matrix));
        }
        if clip[0] < clip[2] && clip[1] < clip[3] {
            raster.primitives(kind, count as usize, &vertices);
        }
        (*this).scratch = vertices;
    }
    OK
}

/// Clears the render target within the viewport and, when enabled, the
/// scissor rectangle. No depth-stencil surface exists to clear.
pub(super) unsafe fn clear(
    this: *mut Device,
    count: u32,
    rects: *const Rect,
    flags: u32,
    color: u32,
) -> i32 {
    // TARGET only; ZBUFFER and STENCIL need a depth-stencil surface.
    if flags & !1 != 0 || (count == 0) != rects.is_null() {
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
        let image = &mut *image;
        let mut apply = |r: [i32; 4]| {
            let area = [
                r[0].max(clip[0]),
                r[1].max(clip[1]),
                r[2].min(clip[2]),
                r[3].min(clip[3]),
            ];
            if area[0] < area[2] && area[1] < area[3] {
                fill(image, area.map(|v| v as u32), color);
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
