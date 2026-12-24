//! Sandy Bridge (graphics version 6) render-engine encoder for device
//! frames. SNB PRM vol. 2 part 1 (3D pipeline), vol. 4 part 1 (shared
//! functions). Layouts are cross-checked against Mesa's gen60.xml and the
//! crocus driver (MIT), including its Sandy Bridge flush workarounds.
//!
//! The vertex shader is disabled: vertex fetch writes a VUE of header,
//! clip position, color and STRQ, and the clipper, viewport transform and
//! rasterizer run as fixed functions. One fixed SIMD16 fragment program per
//! combine mode interpolates with the payload barycentrics.
mod eu;
pub mod ring;

use super::{Batch, Object, Space};
use crate::graphics::frame::{Command, State, half_bits};
use deados_abi::graphics::frame as f;
use eu::{Asm, g, m, null, scalar};

/// Fragment program i starts at i * PROGRAM_STRIDE: every combine mode,
/// then each again with fog.
pub const PROGRAM_STRIDE: u32 = 1024;
const PROGRAMS: u32 = 2 * f::COMBINES;
pub const PROGRAM_BYTES: usize = (PROGRAMS * PROGRAM_STRIDE).div_ceil(4096) as usize * 4096;
const _: () = assert!(PROGRAMS * PROGRAM_STRIDE <= PROGRAM_BYTES as u32);

const B8G8R8A8_UNORM: u32 = 192;
const R8G8B8A8_UNORM: u32 = 199;
const R32G32B32A32_FLOAT: u32 = 0;
const TRIANGLE_WORDS: usize = 3 * f::VERTEX_WORDS;
/// Words any state change can take, commands and state together.
const STATE_BUDGET: usize = 240;
/// Vertex elements, vertex buffer and primitive commands, plus alignment.
const DRAW_WORDS: usize = 9 + 11 + 16;

const ONE: u32 = 0x3f80_0000;
const HALF: u32 = 0x3f00_0000;

// PIPE_CONTROL DW1 flags (SNB PRM vol. 2 part 1, 1.7.4).
const DEPTH_FLUSH: u32 = 1;
const SCOREBOARD: u32 = 1 << 1;
const STATE_INVALIDATE: u32 = 1 << 2;
const CONSTANT_INVALIDATE: u32 = 1 << 3;
const VF_INVALIDATE: u32 = 1 << 4;
const TEXTURE_INVALIDATE: u32 = 1 << 10;
const INSTRUCTION_INVALIDATE: u32 = 1 << 11;
const RT_FLUSH: u32 = 1 << 12;
const DEPTH_STALL: u32 = 1 << 13;
const WRITE_IMMEDIATE: u32 = 1 << 14;
const TLB_INVALIDATE: u32 = 1 << 18;
const CS_STALL: u32 = 1 << 20;

// WM payload: R0 header, R1 subspan positions, R2:R5 perspective
// barycentrics, then the plane setup for color (attribute 0) and STRQ.
// Fog programs receive one pushed register, the fog color, at R6 and
// their setup one register later (Mesa elk_fs assign_urb_setup).
const BARY: u32 = 2;
const SETUP: u32 = 6;
/// Interpolated S, T and Q and 1/Q, in register pairs. They start after
/// the setup data, which ends at R10 when the fog color is pushed.
const COORDS: u32 = 12;
const TEXEL: u32 = 20;
const COLOR: u32 = 30;
const TEMP: u32 = 40;
const RESULT: u32 = 50;
const FOG: u32 = 60;
// Color and STRQ setup take two registers each, after the fog color.
const _: () = assert!(SETUP + 1 + 4 <= COORDS && COORDS + 8 <= TEXEL);

/// Linear color rows. Render targets need 64-byte pitch alignment.
pub fn color_pitch(width: u32) -> u32 {
    (width * 4).next_multiple_of(64)
}

/// Y-major tiled D32_FLOAT: 128-byte by 32-row tiles.
pub fn depth_pitch(width: u32) -> u32 {
    (width * 4).next_multiple_of(128)
}

pub fn depth_rows(height: u32) -> u32 {
    height.next_multiple_of(32)
}

/// Byte offset of byte `x` in row `y` of a Y-major tiled surface,
/// before any bit-6 address swizzling.
pub fn y_tiled(x: u32, y: u32, pitch: u32) -> u32 {
    let tile = (y / 32) * (pitch / 128) + x / 128;
    tile * 4096 + (x % 128 / 16) * 512 + (y % 32) * 16 + x % 16
}

/// Linear texture with every level in the MIPLAYOUT_BELOW arrangement,
/// horizontal alignment 4 and vertical alignment 2 (SNB PRM vol. 1
/// part 1, 2D surfaces; Mesa ISL's gfx4 2D layout).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub pitch: u32,
    pub rows: u32,
    pub origins: [[u32; 2]; f::MAX_LEVELS as usize],
}

impl Layout {
    pub fn new(width: u32, height: u32, levels: u32) -> Self {
        let size = |n: u32, l: u32| (n >> l).max(1);
        let wa = |l| size(width, l).next_multiple_of(4);
        let ha = |l| size(height, l).next_multiple_of(2);
        let mut origins = [[0; 2]; f::MAX_LEVELS as usize];
        let (mut x, mut y) = (0, 0);
        let mut right = wa(0);
        let mut bottom = ha(0);
        for l in 1..levels {
            if l - 1 == 1 {
                x += wa(1);
            } else {
                y += ha(l - 1);
            }
            origins[l as usize] = [x, y];
            right = right.max(x + wa(l));
            bottom = bottom.max(y + ha(l));
        }
        Self {
            pitch: (right * 4).next_multiple_of(64),
            rows: bottom,
            origins,
        }
    }

    /// Byte offset of a level's first texel.
    pub fn offset(&self, level: u32) -> u32 {
        let [x, y] = self.origins[level as usize];
        y * self.pitch + x * 4
    }

    pub fn bytes(&self) -> u32 {
        self.pitch * self.rows
    }
}

/// round(v * 255) for binary32 v in [0, 1], without the FPU.
fn unorm8(bits: u32) -> u32 {
    let e = (bits >> 23) & 255;
    let shift = 150u32.saturating_sub(e);
    if e == 0 || shift > 40 {
        return 0;
    }
    let v = u64::from((bits & 0x7f_ffff) | 0x80_0000) * 255;
    ((v + (1 << (shift - 1))) >> shift) as u32
}

/// Nearest binary32 for a binary64 in [0, 1]. Values below the binary32
/// normal range become zero.
fn narrow(lo: u32, hi: u32) -> u32 {
    let bits = u64::from(hi) << 32 | u64::from(lo);
    let e = ((bits >> 52) & 0x7ff) as i32 - 1023 + 127;
    if e <= 0 {
        return 0;
    }
    let mantissa = bits & ((1 << 52) - 1);
    let mut r = (e as u64) << 23 | mantissa >> 29;
    let rest = mantissa & ((1 << 29) - 1);
    if rest > 1 << 28 || (rest == 1 << 28 && r & 1 != 0) {
        r += 1;
    }
    r as u32
}

/// 2v for a finite binary32, saturating at the largest finite value.
fn twice(bits: u32) -> u32 {
    let sign = bits & 0x8000_0000;
    match (bits >> 23) & 255 {
        0 => sign | (bits & 0x7f_ffff) << 1,
        254.. => sign | 0x7f7f_ffff,
        _ => bits + (1 << 23),
    }
}

/// num / den as binary32, rounded toward zero. Both are nonzero.
fn ratio(num: u32, den: u32) -> u32 {
    let q = (u64::from(num) << 32) / u64::from(den);
    let top = 63 - q.leading_zeros();
    let mantissa = if top >= 23 {
        q >> (top - 23)
    } else {
        q << (23 - top)
    };
    (top + 127 - 32) << 23 | (mantissa as u32 & 0x7f_ffff)
}

/// Write every fixed fragment program.
pub fn programs(out: &mut [u32]) {
    let stride = PROGRAM_STRIDE as usize / 4;
    for program in 0..PROGRAMS {
        let start = program as usize * stride;
        let a = &mut Asm::new(&mut out[start..start + stride]);
        fragment(a, program % f::COMBINES, program >= f::COMBINES);
    }
}

fn fragment(a: &mut Asm<'_>, combine: u32, fog: bool) {
    let bary = g(BARY);
    let setup = SETUP + u32::from(fog);
    let color_setup = |c: u32| scalar(setup + c / 2, c % 2 * 4);
    let texcoord = |c: u32| scalar(setup + 2 + c / 2, c % 2 * 4);
    let texel = |c: u32| g(TEXEL + 2 * c);
    let color = |c: u32| g(COLOR + 2 * c);
    // Message registers cannot be read back: fog starts from GRFs.
    let out = |c: u32| if fog { g(RESULT + 2 * c) } else { m(2 + 2 * c) };
    let temp = g(TEMP);
    let pair = f::texture_pair(combine);
    if pair {
        // SNB PRM volume 4 part 1, sampler message descriptor.
        // Bits 7:0 select surfaces 1 and 2, bits 11:8 samplers 0 and 1.
        for (i, dst) in [TEXEL, COLOR].into_iter().enumerate() {
            for j in 0..2 {
                let coord = g(COORDS + 2 * j);
                a.pln(false, coord, texcoord(2 * i as u32 + j), bary);
                a.mov(false, m(2 + 2 * j), coord);
            }
            let descriptor = (eu::SAMPLE + i as u32) | (i as u32) << 8;
            a.send(eu::SAMPLER, g(dst), 2, descriptor);
        }
    } else if f::samples_texture(combine) {
        // Perspective-correct S, T and Q, then TXP: U = S/Q, V = T/Q.
        let [s, t, q, inverse] = [0, 2, 4, 6].map(|n| COORDS + n);
        a.pln(false, g(s), texcoord(0), bary);
        a.pln(false, g(t), texcoord(1), bary);
        a.pln(false, g(q), texcoord(3), bary);
        a.inv(inverse, q);
        a.mul(false, m(2), g(s), g(inverse));
        a.mul(false, m(4), g(t), g(inverse));
        a.send(eu::SAMPLER, g(TEXEL), 2, eu::SAMPLE);
    }
    if !pair && combine != f::COMBINE_REPLACE {
        for c in 0..4 {
            a.pln(true, color(c), color_setup(c), bary);
        }
    }
    match combine {
        f::COMBINE_COLOR => (0..4).for_each(|c| a.mov(false, out(c), color(c))),
        f::COMBINE_PRODUCT => {
            // STRQ carries the second color. Use its four planes directly
            // without projective division or a sampler message.
            for c in 0..4 {
                a.pln(false, temp, texcoord(c), bary);
                a.mul(true, out(c), color(c), temp);
            }
        }
        f::COMBINE_TEXTURE_ADD => (0..4).for_each(|c| a.add(true, out(c), texel(c), color(c))),
        f::COMBINE_TEXTURE_ADD_RGB => {
            (0..3).for_each(|c| a.add(true, out(c), texel(c), color(c)));
            a.mul(true, out(3), texel(3), color(3));
        }
        f::COMBINE_MODULATE_TEXTURE | f::COMBINE_TEXTURE_MUL_COLOR => {
            // The second sample occupies COLOR. Interpolate the primary
            // color one component at a time and keep the first product in a GRF.
            for c in 0..4 {
                a.pln(true, temp, color_setup(c), bary);
                let (first, last) = if combine == f::COMBINE_MODULATE_TEXTURE {
                    (temp, color(c))
                } else {
                    (color(c), temp)
                };
                a.mul(false, texel(c), texel(c), first);
                a.mul(true, out(c), texel(c), last);
            }
        }
        f::COMBINE_TEXTURE_MUL | f::COMBINE_MODULATE => {
            (0..4).for_each(|c| a.mul(true, out(c), color(c), texel(c)))
        }
        f::COMBINE_REPLACE => (0..4).for_each(|c| a.mov(true, out(c), texel(c))),
        f::COMBINE_REPLACE_RGB => {
            (0..3).for_each(|c| a.mov(true, out(c), texel(c)));
            a.mov(false, out(3), color(3));
        }
        f::COMBINE_REPLACE_ALPHA => {
            (0..3).for_each(|c| a.mov(false, out(c), color(c)));
            a.mov(true, out(3), texel(3));
        }
        f::COMBINE_MODULATE_ALPHA => {
            (0..3).for_each(|c| a.mov(false, out(c), color(c)));
            a.mul(true, out(3), color(3), texel(3));
        }
        f::COMBINE_DECAL => {
            // Fragment + texel alpha * (texel - fragment).
            for c in 0..3 {
                a.add(false, temp, texel(c), color(c).neg());
                a.mul(false, temp, temp, texel(3));
                a.add(true, out(c), temp, color(c));
            }
            a.mov(false, out(3), color(3));
        }
        _ => {
            // BLEND with a zero environment color: fragment * (1 - texel).
            for c in 0..3 {
                a.mul(false, temp, color(c), texel(c));
                a.add(true, out(c), color(c), temp.neg());
            }
            a.mul(true, out(3), color(3), texel(3));
        }
    }
    if fog {
        // Fog color + clamped factor (texture R) * (color - fog color).
        a.pln(true, g(FOG), texcoord(2), bary);
        for c in 0..3 {
            let fog_color = scalar(SETUP, c);
            a.add(false, temp, out(c), fog_color.neg());
            a.mul(false, temp, temp, g(FOG));
            a.add(true, m(2 + 2 * c), temp, fog_color);
        }
        a.mov(false, m(8), out(3));
    }
    a.sendc(eu::RENDER, null(), 2, eu::WRITE);
    a.pad();
}

/// The surface a submission renders to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub slot: u16,
    pub width: u32,
    pub height: u32,
}

/// A texture a STATE command names, resolved by the platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture {
    pub slot: u16,
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    /// Sample the color plane of surface `slot` instead of texture `slot`.
    pub plane: bool,
}

/// A linear B8G8R8A8 destination of a present: `offset` is the byte
/// address of its top-left pixel within `object`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub object: Object,
    pub offset: u32,
    pub pitch: u32,
}

/// Everything that selects the hardware pipeline for a draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pipeline {
    Draw(State, [Option<Texture>; 2]),
    /// Color and depth enables and the depth value for a full clear.
    Clear(bool, bool, u32),
}

/// SNB can return zero for CLAMP_BORDER. Check both samplers before
/// the kernel backend or the i915 lab encodes any command in the stream.
pub fn supports_sampling(s: &State) -> bool {
    s.border == [0; 4]
        && s.second_border.is_none_or(|color| color == [0; 4])
        && !s.legacy_clamp()
        && s.flags & f::FILTER_UNORM8 == 0
}

fn sampler_state(s: &State, t: Texture, unit: usize) -> [u32; 4] {
    let (word, u, v) = if unit == 1 && s.flags & f::SEPARATE_SAMPLERS != 0 {
        (s.second_sampler, f::SECOND_LIMIT_S, f::SECOND_LIMIT_T)
    } else {
        (s.sampler, f::LIMIT_S, f::LIMIT_T)
    };
    // SNB PRM vol. 4 part 1, SAMPLER_STATE TCX/TCY. The
    // fragment program uses normalized SAMPLE coordinates.
    // The decoder permits limits only on mirror and linear
    // border. The backend rejects the latter before drawing.
    let wrap = |w: u32, limit: u32| {
        if s.flags & limit != 0 {
            5
        } else {
            [0, 2, 4, 1][w as usize]
        }
    };
    let min = word & f::MIN_LINEAR != 0;
    let mag = word & f::MAG_LINEAR != 0;
    let mip = [0, 1, 3][(word >> f::MIP_SHIFT & 3) as usize];
    // Address rounding for linear filters: U, V and R min at
    // bits 17, 15 and 13, mag at 18, 16 and 14.
    let rounding = if min { 0b1_0101 << 13 } else { 0 } | if mag { 0b10_1010 << 13 } else { 0 };
    // Texture LOD Bias, S4.6 at bits 13:3 (Mesa gen60.xml).
    let dw0 = 1 << 28
        | u32::from(min != mag) << 27
        | mip << 20
        | u32::from(mag) << 17
        | u32::from(min) << 14
        | ((f::lod_bias(word) * 4) as u32 & 0x7ff) << 3;
    // SNB PRM vol. 4 part 1, SAMPLER_STATE DW1. Convert
    // sixteenths to U4.6 and keep both bounds inside the view.
    let last = (t.levels - 1) << 4;
    let dw1 = (f::lod_min(word).min(last) << 2) << 22
        | (f::lod_max(word).min(last) << 2) << 12
        | wrap(word & 3, u) << 6
        | wrap((word >> 2) & 3, v) << 3
        | 2;
    [dw0, dw1, 0, rounding]
}

/// Packed state for one pipeline.
struct Hardware {
    blend: [u32; 2],
    dsa: [u32; 3],
    cc: [u32; 6],
    combine: u32,
    /// Binary32 RGBA fog color for the fog programs.
    fog: Option<[u32; 4]>,
    /// The program may discard pixels (alpha test).
    kills: bool,
    scissor: Option<[u32; 2]>,
    /// Depth offset constant and scale.
    offset: Option<[u32; 2]>,
    /// The depth a full clear stores.
    depth: Option<u32>,
}

impl Hardware {
    fn clear(color: bool, depth: bool, value: u32) -> Self {
        Self {
            blend: [0, if color { 0 } else { 15 << 24 } | 3],
            dsa: [0, 0, if depth { 1 << 31 | 1 << 26 } else { 0 }],
            cc: [1, 0, 0, 0, 0, 0],
            combine: f::COMBINE_COLOR,
            fog: None,
            kills: false,
            scissor: None,
            offset: None,
            depth: Some(value),
        }
    }

    fn draw(s: &State) -> Self {
        let [sr, dr, sa, da, er, ea] = s.blend_terms();
        let mut blend0 = 0;
        if s.flags & f::BLEND != 0 {
            // Mesa: MIN and MAX ignore the factors; program ONE.
            let factor = |k: u32, e: u32| {
                if e >= f::MIN {
                    1
                } else {
                    BLEND_FACTOR[k as usize]
                }
            };
            blend0 = 1 << 31
                | 1 << 30
                | er << 11
                | factor(sr, er) << 5
                | factor(dr, er)
                | ea << 26
                | factor(sa, ea) << 20
                | factor(da, ea) << 15;
        }
        // Pre- and post-blend clamping to UNORM, then write disables.
        let mask = s.color_mask();
        let mut blend1 = 3
            | u32::from(mask & 1 == 0) << 26
            | u32::from(mask & 2 == 0) << 25
            | u32::from(mask & 4 == 0) << 24
            | u32::from(mask & 8 == 0) << 27;
        let kills = s.flags & f::ALPHA_TEST != 0;
        if kills {
            blend1 |= 1 << 16 | intel_compare(s.alpha_func()) << 13;
        }
        let depth = if s.flags & f::DEPTH_TEST != 0 {
            1 << 31
                | intel_compare(s.depth_func()) << 27
                | u32::from(s.flags & f::DEPTH_WRITE != 0) << 26
        } else {
            0
        };
        let [r, g, b, a] = s.blend_color;
        let scissor = (s.flags & f::SCISSOR != 0).then(|| {
            let [l, t, r, b] = s.scissor;
            [l | t << 16, (r - 1) | (b - 1) << 16]
        });
        // GL polygon offset units are in minimum resolvable differences;
        // crocus programs twice the units for SNB.
        let offset = (s.flags & f::OFFSET != 0).then(|| [twice(s.offset[1]), s.offset[0]]);
        Self {
            blend: [blend0, blend1],
            dsa: [0, 0, depth],
            cc: [1, s.alpha_ref, r, g, b, a],
            combine: s.combine(),
            fog: (s.flags & f::FOG != 0).then(|| crate::graphics::frame::fog_color(s)),
            kills,
            scissor,
            offset,
            depth: None,
        }
    }
}

/// Translates one submission into batches. Hardware state is emitted
/// lazily before each draw and again at the start of every batch.
pub struct Encoder {
    target: Target,
    state: Option<(State, [Option<Texture>; 2])>,
    emitted: Option<Pipeline>,
    vertex_color: Option<f::VertexColor>,
    /// The pixel shader push constant buffer is enabled.
    pushed: bool,
    viewports: [u32; 3],
    surface: u32,
    border: u32,
    pub batches: u32,
    pub draws: u32,
    pub vertices: u32,
}

const fn intel_compare(gl: u32) -> u32 {
    // NEVER..ALWAYS in GL order to Intel's ALWAYS = 0, NEVER = 1, ...
    (gl + 1) & 7
}

const BLEND_FACTOR: [u32; 15] = [
    0x11, 1, 2, 0x12, 3, 0x13, 4, 0x14, 5, 0x15, 6, 7, 0x17, 8, 0x18,
];

impl Encoder {
    pub fn new(target: Target) -> Self {
        Self {
            target,
            state: None,
            emitted: None,
            vertex_color: None,
            pushed: false,
            viewports: [0; 3],
            surface: 0,
            border: 0,
            batches: 0,
            draws: 0,
            vertices: 0,
        }
    }

    /// Select state for following triangles. The platform has resolved
    /// each handle against the submitting process's texture table.
    pub fn set_state(&mut self, state: State, texture: [Option<Texture>; 2]) {
        self.state = Some((state, texture));
    }

    fn pipe<S: Space>(&self, b: &mut Batch<'_, S>, flags: u32) {
        b.cmd(&[0x7a00_0003, flags, 0, 0, 0]);
    }

    /// SNB: a PIPE_CONTROL with a nonzero post-sync operation must precede
    /// any render-target flush, after a CS stall at the pixel scoreboard.
    fn post_sync<S: Space>(&self, b: &mut Batch<'_, S>) {
        self.pipe(b, CS_STALL | SCOREBOARD);
        let at = b.cmd(&[0x7a00_0003, WRITE_IMMEDIATE, 0, 0, 0]);
        b.reloc(at + 2, Object::Scratch, 0, true);
        b.words[at + 2] |= 1 << 2; // DAT_GGTT
    }

    fn depth_stalls<S: Space>(&self, b: &mut Batch<'_, S>) {
        self.pipe(b, DEPTH_STALL);
        self.pipe(b, DEPTH_FLUSH);
        self.pipe(b, DEPTH_STALL);
    }

    /// Start a batch: invalidate read caches, then program everything that
    /// stays fixed for this target. None if the batch is too small.
    pub fn begin<S: Space>(&mut self, b: &mut Batch<'_, S>) -> Option<()> {
        if b.room() < 512 {
            return None;
        }
        let Target {
            slot,
            width,
            height,
        } = self.target;
        self.batches += 1;
        self.emitted = None;
        self.pushed = false;
        self.border = b.state(&[0; 16], 64);
        self.surface = self.render_target(
            b,
            Output {
                object: Object::Color(slot),
                offset: 0,
                pitch: color_pitch(width),
            },
        );
        // Viewport transform: y = -1 is the top row, z = -1 depth zero.
        let (x, y) = (half_bits(width), half_bits(height));
        let sf = b.state(&[x, y, HALF, x, y, HALF, 0, 0], 32);
        // Mesa: no guard band on SNB with odd dimensions (GPU hangs).
        let guard = if width % 2 != 0 || height % 2 != 0 {
            [ONE, ONE]
        } else {
            [ratio(16384, width), ratio(16384, height)]
        };
        let neg = |v: u32| v | 0x8000_0000;
        let clip = b.state(&[neg(guard[0]), guard[0], neg(guard[1]), guard[1]], 32);
        let cc = b.state(&[0, ONE], 32);
        self.viewports = [clip, sf, cc];

        self.post_sync(b);
        self.pipe(b, CS_STALL | RT_FLUSH | DEPTH_FLUSH);
        // Translations may have changed since the last batch. As i915's
        // gen6 invalidate: TLB and read caches with a stalled post-sync write.
        let at = b.cmd(&[
            0x7a00_0003,
            CS_STALL
                | WRITE_IMMEDIATE
                | TLB_INVALIDATE
                | STATE_INVALIDATE
                | CONSTANT_INVALIDATE
                | VF_INVALIDATE
                | TEXTURE_INVALIDATE
                | INSTRUCTION_INVALIDATE,
            0,
            0,
            0,
        ]);
        b.reloc(at + 2, Object::Scratch, 0, true);
        b.words[at + 2] |= 1 << 2; // DAT_GGTT
        b.cmd(&[0x6904_0000]); // PIPELINE_SELECT 3D
        let base = b.cmd(&[
            0x6101_0008,
            1,
            0,
            0,
            1,
            0,
            0xffff_f001,
            0xffff_f001,
            0xffff_f001,
            0xffff_f001,
        ]);
        b.reloc(base + 2, Object::Batch, 1, false);
        b.reloc(base + 3, Object::Batch, 1, false);
        b.reloc(base + 5, Object::Programs, 1, false);
        b.cmd(&[0x6102_0000, 0]); // STATE_SIP
        b.cmd(&[0x790d_0001, 0, 0]); // MULTISAMPLE: one sample at the center
        b.cmd(&[0x7818_0000, 1]); // SAMPLE_MASK
        // 256 VS entries of 1024 bits: header, position, color, STRQ.
        b.cmd(&[0x7805_0001, 256, 0]);
        b.cmd(&[0x780d_1c02, clip, sf, cc]);
        for header in [0x7815_0003, 0x7816_0003, 0x7817_0003] {
            b.cmd(&[header, 0, 0, 0, 0]); // no push constants
        }
        b.cmd(&[0x7810_0004, 0, 0, 0, 0, 0]); // VS disabled
        self.pipe(b, DEPTH_STALL | INSTRUCTION_INVALIDATE | STATE_INVALIDATE);
        b.cmd(&[0x7811_0005, 0, 0, 0, 0, 0, 0]); // GS disabled
        // Clip enabled with the OpenGL z range, guard band and viewport
        // trivial rejection. Provoking vertices do not matter: color is
        // always interpolated.
        b.cmd(&[
            0x7812_0002,
            0,
            1 << 31 | 1 << 28 | 1 << 27 | 1 << 26,
            1 << 17 | 0x7ff << 6 | 1 << 5,
        ]);
        self.depth_stalls(b);
        let depth = b.cmd(&[
            0x7905_0005,
            1 << 29 | 1 << 27 | 1 << 26 | 1 << 18 | (depth_pitch(width) - 1),
            0,
            (height - 1) << 19 | (width - 1) << 6,
            0,
            0,
            0,
        ]);
        b.reloc(depth + 2, Object::Depth(slot), 0, true);
        b.cmd(&[0x7910_0000, 0]); // CLEAR_PARAMS
        b.cmd(&[0x7900_0002, 0, (height - 1) << 16 | (width - 1), 0]);
        self.vertex_color = None;
        Some(())
    }

    fn elements<S: Space>(&mut self, b: &mut Batch<'_, S>, color: f::VertexColor) {
        if self.vertex_color == Some(color) {
            return;
        }
        // The VUE always carries four float channels. Only the source
        // format of the color and the byte offset of STRQ change.
        let (format, strq) = match color {
            f::VertexColor::Unorm8 => (R8G8B8A8_UNORM, 20),
            f::VertexColor::Float32 => (R32G32B32A32_FLOAT, 32),
        };
        let source = 0x1111_0000;
        b.cmd(&[
            0x7809_0007,
            1 << 25 | R32G32B32A32_FLOAT << 16,
            0x2222_0000,
            1 << 25 | R32G32B32A32_FLOAT << 16,
            source,
            1 << 25 | format << 16 | 16,
            source,
            1 << 25 | R32G32B32A32_FLOAT << 16 | strq,
            source,
        ]);
        self.vertex_color = Some(color);
    }

    /// RENDER_SURFACE_STATE: 2D linear B8G8R8A8_UNORM of the target size.
    fn render_target<S: Space>(&self, b: &mut Batch<'_, S>, output: Output) -> u32 {
        let Target { width, height, .. } = self.target;
        let surface = b.alloc(6, 32);
        b.words[surface] = 1 << 29 | B8G8R8A8_UNORM << 18;
        b.reloc(surface + 1, output.object, output.offset, true);
        b.words[surface + 2] = (height - 1) << 19 | (width - 1) << 6;
        b.words[surface + 3] = (output.pitch - 1) << 3;
        (surface * 4) as u32
    }

    /// Copy the target's color plane to each output, pixel for pixel: one
    /// nearest-sampled triangle per output, clipped to the target size.
    /// The batch must have begun. None if it is too small.
    pub fn present<S: Space>(&mut self, b: &mut Batch<'_, S>, outputs: &[Output]) -> Option<()> {
        if b.room() < outputs.len() * (STATE_BUDGET + DRAW_WORDS + TRIANGLE_WORDS) {
            return None;
        }
        let Target {
            slot,
            width,
            height,
        } = self.target;
        let color = Texture {
            slot,
            width,
            height,
            levels: 1,
            plane: true,
        };
        let state = State {
            flags: 15 << f::COLOR_MASK_SHIFT | f::COMBINE_REPLACE << f::COMBINE_SHIFT,
            sampler: f::WRAP_EDGE | f::WRAP_EDGE << 2,
            ..State::default()
        };
        // Clip (-1, -1) is the top-left pixel and STRQ (0, 0) its texel.
        let (minus, three, two) = (0xbf80_0000, 0x4040_0000, 0x4000_0000);
        let corner = |x: u32, y: u32, s: u32, t: u32| [x, y, 0, ONE, 0, s, t, 0, ONE];
        let mut words = [0; TRIANGLE_WORDS];
        for (i, v) in [
            corner(minus, minus, 0, 0),
            corner(three, minus, two, 0),
            corner(minus, three, 0, two),
        ]
        .iter()
        .enumerate()
        {
            words[i * 9..i * 9 + 9].copy_from_slice(v);
        }
        for &output in outputs {
            self.surface = self.render_target(b, output);
            self.emitted = None;
            self.emit(b, Pipeline::Draw(state, [Some(color), None]));
            self.draw(b, f::VertexColor::Unorm8, &words);
        }
        Some(())
    }

    /// Flush render caches and terminate the batch.
    pub fn end<S: Space>(&mut self, b: &mut Batch<'_, S>) {
        self.post_sync(b);
        self.pipe(b, CS_STALL | RT_FLUSH | DEPTH_FLUSH);
        b.cmd(&[0x0500_0000]);
        if b.head % 2 != 0 {
            b.cmd(&[0]);
        }
    }

    fn emit<S: Space>(&mut self, b: &mut Batch<'_, S>, pipeline: Pipeline) {
        if self.emitted == Some(pipeline) {
            return;
        }
        let h = match pipeline {
            Pipeline::Draw(s, _) => Hardware::draw(&s),
            Pipeline::Clear(color, depth, value) => Hardware::clear(color, depth, value),
        };
        let blend = b.state(&h.blend, 64);
        let dsa = b.state(&h.dsa, 64);
        let cc = b.state(&h.cc, 64);
        b.cmd(&[0x780e_0002, blend | 1, dsa | 1, cc | 1]);
        let mut table = [self.surface, 0, 0];
        let entries = if f::texture_pair(h.combine) { 3 } else { 2 };
        if let Pipeline::Draw(s, views @ [Some(_), _]) = pipeline {
            // SAMPLER_STATE is four dwords per entry. Only the table
            // base is 32-byte aligned. Repack even shared settings for
            // each view since their last mip levels can differ.
            let mut samplers = [[0; 4]; 2];
            for (index, texture) in views.into_iter().flatten().enumerate() {
                samplers[index] = sampler_state(&s, texture, index);
                samplers[index][2] = self.border;
                let (object, format, pitch) = if texture.plane {
                    (
                        Object::Color(texture.slot),
                        B8G8R8A8_UNORM,
                        color_pitch(texture.width),
                    )
                } else {
                    let layout = Layout::new(texture.width, texture.height, texture.levels);
                    (Object::Texture(texture.slot), R8G8B8A8_UNORM, layout.pitch)
                };
                let at = b.alloc(6, 32);
                b.words[at] = 1 << 29 | format << 18;
                b.reloc(at + 1, object, 0, false);
                b.words[at + 2] = (texture.height - 1) << 19
                    | (texture.width - 1) << 6
                    | (texture.levels - 1) << 2;
                b.words[at + 3] = (pitch - 1) << 3;
                table[1 + index] = (at * 4) as u32;
            }
            let sampler = b.state(samplers[..entries - 1].as_flattened(), 32);
            b.cmd(&[0x7802_1002, 0, 0, sampler]);
        }
        let table = b.state(&table[..entries], 32);
        b.cmd(&[0x7801_1002, 0, 0, table]);
        if let Some(rect) = h.scissor {
            let rect = b.state(&rect, 32);
            b.cmd(&[0x780f_0000, rect]);
        }
        // A full clear stores one depth: m22 = 0 and m32 = value.
        let sf_viewport = match h.depth {
            Some(value) => {
                let (x, y) = (half_bits(self.target.width), half_bits(self.target.height));
                b.state(&[x, y, 0, x, y, value, 0, 0], 32)
            }
            None => self.viewports[1],
        };
        b.cmd(&[0x780d_0802, 0, sf_viewport, 0]);
        let mut words = [0; 20];
        words[0] = 0x7813_0012;
        // Two smooth attributes after the VUE header and position.
        words[1] = 2 << 22 | 1 << 11 | 1 << 4;
        // Viewport transform, solid fill, no culling.
        words[2] = 1 << 1 | u32::from(h.offset.is_some()) << 9;
        words[3] = 1 << 29 | u32::from(h.scissor.is_some()) << 11;
        words[4] = 2 << 29 | 1 << 27 | 2 << 25;
        if let Some([units, factor]) = h.offset {
            words[5] = units;
            words[6] = factor;
        }
        b.cmd(&words);
        if let Some(color) = h.fog {
            let [r, g, bl, a] = color;
            let constants = b.state(&[r, g, bl, a, 0, 0, 0, 0], 32);
            // Buffer 0, one register (read length minus one), an offset
            // from Dynamic State Base Address (Mesa gen60.xml, crocus).
            b.cmd(&[0x7817_0003 | 1 << 12, constants, 0, 0, 0]);
            self.pushed = true;
        } else if self.pushed {
            b.cmd(&[0x7817_0003, 0, 0, 0, 0]);
            self.pushed = false;
        }
        let textured = f::samples_texture(h.combine);
        let program = h.combine + if h.fog.is_some() { f::COMBINES } else { 0 };
        b.cmd(&[
            0x7814_0007,
            program * PROGRAM_STRIDE,
            u32::from(textured) << 27 | (entries as u32) << 18,
            0,
            SETUP << 16,
            79 << 25 | u32::from(h.kills) << 22 | 1 << 19 | 1 << 1,
            2 << 20 | 1 << 10,
            0,
            0,
        ]);
        self.emitted = Some(pipeline);
    }

    /// Copy vertices into the batch and draw them.
    fn draw<S: Space>(&mut self, b: &mut Batch<'_, S>, color: f::VertexColor, data: &[u32]) {
        self.elements(b, color);
        let at = b.alloc(data.len(), 64);
        b.words[at..at + data.len()].copy_from_slice(data);
        let start = (at * 4) as u32;
        let bytes = (data.len() * 4) as u32;
        let vb = b.cmd(&[0x7808_0003, (4 * color.words()) as u32, 0, 0, 0]);
        b.reloc(vb + 2, Object::Batch, start, false);
        b.reloc(vb + 3, Object::Batch, start + bytes - 1, false);
        let count = (data.len() / color.words()) as u32;
        b.cmd(&[0x7b00_1004, count, 0, 1, 0, 0]);
        self.draws += 1;
        self.vertices += count;
    }

    /// Encode one command. Triangles take as many whole triangles as fit
    /// and return the words used; None asks for a new batch first.
    pub fn command<S: Space>(
        &mut self,
        b: &mut Batch<'_, S>,
        command: &Command<'_>,
    ) -> Option<usize> {
        match *command {
            Command::State(_) => Some(0),
            Command::Clear {
                buffers,
                color,
                depth,
            } => {
                if b.room() < STATE_BUDGET + DRAW_WORDS + TRIANGLE_WORDS {
                    return None;
                }
                let value = narrow(depth[0], depth[1]);
                self.emit(
                    b,
                    Pipeline::Clear(buffers & 1 != 0, buffers & 2 != 0, value),
                );
                let [r, g, bl, a] = color.map(unorm8);
                let rgba = r | g << 8 | bl << 16 | a << 24;
                // One triangle covering the viewport. Depth comes from m32.
                let corner = |x: u32, y: u32| [x, y, 0, ONE, rgba, 0, 0, 0, 0];
                let three = 0x4040_0000;
                let minus = 0xbf80_0000;
                let mut words = [0; TRIANGLE_WORDS];
                for (i, v) in [
                    corner(minus, minus),
                    corner(three, minus),
                    corner(minus, three),
                ]
                .iter()
                .enumerate()
                {
                    words[i * 9..i * 9 + 9].copy_from_slice(v);
                }
                self.draw(b, f::VertexColor::Unorm8, &words);
                Some(0)
            }
            // The Gen6 decoder rejects lighting before any command runs.
            Command::Directional(..) => None,
            Command::Triangles(color, data) => {
                // The decoder admits no triangles before a state.
                let Some((state, texture)) = self.state else {
                    return Some(data.len());
                };
                if state.flags & f::SCISSOR != 0 {
                    let [l, t, r, bottom] = state.scissor;
                    if l == r || t == bottom {
                        return Some(data.len());
                    }
                }
                let room = b.room().checked_sub(STATE_BUDGET + DRAW_WORDS)?;
                let triangle = 3 * color.words();
                let n = data.len().min(room) / triangle * triangle;
                if n == 0 {
                    return None;
                }
                self.emit(b, Pipeline::Draw(state, texture));
                self.draw(b, color, &data[..n]);
                Some(n)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn float_helpers_match_the_fpu() {
        for k in 0..=255u32 {
            let v = k as f32 / 255.;
            assert_eq!(unorm8(v.to_bits()), k, "{k}");
        }
        assert_eq!(unorm8(0.5f32.to_bits()), 128);
        for d in [0.0f64, 1.0, 0.5, 0.25, 0.1, 0.999_999_9, 1e-30, 1. / 3.] {
            let bits = d.to_bits();
            assert_eq!(
                narrow(bits as u32, (bits >> 32) as u32),
                if d < f32::MIN_POSITIVE as f64 {
                    0
                } else {
                    (d as f32).to_bits()
                },
                "{d}"
            );
        }
        for v in [0.0f32, -1.0, 2.5, -0.001, 1e30] {
            assert_eq!(twice(v.to_bits()), (2. * v).to_bits());
        }
        for (n, d) in [(16384, 1024), (16384, 768), (16384, 3), (16384, 2048)] {
            let exact = n as f32 / d as f32;
            let r = f32::from_bits(ratio(n, d));
            assert!(r <= exact && exact - r <= exact * 1.2e-7, "{n}/{d}");
        }
    }

    #[test]
    fn mip_layout_follows_miplayout_below() {
        let l = Layout::new(16, 8, 5);
        assert_eq!(l.origins[..5], [[0, 0], [0, 8], [8, 8], [8, 10], [8, 12]]);
        assert_eq!(l.rows, 14);
        assert_eq!(l.pitch, 64);
        let l = Layout::new(5, 3, 3);
        // Level 1 is 2x1 (aligned 4x2), level 2 is 1x1.
        assert_eq!(l.origins[..3], [[0, 0], [0, 4], [4, 4]]);
        assert_eq!(l.rows, 6);
    }

    #[test]
    fn y_tiles_are_column_major_oword_columns() {
        assert_eq!(y_tiled(0, 0, 256), 0);
        assert_eq!(y_tiled(16, 0, 256), 512);
        assert_eq!(y_tiled(0, 1, 256), 16);
        assert_eq!(y_tiled(128, 0, 256), 4096);
        assert_eq!(y_tiled(0, 32, 256), 8192);
    }

    struct Flat;
    impl Space for Flat {
        fn address(&mut self, _: usize, _: Object, delta: u32, _: bool) -> u32 {
            delta
        }
    }

    #[test]
    fn normalized_sampler_encodes_mirror_for_either_axis() {
        let texture = Texture {
            slot: 1,
            width: 4,
            height: 2,
            levels: 1,
            plane: false,
        };
        for (u, v, limits, expected) in [
            (f::WRAP_MIRROR, f::WRAP_BORDER, 0, 1 << 6 | 4 << 3),
            (f::WRAP_EDGE, f::WRAP_MIRROR, 0, 2 << 6 | 1 << 3),
            (f::WRAP_MIRROR, f::WRAP_MIRROR, f::LIMIT_S, 5 << 6 | 1 << 3),
            (f::WRAP_MIRROR, f::WRAP_MIRROR, f::LIMIT_T, 1 << 6 | 5 << 3),
        ] {
            let state = State {
                flags: (f::COMBINE_MODULATE << f::COMBINE_SHIFT) | limits,
                sampler: u | v << 2,
                ..State::default()
            };
            let words = sampler_state(&state, texture, 0);
            assert_eq!(words[1] & 0x1ff, expected | 2);
        }
    }

    #[test]
    fn sampler_selects_independent_filters_and_address_rounding() {
        let texture = Texture {
            slot: 1,
            width: 4,
            height: 2,
            levels: 3,
            plane: false,
        };
        // SNB PRM vol. 4 part 1, SAMPLER_STATE DW0 and DW3.
        for (filter, min, mag, rounding) in [
            (0, 0, 0, 0),
            (f::MIN_LINEAR, 1, 0, 0b010101),
            (f::MAG_LINEAR, 0, 1, 0b101010),
            (f::MIN_LINEAR | f::MAG_LINEAR, 1, 1, 0b111111),
        ] {
            let state = State {
                sampler: filter | f::MIP_LINEAR << f::MIP_SHIFT | 0xfc << f::LOD_BIAS_SHIFT,
                ..State::default()
            };
            let words = sampler_state(&state, texture, 0);
            assert_eq!(words[0] >> 27 & 3, 2 | u32::from(min != mag));
            assert_eq!(words[0] >> 20 & 3, 3);
            assert_eq!(words[0] >> 17 & 7, mag);
            assert_eq!(words[0] >> 14 & 7, min);
            assert_eq!(words[0] >> 3 & 0x7ff, 0x7f0); // -0.25 in S4.6
            assert_eq!(words[3] >> 13 & 63, rounding);
        }
    }

    #[test]
    fn sampler_clamps_both_limits_to_the_last_uploaded_level() {
        let texture = Texture {
            slot: 1,
            width: 4,
            height: 2,
            levels: 3,
            plane: false,
        };
        for (min, max, expected) in [
            (0, 0, [0, 128]),
            (12, 21, [48, 80]),
            (0, 1, [0, 0]),
            (48, 0, [128, 128]),
        ] {
            let state = State {
                sampler: f::MIP_LINEAR << f::MIP_SHIFT
                    | min << f::LOD_MIN_SHIFT
                    | max << f::LOD_MAX_SHIFT,
                ..State::default()
            };
            let words = sampler_state(&state, texture, 0);
            assert_eq!([words[1] >> 22, words[1] >> 12 & 1023], expected);
        }
    }

    #[test]
    fn paired_sampling_rejects_nonzero_borders_and_legacy_clamp_on_either_unit() {
        let flags = f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT | f::SEPARATE_SAMPLERS;
        let linear = f::MIN_LINEAR | f::MAG_LINEAR;
        let mut s = State {
            flags,
            texture: 1,
            second_texture: 2,
            sampler: f::WRAP_BORDER | f::WRAP_MIRROR << 2 | linear,
            second_sampler: f::WRAP_MIRROR | f::WRAP_BORDER << 2 | linear,
            ..State::default()
        };
        assert!(supports_sampling(&s));
        for axis in [f::LIMIT_S, f::SECOND_LIMIT_T] {
            s.flags = flags | axis;
            assert!(!supports_sampling(&s));
        }
        s.flags = flags | f::LIMIT_T | f::SECOND_LIMIT_S;
        assert!(supports_sampling(&s));
        s.border = [1f32.to_bits(); 4];
        assert!(!supports_sampling(&s));
        s.border = [0; 4];
        s.flags |= f::SECOND_BORDER;
        s.second_border = Some([0, 0, 0, 1f32.to_bits()]);
        assert!(!supports_sampling(&s));
    }

    #[test]
    fn paired_state_uses_two_adjacent_samplers_with_view_relative_bounds() {
        let mut words = [0u32; 4096];
        let mut space = Flat;
        let mut b = Batch::new(&mut words, &mut space);
        let mut e = Encoder::new(Target {
            slot: 0,
            width: 64,
            height: 48,
        });
        e.begin(&mut b).unwrap();
        let image = |slot, levels| {
            Some(Texture {
                slot,
                width: 16,
                height: 8,
                levels,
                plane: false,
            })
        };
        let mut s = State {
            flags: f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT
                | f::SEPARATE_SAMPLERS
                | f::LIMIT_S
                | f::SECOND_LIMIT_T,
            texture: 1,
            second_texture: 2,
            sampler: f::WRAP_MIRROR
                | f::MIN_LINEAR
                | f::MIP_NEAREST << f::MIP_SHIFT
                | 8 << 8
                | 4 << 16,
            second_sampler: f::WRAP_MIRROR << 2
                | f::MAG_LINEAR
                | f::MIP_LINEAR << f::MIP_SHIFT
                | 0xf8 << 8
                | 12 << 16
                | 37 << 24,
            ..State::default()
        };
        let draw = |e: &mut Encoder, b: &mut Batch<'_, Flat>, s: State, views| {
            let at = b.head;
            e.set_state(s, views);
            let triangle = [0; TRIANGLE_WORDS];
            e.command(b, &Command::Triangles(f::VertexColor::Unorm8, &triangle))
                .unwrap();
            let commands = &b.words[at..b.head];
            let offset = commands.iter().position(|&w| w == 0x7802_1002).unwrap();
            let ptr = commands[offset + 3] as usize;
            assert_eq!(ptr & 31, 0);
            let wm = commands.iter().position(|&w| w == 0x7814_0007).unwrap();
            assert_eq!(commands[wm + 2] >> 27 & 7, 1);
            <[u32; 8]>::try_from(&b.words[ptr / 4..ptr / 4 + 8]).unwrap()
        };
        let views = [image(1, 2), image(2, 4)];
        let pair = draw(&mut e, &mut b, s, views);
        assert_eq!(pair[0] >> 14 & 255, 1 << 6 | 1);
        assert_eq!(pair[4] >> 14 & 255, 3 << 6 | 8);
        assert_eq!(pair[0] >> 3 & 0x7ff, 32);
        assert_eq!(pair[4] >> 3 & 0x7ff, 0x7e0);
        assert_eq!(pair[1], 16 << 22 | 64 << 12 | 5 << 6 | 2);
        assert_eq!(pair[5], 48 << 22 | 144 << 12 | 5 << 3 | 2);
        assert_eq!((pair[2], pair[6]), (e.border, e.border));
        assert_eq!((pair[3], pair[7]), (0b010101 << 13, 0b101010 << 13));
        s.second_texture = 1;
        let alias = draw(&mut e, &mut b, s, [views[0]; 2]);
        assert_eq!(alias[..4], pair[..4]);
        assert_eq!(alias[4], pair[4]);
        assert_eq!(alias[5], 48 << 22 | 64 << 12 | 5 << 3 | 2);
        // The short shared form must overwrite the second slot too.
        s.flags = f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT;
        s.sampler = f::WRAP_EDGE | f::MAG_LINEAR;
        s.second_sampler = 0;
        let shared = draw(&mut e, &mut b, s, [views[0]; 2]);
        assert_eq!(shared[..4], shared[4..]);
    }

    #[test]
    fn paired_bindings_select_two_objects_and_invalidate_on_slot_changes() {
        struct Addresses;
        impl Space for Addresses {
            fn address(&mut self, _: usize, object: Object, delta: u32, write: bool) -> u32 {
                if let Object::Texture(slot) = object {
                    assert!(!write);
                    return (u32::from(slot) << 16) + delta;
                }
                delta
            }
        }
        let mut words = [0u32; 4096];
        let mut space = Addresses;
        let mut b = Batch::new(&mut words, &mut space);
        let mut e = Encoder::new(Target {
            slot: 0,
            width: 64,
            height: 48,
        });
        e.begin(&mut b).unwrap();
        let image = |slot| {
            Some(Texture {
                slot,
                width: 16,
                height: 8,
                levels: 1,
                plane: false,
            })
        };
        let mut state = State {
            flags: f::COMBINE_TEXTURE_ADD << f::COMBINE_SHIFT,
            texture: 1,
            second_texture: 2,
            ..State::default()
        };
        for other in [7, 11, 3, 0] {
            let at = b.head;
            let mut views = [image(3), image(other)];
            if other == 0 {
                state.flags = f::COMBINE_REPLACE << f::COMBINE_SHIFT;
                state.second_texture = 0;
                views[1] = None;
            }
            e.set_state(state, views);
            let triangle = [0; TRIANGLE_WORDS];
            assert_eq!(
                e.command(
                    &mut b,
                    &Command::Triangles(f::VertexColor::Unorm8, &triangle)
                ),
                Some(TRIANGLE_WORDS)
            );
            let commands = &b.words[at..b.head];
            let table = commands.iter().position(|&w| w == 0x7801_1002).unwrap();
            let base = commands[table + 3] as usize / 4;
            let wm = commands.iter().position(|&w| w == 0x7814_0007).unwrap();
            assert_eq!(commands[wm + 2] >> 18 & 255, if other == 0 { 2 } else { 3 });
            for (i, view) in views.iter().enumerate() {
                if let Some(texture) = view {
                    let offset = b.words[base + 1 + i] as usize / 4;
                    assert_eq!(b.words[offset + 1], u32::from(texture.slot) << 16);
                }
            }
        }
    }

    #[test]
    fn float_color_elements_and_stride_follow_the_draw() {
        use f::VertexColor::{Float32, Unorm8};
        let mut words = [0u32; 4096];
        let mut space = Flat;
        let mut b = Batch::new(&mut words, &mut space);
        let mut e = Encoder::new(Target {
            slot: 0,
            width: 64,
            height: 48,
        });
        e.begin(&mut b).unwrap();
        e.set_state(
            State {
                flags: 15 << f::COLOR_MASK_SHIFT,
                ..State::default()
            },
            [None; 2],
        );
        for (color, count, format, strq, change) in [
            (Float32, 36, R32G32B32A32_FLOAT, 32, true),
            (Float32, 36, R32G32B32A32_FLOAT, 32, false),
            (Unorm8, 27, R8G8B8A8_UNORM, 20, true),
        ] {
            let at = b.head;
            let data = [0; 36];
            assert_eq!(
                e.command(&mut b, &Command::Triangles(color, &data[..count])),
                Some(count)
            );
            let commands = &b.words[at..b.head];
            let elements = commands.iter().position(|&w| w == 0x7809_0007);
            assert_eq!(elements.is_some(), change);
            if let Some(i) = elements {
                assert_eq!(commands[i + 5], 1 << 25 | format << 16 | 16);
                assert_eq!(commands[i + 7], 1 << 25 | R32G32B32A32_FLOAT << 16 | strq);
            }
            assert!(
                commands
                    .windows(2)
                    .any(|w| w == [0x7808_0003, (count * 4 / 3) as u32])
            );
            assert!(commands.windows(2).any(|w| w == [0x7b00_1004, 3]));
        }
        assert_eq!((e.draws, e.vertices), (3, 9));
    }

    #[test]
    fn fog_pushes_its_color_and_selects_the_fog_program() {
        let mut words = [0u32; 4096];
        let mut space = Flat;
        let mut b = Batch::new(&mut words, &mut space);
        let mut e = Encoder::new(Target {
            slot: 0,
            width: 64,
            height: 48,
        });
        e.begin(&mut b).unwrap();
        let fogged = State {
            flags: f::FOG | 15 << f::COLOR_MASK_SHIFT,
            fog: 0x0000_80ff,
            ..State::default()
        };
        let plain = State {
            flags: 15 << f::COLOR_MASK_SHIFT,
            ..State::default()
        };
        let triangle = [0; TRIANGLE_WORDS];
        for s in [fogged, plain] {
            e.set_state(s, [None; 2]);
            assert_eq!(
                e.command(
                    &mut b,
                    &Command::Triangles(f::VertexColor::Unorm8, &triangle)
                ),
                Some(27)
            );
        }
        let length = b.length() / 4;
        let commands = &words[..length];
        let pushes: Vec<usize> = (0..length)
            .filter(|&i| commands[i] & 0xffff_0fff == 0x7817_0003)
            .collect();
        // Disabled at the start of the batch, enabled for fog, then
        // disabled again before the plain program.
        assert_eq!(pushes.len(), 3);
        assert_eq!(commands[pushes[0]] & 1 << 12, 0);
        assert_eq!(commands[pushes[2]] & 1 << 12, 0);
        let at = pushes[1];
        assert_eq!(commands[at], 0x7817_0003 | 1 << 12);
        let offset = commands[at + 1] as usize;
        assert_eq!(offset % 32, 0, "aligned, read length one register");
        let color = &words[offset / 4..offset / 4 + 4];
        assert_eq!(color, [ONE, crate::graphics::frame::UNORM8[128], 0, ONE]);
        let programs: Vec<u32> = (0..length)
            .filter(|&i| words[i] == 0x7814_0007)
            .map(|i| words[i + 1])
            .collect();
        assert_eq!(programs, [f::COMBINES * PROGRAM_STRIDE, 0]);
    }

    #[test]
    fn every_program_fits_and_ends_the_thread() {
        let mut out = [0u32; PROGRAM_BYTES / 4];
        programs(&mut out);
        for program in 0..PROGRAMS as usize {
            let words = &out[program * 256..(program + 1) * 256];
            if program == f::COMBINE_PRODUCT as usize {
                let count = |opcode| {
                    words
                        .chunks_exact(4)
                        .filter(|i| i[0] & 0x7f == opcode)
                        .count()
                };
                assert_eq!(count(eu::PLN), 8);
                assert_eq!(count(eu::MUL), 4);
                assert_eq!(count(eu::SEND), 0);
            }
            if f::texture_pair(program as u32) {
                let samples: Vec<_> = words
                    .chunks_exact(4)
                    .filter(|i| i[0] & 0x7f == eu::SEND)
                    .map(|i| i[3])
                    .collect();
                assert_eq!(samples.as_slice(), [0x0882_0001, 0x0882_0102]);
                if f::tinted_pair(program as u32) {
                    let mut mul = words.chunks_exact(4).filter(|i| i[0] & 0x7f == eu::MUL);
                    for c in 0..4 {
                        let mut sources = [TEMP, COLOR + 2 * c];
                        if program == f::COMBINE_TEXTURE_MUL_COLOR as usize {
                            sources.reverse();
                        }
                        for (sat, src) in sources.into_iter().enumerate() {
                            let op = mul.next().unwrap();
                            assert_eq!(op[0] >> 31, sat as u32);
                            assert_eq!(op[2] >> 5 & 0xff, TEXEL + 2 * c);
                            assert_eq!(op[3] >> 5 & 0xff, src);
                        }
                    }
                    assert!(mul.next().is_none());
                }
                if program == f::COMBINE_TEXTURE_ADD_RGB as usize {
                    let ops: Vec<_> = words
                        .chunks_exact(4)
                        .filter(|i| i[0] >> 31 != 0)
                        .map(|i| i[0] & 0x7f)
                        .collect();
                    assert_eq!(ops, [eu::ADD, eu::ADD, eu::ADD, eu::MUL]);
                }
            }
            let sends = words
                .chunks(4)
                .filter(|i| i[0] & 0x7f == eu::SENDC && i[3] >> 31 != 0)
                .count();
            assert_eq!(sends, 1, "program {program}");
            assert!(words[240..].iter().all(|&w| w == 0));
        }
    }
}
