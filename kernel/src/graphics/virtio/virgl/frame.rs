//! VirGL backend for deados_abi::graphics::frame. Every frame object lives
//! in a private sub-context, so the fixed triangle pipeline in sub-context
//! zero keeps its bindings. Each packet enters and leaves sub-context one.
//! Gallium enums follow Mesa's p_defines.h, wire layouts virgl_protocol.h.
use super::{BGRA, FLOAT4, R8, Z32, texture::RGBA};
use crate::graphics::frame::{Command, State, half_bits};
use deados_abi::graphics::frame as f;

pub const SUB_CONTEXT: u32 = 1;
pub const SURFACES: usize = 16;
pub const TEXTURES: usize = 4096;
pub const VBO_BYTES: u32 = 8 << 20;
/// Context resource names. The fixed pipeline and scanout use 1..=12.
pub const VBO: u32 = 0x100;
const STRIDE: u32 = (f::VERTEX_WORDS * 4) as u32;
// Stay below the 16-bit command length, in whole triangles.
const TRIANGLE_WORDS: usize = 3 * f::VERTEX_WORDS;
const WRITE_WORDS: usize = (0xffff - 11) / TRIANGLE_WORDS * TRIANGLE_WORDS;
/// A STATE command never needs more than this many words.
pub const STATE_BUDGET: usize = 160;
/// Inline texture rows per write, bounded by the same command length.
pub const UPLOAD_WORDS: usize = 0xffff - 11;

pub fn surface_resource(slot: usize, depth: bool) -> u32 {
    0x200 + 2 * slot as u32 + u32::from(depth)
}

pub fn texture_resource(slot: usize) -> u32 {
    0x1000 + slot as u32
}

// Sub-context object names.
const VS: u32 = 1;
const FS: u32 = 2;
const VE: u32 = 0x20;
const SAMPLER: u32 = 0x100;
const BLEND: u32 = 0x400;
const DSA: u32 = 0x500;
const RS: u32 = 0x600;
const CACHE: usize = 64;

fn surface_object(slot: usize, depth: bool) -> u32 {
    0x800 + 2 * slot as u32 + u32::from(depth)
}

fn view(slot: usize) -> u32 {
    0x10000 + slot as u32
}

const VERTEX: &[u8] = b"VERT\nDCL IN[0..2]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\nDCL OUT[2], GENERIC[1]\nMOV OUT[0], IN[0]\nMOV OUT[1], IN[1]\nMOV OUT[2], IN[2]\nEND\n\0";

/// Combine bodies, indexed by the ABI combine mode. TEMP[0] holds the
/// texel; fog programs write TEMP[1] in place of OUT[0].
const COMBINE: [&str; f::COMBINES as usize] = [
    "MOV OUT[0], IN[0]\n",
    "MUL OUT[0], IN[0], TEMP[0]\n",
    "MOV OUT[0], TEMP[0]\n",
    "MOV OUT[0].xyz, TEMP[0]\nMOV OUT[0].w, IN[0]\n",
    "MOV OUT[0].xyz, IN[0]\nMOV OUT[0].w, TEMP[0]\n",
    "LRP OUT[0].xyz, TEMP[0].wwww, TEMP[0], IN[0]\nMOV OUT[0].w, IN[0]\n",
    "MAD OUT[0].xyz, IN[0], -TEMP[0], IN[0]\nMUL OUT[0].w, IN[0], TEMP[0]\n",
    "MOV OUT[0].xyz, IN[0]\nMUL OUT[0].w, IN[0], TEMP[0]\n",
];

/// Fragment programs: every combine mode, then each again with fog.
const PROGRAMS: u32 = 2 * f::COMBINES;
const _: () = assert!(FS + PROGRAMS <= VE);

/// NUL-terminated TGSI text of fragment program `program`.
fn fragment(program: u32, text: &mut [u8; 512]) -> &[u8] {
    let combine = program % f::COMBINES;
    let fog = program >= f::COMBINES;
    let textured = combine != f::COMBINE_COLOR;
    let mut len = 0;
    let mut put = |part: &str| {
        let part = part.as_bytes();
        text[len..len + part.len()].copy_from_slice(part);
        len += part.len();
    };
    put("FRAG\nDCL IN[0], GENERIC[0], PERSPECTIVE\n");
    if textured || fog {
        put("DCL IN[1], GENERIC[1], PERSPECTIVE\n");
    }
    if textured {
        put("DCL SAMP[0]\nDCL SVIEW[0], 2D, FLOAT\n");
    }
    put("DCL OUT[0], COLOR[0]\n");
    if fog {
        put("DCL CONST[0]\n");
    }
    put("DCL TEMP[0..1]\n");
    if textured {
        put("TXP TEMP[0], IN[1], SAMP[0], 2D\n");
    }
    let body = COMBINE[combine as usize];
    if fog {
        for (i, part) in body.split("OUT[0]").enumerate() {
            if i != 0 {
                put("TEMP[1]");
            }
            put(part);
        }
        // Fog: factor * color + (1 - factor) * fog color, alpha kept.
        put("MOV_SAT TEMP[0].x, IN[1].zzzz\n");
        put("LRP OUT[0].xyz, TEMP[0].xxxx, TEMP[1], CONST[0]\n");
        put("MOV OUT[0].w, TEMP[1]\n");
    } else {
        put(body);
    }
    put("END\n\0");
    &text[..len]
}

/// Binary32 LOD bias for each signed sixteenths value, built without
/// kernel FP state.
const BIAS: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i as u8 as i8 as f32 / 16.0).to_bits();
        i += 1;
    }
    table
};

/// Command words for one SUBMIT_3D body. A failed command writes nothing,
/// and the last words stay reserved for leaving the sub-context.
pub struct Out<'a> {
    words: &'a mut [u32],
    used: usize,
    limit: usize,
}

const RESERVE: usize = 4;

impl<'a> Out<'a> {
    pub fn new(words: &'a mut [u32]) -> Self {
        let limit = words.len().saturating_sub(RESERVE);
        Self {
            words,
            used: 0,
            limit,
        }
    }
    pub fn used(&self) -> usize {
        self.used
    }
    pub fn remaining(&self) -> usize {
        self.limit - self.used
    }
    pub fn words(&self) -> &[u32] {
        &self.words[..self.used]
    }
    fn put(&mut self, data: &[u32]) -> Option<()> {
        let end = self
            .used
            .checked_add(data.len())
            .filter(|&e| e <= self.limit)?;
        self.words[self.used..end].copy_from_slice(data);
        self.used = end;
        Some(())
    }
    fn packet(&mut self, cmd: u32, object: u32, data: &[u32]) -> Option<()> {
        if self.remaining() < 1 + data.len() {
            return None;
        }
        self.put(&[cmd | object << 8 | (data.len() as u32) << 16])?;
        self.put(data)
    }
    fn create(&mut self, object: u32, params: &[u32]) -> Option<()> {
        self.packet(1, object, params)
    }
    fn bind(&mut self, object: u32, handle: u32) -> Option<()> {
        self.packet(2, object, &[handle])
    }
    fn destroy(&mut self, object: u32, handle: u32) -> Option<()> {
        self.packet(3, object, &[handle])
    }
    fn shader(&mut self, id: u32, stage: u32, source: &[u8]) -> Option<()> {
        let size = source.len().div_ceil(4);
        if self.remaining() < 6 + size {
            return None;
        }
        self.put(&[
            1 | 4 << 8 | ((5 + size) as u32) << 16,
            id,
            stage,
            source.len() as u32,
            512,
            0,
        ])?;
        for bytes in source.chunks(4) {
            let mut word = [0; 4];
            word[..bytes.len()].copy_from_slice(bytes);
            self.put(&[u32::from_le_bytes(word)])?;
        }
        Some(())
    }
    /// Copy whole rows into a resource. Buffers use x as a byte offset.
    fn inline_write(
        &mut self,
        resource: u32,
        level: u32,
        rect: [u32; 4],
        stride: u32,
        data: &[u32],
    ) -> Option<()> {
        let [x, y, w, h] = rect;
        if self.remaining() < 12 + data.len() {
            return None;
        }
        self.put(&[
            9 | ((11 + data.len()) as u32) << 16,
            resource,
            level,
            0,
            stride,
            0,
            x,
            y,
            0,
            w,
            h,
            1,
        ])?;
        self.put(data)
    }
}

/// Least recently used state objects keyed by their complete encoding.
/// The bound entry is never evicted.
struct Cache {
    keys: [[u32; 3]; CACHE],
    stamps: [u32; CACHE],
    live: u64,
    clock: u32,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            keys: [[0; 3]; CACHE],
            stamps: [0; CACHE],
            live: 0,
            clock: 0,
        }
    }
}

impl Cache {
    /// Returns the slot and whether the caller must (re)create it.
    fn lookup(&mut self, key: [u32; 3], bound: Option<usize>) -> (usize, Option<bool>) {
        self.clock = self.clock.wrapping_add(1);
        if let Some(i) = (0..CACHE).find(|&i| self.live >> i & 1 != 0 && self.keys[i] == key) {
            self.stamps[i] = self.clock;
            return (i, None);
        }
        let i = (0..CACHE)
            .find(|&i| self.live >> i & 1 == 0)
            .unwrap_or_else(|| {
                (0..CACHE)
                    .filter(|&i| Some(i) != bound)
                    .max_by_key(|&i| self.clock.wrapping_sub(self.stamps[i]))
                    .unwrap()
            });
        let evict = self.live >> i & 1 != 0;
        self.keys[i] = key;
        self.stamps[i] = self.clock;
        self.live |= 1 << i;
        (i, Some(evict))
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Bound {
    surface: Option<(usize, u32, u32)>,
    blend: Option<usize>,
    dsa: Option<usize>,
    rs: Option<usize>,
    fs: Option<u32>,
    view: Option<usize>,
    sampler: Option<usize>,
    scissor: Option<[u32; 4]>,
    blend_color: Option<[u32; 4]>,
    fog: Option<u32>,
}

/// Mirrors the host bindings of the private sub-context. It stays valid
/// across packets and clients until the device is reset.
#[derive(Default)]
pub struct Encoder {
    started: bool,
    blend: Cache,
    dsa: Cache,
    rs: Cache,
    samplers: Cache,
    bound: Bound,
    vbo: u32,
    textured: bool,
    pub draws: u64,
    pub vertices: u64,
    pub states: u64,
}

const PIPE_FACTOR: [u32; 15] = [
    0x11, 1, 2, 0x12, 3, 0x13, 4, 0x14, 5, 0x15, 6, 7, 0x17, 8, 0x18,
];

impl Encoder {
    pub fn started(&self) -> bool {
        self.started
    }

    /// One-time objects. The caller submits this before any other packet.
    pub fn start(&mut self, out: &mut Out<'_>) -> Option<()> {
        out.packet(29, 0, &[SUB_CONTEXT])?;
        out.packet(28, 0, &[SUB_CONTEXT])?;
        out.create(5, &[VE, 0, 0, 0, FLOAT4, 16, 0, 0, RGBA, 20, 0, 0, FLOAT4])?;
        out.bind(5, VE)?;
        out.shader(VS, 0, VERTEX)?;
        out.packet(31, 0, &[VS, 0])?;
        let mut text = [0; 512];
        for program in 0..PROGRAMS {
            out.shader(FS + program, 1, fragment(program, &mut text))?;
        }
        out.packet(28, 0, &[0])?;
        self.started = true;
        Some(())
    }

    pub fn enter(out: &mut Out<'_>) -> Option<()> {
        out.packet(28, 0, &[SUB_CONTEXT])
    }

    /// Enter the sub-context and select the surface for following draws.
    pub fn begin(&mut self, out: &mut Out<'_>, slot: usize, width: u32, height: u32) -> Option<()> {
        Self::enter(out)?;
        if self.bound.surface != Some((slot, width, height)) {
            out.packet(
                5,
                0,
                &[1, surface_object(slot, true), surface_object(slot, false)],
            )?;
            let (x, y) = (half_bits(width), half_bits(height));
            out.packet(4, 0, &[0, x, y, 0x3f00_0000, x, y, 0x3f00_0000])?;
            self.bound.surface = Some((slot, width, height));
        }
        Some(())
    }

    /// Leave the sub-context before another client's packet can run.
    /// This always fits in the reserved words.
    pub fn end(&mut self, out: &mut Out<'_>) -> Option<()> {
        out.limit = out.words.len();
        out.packet(28, 0, &[0])
    }

    /// Objects that make a resource usable. Call between begin and end.
    pub fn create_surface(&mut self, out: &mut Out<'_>, slot: usize) -> Option<()> {
        for depth in [false, true] {
            let format = if depth { Z32 } else { BGRA };
            out.create(
                8,
                &[
                    surface_object(slot, depth),
                    surface_resource(slot, depth),
                    format,
                    0,
                    0,
                ],
            )?;
        }
        Some(())
    }

    pub fn release_surface(&mut self, out: &mut Out<'_>, slot: usize) -> Option<()> {
        if self.bound.surface.is_some_and(|s| s.0 == slot) {
            out.packet(5, 0, &[0, 0])?;
            self.bound.surface = None;
        }
        out.destroy(8, surface_object(slot, false))?;
        out.destroy(8, surface_object(slot, true))
    }

    pub fn create_view(&mut self, out: &mut Out<'_>, slot: usize, levels: u32) -> Option<()> {
        let xyzw = 1 << 3 | 2 << 6 | 3 << 9;
        out.create(
            6,
            &[
                view(slot),
                texture_resource(slot),
                RGBA,
                0,
                (levels - 1) << 8,
                xyzw,
            ],
        )
    }

    pub fn release_view(&mut self, out: &mut Out<'_>, slot: usize) -> Option<()> {
        if self.bound.view == Some(slot) {
            out.packet(10, 0, &[1, 0, 0])?;
            self.bound.view = None;
        }
        out.destroy(6, view(slot))
    }

    pub fn upload(
        out: &mut Out<'_>,
        slot: usize,
        level: u32,
        width: u32,
        y: u32,
        data: &[u32],
    ) -> Option<()> {
        let rows = (data.len() as u32).checked_div(width)?;
        if data.is_empty() || data.len() > UPLOAD_WORDS || rows * width != data.len() as u32 {
            return None;
        }
        out.inline_write(
            texture_resource(slot),
            level,
            [0, y, width, rows],
            width * 4,
            data,
        )
    }

    /// Translate one decoded command. Triangles consume as many whole
    /// triangles as fit and return the number of words used.
    pub fn command(
        &mut self,
        out: &mut Out<'_>,
        command: &Command<'_>,
        view: Option<usize>,
    ) -> Option<usize> {
        match *command {
            Command::State(s) => {
                if out.remaining() < STATE_BUDGET {
                    return None;
                }
                self.state(out, &s, view)?;
                Some(0)
            }
            Command::Clear {
                buffers,
                color,
                depth,
            } => {
                let pipe = (if buffers & 1 != 0 { 4 } else { 0 }) | (buffers & 2) >> 1;
                let [r, g, b, a] = color;
                out.packet(7, 0, &[pipe, r, g, b, a, depth[0], depth[1], 0])?;
                Some(0)
            }
            Command::Triangles(data) => self.triangles(out, data),
        }
    }

    fn state(&mut self, out: &mut Out<'_>, s: &State, view: Option<usize>) -> Option<()> {
        self.states += 1;
        let [sr, dr, sa, da, er, ea] = s.blend_terms();
        let mask = s.color_mask();
        let rt = if s.flags & f::BLEND != 0 {
            let factor = |k: u32| PIPE_FACTOR[k as usize];
            1 | er << 1
                | factor(sr) << 4
                | factor(dr) << 9
                | ea << 14
                | factor(sa) << 17
                | factor(da) << 22
        } else {
            0
        } | mask << 27;
        let (i, create) = self.blend.lookup([rt, 0, 0], self.bound.blend);
        if let Some(evict) = create {
            if evict {
                out.destroy(1, BLEND + i as u32)?;
            }
            out.create(1, &[BLEND + i as u32, 0, 0, rt, 0, 0, 0, 0, 0, 0, 0])?;
        }
        if self.bound.blend != Some(i) || create.is_some() {
            out.bind(1, BLEND + i as u32)?;
            self.bound.blend = Some(i);
        }
        let alpha = s.flags & f::ALPHA_TEST != 0;
        let s0 = (s.flags & (f::DEPTH_TEST | f::DEPTH_WRITE))
            | s.depth_func() << 2
            | if alpha {
                1 << 8 | s.alpha_func() << 9
            } else {
                0
            };
        let reference = if alpha { s.alpha_ref } else { 0 };
        let (i, create) = self.dsa.lookup([s0, reference, 0], self.bound.dsa);
        if let Some(evict) = create {
            if evict {
                out.destroy(3, DSA + i as u32)?;
            }
            out.create(3, &[DSA + i as u32, s0, 0, 0, reference])?;
        }
        if self.bound.dsa != Some(i) || create.is_some() {
            out.bind(3, DSA + i as u32)?;
            self.bound.dsa = Some(i);
        }
        // Depth clip and half-integer pixel centers, as in GL. The CPU has
        // already culled, so both faces fill.
        let scissor = s.flags & f::SCISSOR != 0;
        let offset = s.flags & f::OFFSET != 0;
        let r0 = 2 | 1 << 29 | u32::from(scissor) << 14 | u32::from(offset) << 20;
        let [factor, units] = if offset { s.offset } else { [0; 2] };
        let (i, create) = self.rs.lookup([r0, units, factor], self.bound.rs);
        if let Some(evict) = create {
            if evict {
                out.destroy(2, RS + i as u32)?;
            }
            out.create(
                2,
                &[
                    RS + i as u32,
                    r0,
                    0x3f80_0000,
                    0,
                    0,
                    0x3f80_0000,
                    units,
                    factor,
                    0,
                ],
            )?;
        }
        if self.bound.rs != Some(i) || create.is_some() {
            out.bind(2, RS + i as u32)?;
            self.bound.rs = Some(i);
        }
        if scissor {
            let [l, t, r, b] = s.scissor;
            if self.bound.scissor != Some(s.scissor) {
                out.packet(15, 0, &[0, l | t << 16, r | b << 16])?;
                self.bound.scissor = Some(s.scissor);
            }
        }
        let blend_color = [sr, dr, sa, da]
            .iter()
            .any(|&k| (f::CONST_COLOR..=f::INV_CONST_ALPHA).contains(&k));
        if s.flags & f::BLEND != 0 && blend_color && self.bound.blend_color != Some(s.blend_color) {
            out.packet(14, 0, &s.blend_color)?;
            self.bound.blend_color = Some(s.blend_color);
        }
        let fog = s.flags & f::FOG != 0;
        if fog && self.bound.fog != Some(s.fog) {
            // SET_CONSTANT_BUFFER, fragment stage, slot zero.
            let [r, g, b, a] = crate::graphics::frame::fog_color(s);
            out.packet(12, 0, &[1, 0, r, g, b, a])?;
            self.bound.fog = Some(s.fog);
        }
        let fs = FS + s.combine() + if fog { f::COMBINES } else { 0 };
        if self.bound.fs != Some(fs) {
            out.packet(31, 0, &[fs, 1])?;
            self.bound.fs = Some(fs);
        }
        self.textured = s.combine() != f::COMBINE_COLOR;
        if self.textured {
            let slot = view?;
            if self.bound.view != Some(slot) {
                out.packet(10, 0, &[1, 0, self::view(slot)])?;
                self.bound.view = Some(slot);
            }
            let (i, create) = self.samplers.lookup([s.sampler, 0, 0], self.bound.sampler);
            let sampler = SAMPLER + i as u32;
            if let Some(evict) = create {
                if evict {
                    out.destroy(7, sampler)?;
                }
                let wrap = |w: u32| [0, 2, 3][w as usize];
                let mip = [2, 0, 1][(s.sampler >> f::MIP_SHIFT & 3) as usize];
                let state = wrap(s.sampler & 3)
                    | wrap((s.sampler >> 2) & 3) << 3
                    | 2 << 6
                    | u32::from(s.sampler & f::MIN_LINEAR != 0) << 9
                    | mip << 11
                    | u32::from(s.sampler & f::MAG_LINEAR != 0) << 13;
                // LOD bias, levels 0 to 16, transparent black border.
                let bias = BIAS[(s.sampler >> f::LOD_BIAS_SHIFT & 0xff) as usize];
                out.create(7, &[sampler, state, bias, 0, 0x4180_0000, 0, 0, 0, 0])?;
            }
            if self.bound.sampler != Some(i) || create.is_some() {
                out.packet(18, 0, &[1, 0, sampler])?;
                self.bound.sampler = Some(i);
            }
        }
        Some(())
    }

    fn triangles(&mut self, out: &mut Out<'_>, data: &[u32]) -> Option<usize> {
        // Inline write, vertex buffer and draw headers.
        let room = out.remaining().checked_sub(12 + 4 + 13)?;
        let n = data
            .len()
            .min(room / TRIANGLE_WORDS * TRIANGLE_WORDS)
            .min(WRITE_WORDS);
        if n == 0 {
            return None;
        }
        let bytes = (n * 4) as u32;
        if self.vbo + bytes > VBO_BYTES {
            // GL orders the rewrite after earlier draws from the same range.
            self.vbo = 0;
        }
        let offset = self.vbo;
        out.inline_write(VBO, 0, [offset, 0, bytes, 1], 0, &data[..n])?;
        out.packet(6, 0, &[STRIDE, offset, VBO])?;
        let count = (n / f::VERTEX_WORDS) as u32;
        out.packet(8, 0, &[0, count, 4, 0, 1, 0, 0, 0, 0, 0, count - 1, 0])?;
        self.vbo += bytes;
        self.draws += 1;
        self.vertices += u64::from(count);
        Some(n)
    }
}

/// virtio-gpu control requests for frame resources, outside SUBMIT_3D.
#[derive(Clone, Copy, Debug)]
pub enum Control {
    /// Two-dimensional texture or buffer: id, target, format, bind,
    /// width, height and last level.
    Create([u32; 7]),
    Attach {
        id: u32,
        address: u64,
        bytes: u32,
    },
    Detach(u32),
    Link(u32),
    Unlink(u32),
    Free(u32),
    /// Whole level-zero plane with tightly packed rows.
    Transfer {
        id: u32,
        width: u32,
        height: u32,
        to_host: bool,
    },
}

impl Control {
    pub fn vbo() -> Self {
        Self::Create([VBO, 0, R8, 16, VBO_BYTES, 1, 0])
    }

    pub fn surface(slot: usize, depth: bool, width: u32, height: u32) -> Self {
        let (format, bind) = if depth { (Z32, 1) } else { (BGRA, 2 | 8) };
        Self::Create([
            surface_resource(slot, depth),
            2,
            format,
            bind,
            width,
            height,
            0,
        ])
    }

    pub fn texture(slot: usize, width: u32, height: u32, levels: u32) -> Self {
        Self::Create([
            texture_resource(slot),
            2,
            RGBA,
            8,
            width,
            height,
            levels - 1,
        ])
    }

    pub fn encode(self, ticket: u64, out: &mut [u32]) -> Option<usize> {
        let (opcode, ctx, body): (u32, u32, &[u32]) = match self {
            Self::Create([id, target, format, bind, w, h, last]) => (
                0x204,
                0,
                &[id, target, format, bind, w, h, 1, 1, last, 0, 0, 0],
            ),
            Self::Attach { id, address, bytes } => (
                0x106,
                0,
                &[id, 1, address as u32, (address >> 32) as u32, bytes, 0],
            ),
            Self::Detach(id) => (0x107, 0, &[id, 0]),
            Self::Link(id) => (0x202, 1, &[id, 0]),
            Self::Unlink(id) => (0x203, 1, &[id, 0]),
            Self::Free(id) => (0x102, 0, &[id, 0]),
            Self::Transfer {
                id,
                width,
                height,
                to_host,
            } => (
                if to_host { 0x205 } else { 0x206 },
                1,
                &[0, 0, 0, width, height, 1, 0, 0, id, 0, width * 4, 0],
            ),
        };
        let n = 6 + body.len();
        let words = out.get_mut(..n)?;
        words[..6].copy_from_slice(&[opcode, 1, ticket as u32, (ticket >> 32) as u32, ctx, 0]);
        words[6..].copy_from_slice(body);
        Some(n)
    }
}

/// Wrap a finished command body, which the caller wrote at word 8.
pub fn submit_header(ticket: u64, packet: &mut [u32], body: usize) -> usize {
    packet[..8].copy_from_slice(&[
        0x207,
        1,
        ticket as u32,
        (ticket >> 32) as u32,
        1,
        0,
        (body * 4) as u32,
        0,
    ]);
    8 + body
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    fn state(flags: u32, blend: u32) -> State {
        State {
            flags,
            blend,
            scissor: [1, 2, 30, 40],
            ..State::default()
        }
    }

    fn find(words: &[u32], header: u32) -> Option<&[u32]> {
        let mut at = 0;
        while at < words.len() {
            let n = (words[at] >> 16) as usize;
            if words[at] & 0xffff == header & 0xffff {
                return Some(&words[at + 1..at + 1 + n]);
            }
            at += 1 + n;
        }
        None
    }

    #[test]
    fn state_maps_gl_terms_to_gallium_objects_and_caches_them() {
        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        e.begin(&mut out, 3, 640, 481).unwrap();
        let fb = find(out.words(), 5).unwrap();
        assert_eq!(fb, [1, surface_object(3, true), surface_object(3, false)]);
        let vp = find(out.words(), 4).unwrap();
        assert_eq!(vp[1], 320f32.to_bits());
        assert_eq!(vp[2], 240.5f32.to_bits());
        // SRC_ALPHA, ONE_MINUS_SRC_ALPHA with RGB writes, LEQUAL depth
        // test without writes, alpha GEQUAL 0.5 and a scissor.
        let blend = f::SRC_ALPHA | f::INV_SRC_ALPHA << 4 | f::ONE << 8 | f::ZERO << 12;
        let flags = f::BLEND
            | f::DEPTH_TEST
            | 3 << f::DEPTH_FUNC_SHIFT
            | f::ALPHA_TEST
            | 6 << f::ALPHA_FUNC_SHIFT
            | f::SCISSOR
            | 7 << f::COLOR_MASK_SHIFT;
        let mut s = state(flags, blend);
        s.alpha_ref = 0.5f32.to_bits();
        let start = out.used();
        e.command(&mut out, &Command::State(s), None).unwrap();
        let words = &out.words()[start..];
        let rt = find(words, 1 | 1 << 8).unwrap()[3];
        assert_eq!(rt & 1, 1);
        assert_eq!((rt >> 4) & 31, 3, "PIPE_BLENDFACTOR_SRC_ALPHA");
        assert_eq!((rt >> 9) & 31, 0x13, "PIPE_BLENDFACTOR_INV_SRC_ALPHA");
        assert_eq!((rt >> 17) & 31, 1);
        assert_eq!((rt >> 22) & 31, 0x11);
        assert_eq!(rt >> 27, 7);
        let dsa = find(words, 1 | 3 << 8).unwrap();
        assert_eq!(dsa[1], 1 | 3 << 2 | 1 << 8 | 6 << 9);
        assert_eq!(dsa[4], 0.5f32.to_bits());
        let rs = find(words, 1 | 2 << 8).unwrap();
        assert_eq!(rs[1] & (1 << 14), 1 << 14);
        assert_eq!(find(words, 15).unwrap(), [0, 1 | 2 << 16, 30 | 40 << 16]);
        // The same state again binds nothing new.
        let again = out.used();
        e.command(&mut out, &Command::State(s), None).unwrap();
        assert_eq!(out.used(), again);
        // A texture combine requires a resolved view.
        let t = state(flags | f::COMBINE_MODULATE << f::COMBINE_SHIFT, blend);
        assert!(e.command(&mut out, &Command::State(t), None).is_none());
    }

    #[test]
    fn fog_binds_its_program_and_color_once() {
        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        let mut s = state(f::FOG | 15 << f::COLOR_MASK_SHIFT, 0);
        s.fog = 0x0000_80ff;
        e.command(&mut out, &Command::State(s), None).unwrap();
        let one = 1f32.to_bits();
        let half = (128.0f32 / 255.0).to_bits();
        assert_eq!(find(out.words(), 12).unwrap(), [1, 0, one, half, 0, one]);
        assert_eq!(find(out.words(), 31).unwrap(), [FS + f::COMBINES, 1]);
        let again = out.used();
        e.command(&mut out, &Command::State(s), None).unwrap();
        assert_eq!(out.used(), again);
        let mut text = [0; 512];
        let program = fragment(f::COMBINES + f::COMBINE_MODULATE, &mut text);
        let program = core::str::from_utf8(program).unwrap();
        assert!(program.contains("MUL TEMP[1], IN[0], TEMP[0]\n"));
        assert!(program.contains("DCL CONST[0]\n") && !program.contains("MUL OUT"));
        assert!(program.ends_with("MOV OUT[0].w, TEMP[1]\nEND\n\0"));
        let plain = fragment(f::COMBINE_COLOR, &mut text);
        assert_eq!(
            plain,
            b"FRAG\nDCL IN[0], GENERIC[0], PERSPECTIVE\nDCL OUT[0], COLOR[0]\nDCL TEMP[0..1]\nMOV OUT[0], IN[0]\nEND\n\0"
        );
        assert_eq!(BIAS[0xf8], (-0.5f32).to_bits());
    }

    #[test]
    fn cache_evicts_least_recent_unbound_objects() {
        let mut e = Encoder::default();
        let mut words = vec![0; 1 << 16];
        let mut out = Out::new(&mut words);
        for i in 0..=CACHE as u32 {
            let s = state(f::DEPTH_TEST | (i & 7) << f::DEPTH_FUNC_SHIFT, 0);
            let mut s = s;
            s.flags |= f::ALPHA_TEST;
            s.alpha_ref = i;
            e.command(&mut out, &Command::State(s), None).unwrap();
        }
        // The 65th DSA replaced the oldest, which had to be destroyed first.
        let words = out.words();
        let destroyed = find(words, 3 | 3 << 8).unwrap();
        assert_eq!(destroyed, [DSA]);
    }

    #[test]
    fn triangles_split_at_packet_room_in_whole_triangles() {
        let mut e = Encoder::default();
        let data = vec![7u32; TRIANGLE_WORDS * 10];
        let mut words = vec![0; 29 + TRIANGLE_WORDS * 4 + 5];
        let mut out = Out::new(&mut words);
        let used = e
            .command(&mut out, &Command::Triangles(&data), None)
            .unwrap();
        assert_eq!(used, TRIANGLE_WORDS * 4);
        let draw = find(out.words(), 8).unwrap();
        assert_eq!(draw[1], 12);
        assert_eq!(draw[10], 11);
        assert!(
            e.command(&mut out, &Command::Triangles(&data), None)
                .is_none()
        );
    }

    #[test]
    fn control_requests_match_virtio_gpu_layouts() {
        let mut out = [0; 32];
        let n = Control::surface(2, true, 640, 480)
            .encode(9, &mut out)
            .unwrap();
        assert_eq!(
            &out[..n],
            &[
                0x204, 1, 9, 0, 0, 0, 0x205, 2, Z32, 1, 640, 480, 1, 1, 0, 0, 0, 0
            ]
        );
        let n = Control::Transfer {
            id: 0x204,
            width: 3,
            height: 2,
            to_host: false,
        }
        .encode(10, &mut out)
        .unwrap();
        assert_eq!(&out[6..n], &[0, 0, 0, 3, 2, 1, 0, 0, 0x204, 0, 12, 0]);
    }
}
