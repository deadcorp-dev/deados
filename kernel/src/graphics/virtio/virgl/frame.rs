//! VirGL backend for deados_abi::graphics::frame. Every frame object lives
//! in a private sub-context, so the fixed triangle pipeline in sub-context
//! zero keeps its bindings. Each packet enters and leaves sub-context one.
//! Gallium enums follow Mesa's p_defines.h, wire layouts virgl_protocol.h.
use super::{BGRA, FLOAT4, R8, Z32, texture::RGBA};
use crate::graphics::frame::{Command, State, half_bits};
use deados_abi::graphics::StreamClip;
use deados_abi::graphics::frame as f;

pub mod compute;

// virgl_hw.h format numbers index the sampler mask. The resource and
// view must agree so component conversion precedes texture filtering.
const SRGBA: u32 = 104;
const RG16: u32 = 49;
const RG32F: u32 = 29;
const RGBA16: u32 = 51;
const RGBA16F: u32 = 94;
const RGB10A2: u32 = 8;
const RG11B10F: u32 = 124;

const Z16: u32 = 16;
// VIRGL_FORMAT_S8_UINT_Z24_UNORM, the byte order of GL_UNSIGNED_INT_24_8.
const S8Z24: u32 = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Formats {
    // All formats in this path fit in the first 128 sampler bits.
    samplers: [u32; 4],
    pub texture_query_lod: bool,
}

impl Formats {
    pub(in crate::graphics::virtio) fn from_caps(words: &[u32]) -> Self {
        // virgl_caps_v1 begins with max_version and a 16-word sampler
        // mask. A rejected capset request returns only the reply header.
        let mut formats = Self::default();
        if words.len() >= 17 && words[0] >= 1 {
            formats.samplers.copy_from_slice(&words[1..5]);
            // virgl_caps_bool_set1 follows all four 16-word masks.
            formats.texture_query_lod = words.get(65).is_some_and(|flags| flags & (1 << 22) != 0);
        }
        formats
    }

    fn supports(self, id: u32) -> bool {
        self.samplers[id as usize / 32] & (1 << (id % 32)) != 0
    }

    pub fn samples(self, format: f::TextureFormat) -> bool {
        self.supports(texture_format(format))
    }

    pub fn samples_bgra(self) -> bool {
        self.supports(BGRA)
    }

    pub fn depth16(self) -> bool {
        self.supports(Z16)
    }

    pub fn stencil8(self) -> bool {
        self.supports(S8Z24)
    }
}

fn surface_format(depth: bool, kind: f::DepthFormat) -> u32 {
    match (depth, kind) {
        (false, _) => BGRA,
        (true, f::DepthFormat::Float32) => Z32,
        (true, f::DepthFormat::Unorm16) => Z16,
        (true, f::DepthFormat::Unorm24Stencil8) => S8Z24,
    }
}

fn texture_format(format: f::TextureFormat) -> u32 {
    match format {
        f::TextureFormat::Rgba8 => RGBA,
        f::TextureFormat::Srgba8 => SRGBA,
        f::TextureFormat::Rg16Unorm => RG16,
        f::TextureFormat::Rg32Float => RG32F,
        f::TextureFormat::Rgba16Unorm => RGBA16,
        f::TextureFormat::Rgba16Float => RGBA16F,
        f::TextureFormat::Rgb10a2Unorm => RGB10A2,
        f::TextureFormat::Rg11b10Float => RG11B10F,
    }
}

pub const SUB_CONTEXT: u32 = 1;
pub const SURFACES: usize = 16;
pub const TEXTURES: usize = 4096;
pub const VBO_BYTES: u32 = 8 << 20;
/// Context resource names. The fixed pipeline and scanout use 1..=13.
pub const VBO: u32 = 0x100;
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
const VE: u32 = 0x80;
const VE_FLOAT: u32 = VE + 1;
const VS_DIRECTIONAL: u32 = VE_FLOAT + 1;
const VE_STREAM: u32 = VS_DIRECTIONAL + 1;
const VE_RESIDENT: u32 = VE_STREAM + 1;
const VS_RESIDENT: u32 = VE_RESIDENT + 1;
const VS_PULL: u32 = VS_RESIDENT + 2;
const SAMPLER: u32 = 0x100;
const BLEND: u32 = 0x400;
const DSA: u32 = 0x500;
const RS: u32 = 0x600;
const CACHE: usize = 64;

pub enum Positions<'a> {
    Inline(&'a [u32]),
    Resident(compute::stream::Positions, StreamClip),
}

// Each pair of position words occupies one float4 fetch. Ignore the
// completion stamps in y and w. Both APIs invert Y for this framebuffer.
// The GL depth interval is [-w,w], while D3D clips against [0,w].
macro_rules! resident_vertex {
    ($depth:literal) => {
        concat!(
            "VERT\nDCL IN[0..2]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\n",
            "DCL TEMP[0]\nMOV OUT[0].x, IN[0].xxxx\nMOV OUT[0].y, -IN[0].zzzz\n",
            $depth,
            "MOV OUT[0].w, IN[1].zzzz\nMOV OUT[1], IN[2]\nEND\n\0"
        )
        .as_bytes()
    };
}
const RESIDENT_VS: [&[u8]; 2] = [
    resident_vertex!("MOV OUT[0].z, IN[1].xxxx\n"),
    resident_vertex!(
        "ADD TEMP[0].z, IN[1].xxxx, -IN[1].zzzz\nADD OUT[0].z, TEMP[0].zzzz, IN[1].xxxx\n"
    ),
];

fn surface_object(slot: usize, depth: bool) -> u32 {
    0x800 + 2 * slot as u32 + u32::from(depth)
}

fn view(slot: usize) -> u32 {
    0x10000 + slot as u32
}

const VERTEX: &[u8] = b"VERT\nDCL IN[0..2]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\nDCL OUT[2], GENERIC[1]\nMOV OUT[0], IN[0]\nMOV OUT[1], IN[1]\nMOV OUT[2], IN[2]\nEND\n\0";

// Raw normals occupy the float color attribute. Transform and optionally
// normalize before summing the eight terms. The conventional Direct3D
// path rounds to byte colors at the vertex, before interpolation.
macro_rules! diffuse {
    ($axis:literal, $color:literal) => {
        concat!(
            "DP3 TEMP[1].x, TEMP[0], CONST[",
            stringify!($axis),
            "]\n",
            "MAX TEMP[1].x, TEMP[1].xxxx, IMM[0].xxxx\n",
            "MAD TEMP[2].xyz, TEMP[1].xxxx, CONST[",
            stringify!($color),
            "], TEMP[2]\n"
        )
    };
}

const _: () = assert!(f::DIRECTIONAL_WORDS == 80);
const DIRECTIONAL: &[u8] = concat!(
    "VERT
DCL IN[0..2]
DCL OUT[0], POSITION
DCL OUT[1], GENERIC[0]
DCL OUT[2], GENERIC[1]
DCL CONST[0..19]
DCL TEMP[0..2]
IMM[0] FLT32 {0.0, 1.0, 255.0, 0.5}
IMM[1] FLT32 {1.0e-30, 0.003921568627451, 0.0, 0.0}
MOV OUT[0], IN[0]
MOV OUT[2], IN[2]
DP3 TEMP[0].x, IN[1], CONST[0]
DP3 TEMP[0].y, IN[1], CONST[1]
DP3 TEMP[0].z, IN[1], CONST[2]
DP3 TEMP[1].x, TEMP[0], TEMP[0]
MAX TEMP[1].x, TEMP[1].xxxx, IMM[1].xxxx
RSQ TEMP[1].x, TEMP[1].xxxx
LRP TEMP[1].x, CONST[0].wwww, TEMP[1].xxxx, IMM[0].yyyy
MUL TEMP[0].xyz, TEMP[0], TEMP[1].xxxx
MOV TEMP[2], CONST[3]
",
    diffuse!(4, 5),
    diffuse!(6, 7),
    diffuse!(8, 9),
    diffuse!(10, 11),
    diffuse!(12, 13),
    diffuse!(14, 15),
    diffuse!(16, 17),
    diffuse!(18, 19),
    "MOV_SAT TEMP[2], TEMP[2]
MUL TEMP[0], TEMP[2], IMM[0].zzzz
ADD TEMP[0], TEMP[0], IMM[0].wwww
FLR TEMP[0], TEMP[0]
MUL TEMP[0], TEMP[0], IMM[1].yyyy
LRP OUT[1], CONST[1].wwww, TEMP[2], TEMP[0]
END\n\0"
)
.as_bytes();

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
    "MUL OUT[0], IN[0], IN[1]\n",
    "ADD OUT[0], TEMP[0], TEMP[1]\n",
    "MUL OUT[0], TEMP[0], TEMP[1]\n",
    "ADD_SAT OUT[0].xyz, TEMP[0], TEMP[1]\nMUL OUT[0].w, TEMP[0], TEMP[1]\n",
    "MUL TEMP[0], TEMP[0], IN[0]\nMUL OUT[0], TEMP[0], TEMP[1]\n",
    "MUL TEMP[0], TEMP[0], TEMP[1]\nMUL OUT[0], TEMP[0], IN[0]\n",
];

/// Fragment programs: every combine mode, then each again with fog.
const PROGRAMS: u32 = 2 * f::COMBINES;
const LIMITED: u32 = PROGRAMS + f::COMBINES;
const FILTER_FS: u32 = FS + 2 * LIMITED;
// Mask bits 0 and 1 select explicit mip filtering per unit. Bit 2
// limits coordinates on either or both units using two box constants.
const PAIR_CLAMP: u32 = 4;
const PAIR_FS: u32 = FILTER_FS + f::COMBINE_REPLACE_ALPHA + 1;
const PAIR_MODES: u32 = f::COMBINES - f::COMBINE_TEXTURE_ADD;
const PAIR_PROGRAMS: u32 = 7 * PAIR_MODES;
const _: () = assert!(PAIR_FS + PAIR_PROGRAMS <= VE && PAIR_PROGRAMS <= 64);

// Some native UNORM8 filters truncate the result after interpolation.
// Compute the footprint before snapping either axis, select min or mag
// from CONST[0].xy, then form integer or 1/256 weights. Four point reads
// at texel centers retain the sampler's wrap, mirror and border rules.
// Round the four fetched colors back to byte units before the two lerps
// so halfway cases remain exact through the final rounding.
const FILTER_SOURCE: &str = "FRAG
DCL IN[0], GENERIC[0], PERSPECTIVE
DCL IN[1], GENERIC[1], PERSPECTIVE
DCL SAMP[0]
DCL SVIEW[0], 2D, FLOAT
DCL CONST[0]
DCL OUT[0], COLOR[0]
DCL TEMP[0..8]
IMM[0] FLT32 {0.0, 0.5, 1.0, 1.001}
IMM[1] FLT32 {256.0, 0.00390625, 255.0, 0.00392156862745}
TXQ TEMP[0].xy, IMM[0].xxxx, SAMP[0], 2D
U2F TEMP[0].xy, TEMP[0]
RCP TEMP[0].z, TEMP[0].xxxx
RCP TEMP[0].w, TEMP[0].yyyy
RCP TEMP[1].w, IN[1].wwww
MUL TEMP[1].xy, IN[1], TEMP[1].wwww
MUL TEMP[1].xy, TEMP[1], TEMP[0]
DDX TEMP[2].xy, TEMP[1]
DDY TEMP[3].xy, TEMP[1]
DP2 TEMP[2].x, TEMP[2], TEMP[2]
DP2 TEMP[3].x, TEMP[3], TEMP[3]
MAX TEMP[2].x, TEMP[2].xxxx, TEMP[3].xxxx
SLT TEMP[2].x, IMM[0].wwww, TEMP[2].xxxx
LRP TEMP[2].x, TEMP[2].xxxx, CONST[0].xxxx, CONST[0].yyyy
ADD TEMP[1].xy, TEMP[1], -IMM[0].yyyy
FRC TEMP[3].xy, TEMP[1]
ADD TEMP[4].xy, TEMP[3], IMM[0].yyyy
FLR TEMP[4].xy, TEMP[4]
MAD TEMP[3].xy, TEMP[3], IMM[1].xxxx, IMM[0].yyyy
FLR TEMP[3].xy, TEMP[3]
MUL TEMP[3].xy, TEMP[3], IMM[1].yyyy
LRP TEMP[3].xy, TEMP[2].xxxx, TEMP[3], TEMP[4]
FLR TEMP[1].xy, TEMP[1]
ADD TEMP[1].xy, TEMP[1], IMM[0].yyyy
ADD TEMP[1].zw, TEMP[1].xyxy, IMM[0].zzzz
MUL TEMP[1], TEMP[1], TEMP[0].zwzw
MOV TEMP[4].w, IMM[0].xxxx
MOV TEMP[4].xy, TEMP[1]
TXL TEMP[5], TEMP[4], SAMP[0], 2D
MOV TEMP[4].x, TEMP[1].zzzz
TXL TEMP[6], TEMP[4], SAMP[0], 2D
MOV TEMP[4].y, TEMP[1].wwww
TXL TEMP[8], TEMP[4], SAMP[0], 2D
MOV TEMP[4].x, TEMP[1].xxxx
TXL TEMP[7], TEMP[4], SAMP[0], 2D
MUL TEMP[5], TEMP[5], IMM[1].zzzz
MUL TEMP[6], TEMP[6], IMM[1].zzzz
MUL TEMP[7], TEMP[7], IMM[1].zzzz
MUL TEMP[8], TEMP[8], IMM[1].zzzz
ROUND TEMP[5], TEMP[5]
ROUND TEMP[6], TEMP[6]
ROUND TEMP[7], TEMP[7]
ROUND TEMP[8], TEMP[8]
LRP TEMP[5], TEMP[3].xxxx, TEMP[6], TEMP[5]
LRP TEMP[7], TEMP[3].xxxx, TEMP[8], TEMP[7]
LRP TEMP[0], TEMP[3].yyyy, TEMP[7], TEMP[5]
ADD TEMP[0], TEMP[0], IMM[0].yyyy
FLR TEMP[0], TEMP[0]
MUL TEMP[0], TEMP[0], IMM[1].wwww
";

// Clamp after perspective division and LOD selection. Clamping at the
// vertices would smear an edge across the triangle. Measuring derivatives
// afterwards would magnify a texture even under strong minification.
const PROJECT: &str = "RCP TEMP[2].w, IN[1].wwww
MUL TEMP[2].xy, IN[1], TEMP[2].wwww
";
const LIMIT_COORDS: &str = "MAX TEMP[2].xy, TEMP[2], CONST[1]
MIN TEMP[2].xy, TEMP[2], CONST[1].zwzw
";
const GRADIENTS: &str = "DDX TEMP[0].xy, TEMP[2]
DDY TEMP[1].xy, TEMP[2]
";

// Sample each mip with the requested spatial filter. Some hosts truncate
// a native RGBA8 mip blend. Query the projected coordinates' LOD, add
// the signed bias, clamp and round to eight fractional bits before interpolating
// the two typed samples in floating point (D3D11.3 section 7.18.16).
// Both lookups need the same spatial filter, even when the lower mip is
// zero. For positive LOD, request at least 0.25 from the nearest-mip
// sampler so level zero still uses minification. Test before rounding.
// The sampler has zero bias. The view clamps both lookups to its last mip.
// TEMP[2] holds the lookup coordinates and TEMP[3] holds the LOD.
// The result stays in TEMP[unit] throughout the other unit's lookup.
#[rustfmt::skip]
macro_rules! mip_sample {
    ($unit:literal) => {
        concat!(
            "ADD TEMP[3].x, TEMP[3].yyyy, CONST[", $unit, "].xxxx\n",
            "MAX TEMP[3].x, TEMP[3].xxxx, CONST[", $unit, "].yyyy\n",
            "MIN TEMP[3].x, TEMP[3].xxxx, CONST[", $unit, "].zzzz\n",
            "CMP TEMP[3].y, -TEMP[3].xxxx, IMM[0].zzzz, IMM[0].wwww\n",
            "MUL TEMP[3].x, TEMP[3].xxxx, IMM[0].xxxx\n",
            "ROUND TEMP[3].x, TEMP[3].xxxx\n",
            "MUL TEMP[3].x, TEMP[3].xxxx, IMM[0].yyyy\n",
            "FLR TEMP[2].w, TEMP[3].xxxx\n",
            "MAX TEMP[2].w, TEMP[2].wwww, TEMP[3].yyyy\n",
            "TXL TEMP[", $unit, "], TEMP[2], SAMP[", $unit, "], 2D\n",
            "CEIL TEMP[2].w, TEMP[3].xxxx\n",
            "TXL TEMP[2], TEMP[2], SAMP[", $unit, "], 2D\n",
            "FRC TEMP[3].x, TEMP[3].xxxx\n",
            "LRP TEMP[", $unit, "], TEMP[3].xxxx, TEMP[2], TEMP[", $unit, "]\n",
        )
    };
}

const MIP_IMM: &str = "IMM[0] FLT32 {256.0, 0.00390625, 0.25, 0.0}\n";
const FIRST_LOD: &str = "LODQ TEMP[3].xy, TEMP[2], SAMP[0], 2D\n";
const SECOND_LOD: &str = "LODQ TEMP[3].xy, TEMP[2], SAMP[1], 2D\n";

/// NUL-terminated TGSI text of fragment program `program`.
fn fragment(program: u32, text: &mut [u8]) -> &[u8] {
    build_fragment(program, 0, text)
}

fn build_fragment(program: u32, pair_mask: u32, text: &mut [u8]) -> &[u8] {
    let limited = program >= LIMITED;
    let program = program % LIMITED;
    let combine = program % f::COMBINES;
    let fog = (f::COMBINES..PROGRAMS).contains(&program);
    let mip = program >= PROGRAMS;
    let textured = f::samples_texture(combine);
    let pair = f::texture_pair(combine);
    let mut len = 0;
    let mut put = |part: &str| {
        let part = part.as_bytes();
        text[len..len + part.len()].copy_from_slice(part);
        len += part.len();
    };
    put("FRAG\nDCL IN[0], GENERIC[0], PERSPECTIVE\n");
    if textured || fog || combine == f::COMBINE_PRODUCT {
        put("DCL IN[1], GENERIC[1], PERSPECTIVE\n");
    }
    if textured {
        put("DCL SAMP[0]\nDCL SVIEW[0], 2D, FLOAT\n");
        if pair {
            put("DCL SAMP[1]\nDCL SVIEW[1], 2D, FLOAT\n");
        }
    }
    put("DCL OUT[0], COLOR[0]\n");
    let pair_clamp = pair_mask & PAIR_CLAMP != 0;
    if pair_clamp {
        put("DCL CONST[0..3]\n");
    } else if limited || pair_mask != 0 {
        put("DCL CONST[0..1]\n");
    } else if mip || fog {
        put("DCL CONST[0]\n");
    }
    if pair {
        // Save the first result in TEMP[0] throughout the second read.
        // Query the footprint before limiting either coordinate. Native
        // samples use the original gradients even outside the image.
        if pair_clamp {
            put("DCL TEMP[0..4]\n");
        } else if pair_mask != 0 {
            put("DCL TEMP[0..3]\n");
        } else {
            put("DCL TEMP[0..1]\n");
        }
        if pair_mask & 3 != 0 {
            put(MIP_IMM);
        }
        for unit in 0..2 {
            let explicit = pair_mask & (1 << unit) != 0;
            if !explicit && !pair_clamp {
                put([
                    "TEX TEMP[0], IN[1], SAMP[0], 2D\n",
                    "TEX TEMP[1], IN[1].zwzw, SAMP[1], 2D\n",
                ][unit]);
                continue;
            }
            put(["MOV TEMP[2].xy, IN[1]\n", "MOV TEMP[2].xy, IN[1].zwzw\n"][unit]);
            if explicit {
                put([FIRST_LOD, SECOND_LOD][unit]);
            } else {
                put("DDX TEMP[3].xy, TEMP[2]\nDDY TEMP[4].xy, TEMP[2]\n");
            }
            if pair_clamp {
                put([
                    "MAX TEMP[2].xy, TEMP[2], CONST[2]\nMIN TEMP[2].xy, TEMP[2], CONST[2].zwzw\n",
                    "MAX TEMP[2].xy, TEMP[2], CONST[3]\nMIN TEMP[2].xy, TEMP[2], CONST[3].zwzw\n",
                ][unit]);
            }
            if explicit {
                put([mip_sample!(0), mip_sample!(1)][unit]);
            } else {
                put([
                    "TXD TEMP[0], TEMP[2], TEMP[3], TEMP[4], SAMP[0], 2D\n",
                    "TXD TEMP[1], TEMP[2], TEMP[3], TEMP[4], SAMP[1], 2D\n",
                ][unit]);
            }
        }
    } else if mip || limited {
        put("DCL TEMP[0..3]\n");
        if mip {
            put(MIP_IMM);
        }
        put(PROJECT);
        if mip {
            put(FIRST_LOD);
        } else {
            put(GRADIENTS);
        }
        if limited {
            put(LIMIT_COORDS);
        }
        if mip {
            put(mip_sample!(0));
        } else {
            put("TXD TEMP[0], TEMP[2], TEMP[0], TEMP[1], SAMP[0], 2D\n");
        }
    } else {
        put("DCL TEMP[0..1]\n");
        if textured {
            put("TXP TEMP[0], IN[1], SAMP[0], 2D\n");
        }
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

/// The frame decoder bounds both unsigned limits before translation.
const LIMIT: [u32; f::LAST_LOD as usize + 1] = {
    let mut table = [0; f::LAST_LOD as usize + 1];
    let mut i = 0;
    while i < table.len() {
        table[i] = (i as f32 / 16.0).to_bits();
        i += 1;
    }
    table
};

fn sampler_lod(sampler: u32) -> [u32; 3] {
    [
        BIAS[(sampler >> f::LOD_BIAS_SHIFT & 0xff) as usize],
        LIMIT[f::lod_min(sampler) as usize],
        LIMIT[f::lod_max(sampler) as usize],
    ]
}

// Clamp the biased query once. Applying fractional limits to
// individual lookups could move them to different levels.
fn explicit_lod(sampling: &mut u32) -> [u32; 4] {
    let [bias, min, max] = sampler_lod(*sampling);
    *sampling = *sampling & ((1 << f::MIP_SHIFT) - 1) | f::MIP_NEAREST << f::MIP_SHIFT;
    [bias, min, max, 0]
}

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
    pub fn resume(words: &'a mut [u32], used: usize) -> Option<Self> {
        let mut out = Self::new(words);
        if used > out.limit {
            return None;
        }
        out.used = used;
        Some(out)
    }
    /// Append the scanout copy in the primary context after the frame
    /// encoder has left its private sub-context. No second submit header.
    pub fn present(
        &mut self,
        slot: usize,
        dst: super::Region,
        screen: super::Region,
        mask: Option<&super::CursorMask>,
        cursor: &mut super::CursorCache,
    ) -> Option<()> {
        let mut tail = super::Stream {
            words: self.words.get_mut(self.used..self.limit)?,
            cursor,
            used: 0,
        };
        tail.publish_frame(slot, dst, screen, mask)?;
        self.used += tail.used;
        Some(())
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
/// Entries in use or selected for a pending bind cannot be evicted.
struct Cache<const N: usize = 3> {
    keys: [[u32; N]; CACHE],
    stamps: [u32; CACHE],
    live: u64,
    clock: u32,
}

impl<const N: usize> Default for Cache<N> {
    fn default() -> Self {
        Self {
            keys: [[0; N]; CACHE],
            stamps: [0; CACHE],
            live: 0,
            clock: 0,
        }
    }
}

impl<const N: usize> Cache<N> {
    /// Returns the slot and whether the caller must (re)create it.
    fn lookup(&mut self, key: [u32; N], bound: &[Option<usize>]) -> (usize, Option<bool>) {
        let (i, change) = self.select(&key, bound);
        self.commit(i, key, change);
        (i, change)
    }

    /// Selecting a victim does not promise that its replacement reached
    /// a command buffer. Encoders that can roll back commit after success.
    fn select(&self, key: &[u32; N], bound: &[Option<usize>]) -> (usize, Option<bool>) {
        if let Some(i) = (0..CACHE).find(|&i| self.live >> i & 1 != 0 && &self.keys[i] == key) {
            return (i, None);
        }
        let now = self.clock.wrapping_add(1);
        let i = (0..CACHE)
            .find(|&i| self.live >> i & 1 == 0)
            .unwrap_or_else(|| {
                (0..CACHE)
                    .filter(|&i| !bound.contains(&Some(i)))
                    .max_by_key(|&i| now.wrapping_sub(self.stamps[i]))
                    .unwrap()
            });
        let evict = self.live >> i & 1 != 0;
        (i, Some(evict))
    }

    fn commit(&mut self, i: usize, key: [u32; N], change: Option<bool>) {
        self.clock = self.clock.wrapping_add(1);
        self.stamps[i] = self.clock;
        if change.is_some() {
            self.keys[i] = key;
            self.live |= 1 << i;
        }
    }
}

// One mirror period is [-1, 1]. Legacy GL_CLAMP stops at zero on
// the left. Leave any unrestricted axis alone, even on the other unit.
fn coordinate_box(flags: u32, sampler: u32, limits: [u32; 2]) -> [u32; 4] {
    let axis = |flag, wrap| {
        if flags & flag == 0 {
            [f32::MIN.to_bits(), f32::MAX.to_bits()]
        } else {
            let low = if wrap == f::WRAP_MIRROR {
                (-1f32).to_bits()
            } else {
                0
            };
            [low, 1f32.to_bits()]
        }
    };
    let [l, r] = axis(limits[0], sampler & 3);
    let [t, b] = axis(limits[1], sampler >> 2 & 3);
    [l, t, r, b]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Constants {
    One([u32; 4]),
    Two([[u32; 4]; 2]),
    Four([[u32; 4]; 4]),
}

impl Constants {
    fn bind(&self, out: &mut Out<'_>) -> Option<()> {
        // SET_CONSTANT_BUFFER replaces the whole slot, including
        // unchanged vectors when only one sampler changes.
        let data = match self {
            Self::One(v) => v.as_slice(),
            Self::Two(v) => v.as_flattened(),
            Self::Four(v) => v.as_flattened(),
        };
        let mut words = [0; 18];
        words[0] = 1;
        words[2..2 + data.len()].copy_from_slice(data);
        out.packet(12, 0, &words[..2 + data.len()])
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Bound {
    color: f::VertexColor,
    directional: bool,
    surface: Option<(usize, u32, u32)>,
    blend: Option<usize>,
    dsa: Option<usize>,
    stencil_ref: Option<u32>,
    rs: Option<usize>,
    fs: Option<u32>,
    views: Option<(usize, Option<usize>)>,
    samplers: [Option<usize>; 2],
    scissor: Option<[u32; 4]>,
    blend_color: Option<[u32; 4]>,
    constant: Option<Constants>,
}

pub enum CopyTarget {
    Surface(usize, u32, u32),
    Texture(usize),
    ExistingTexture(usize),
}

/// Mirrors the host bindings of the private sub-context. It stays valid
/// across packets and clients until the device is reset.
#[derive(Default)]
pub struct Encoder {
    stream_layout: bool,
    resident_programs: u8,
    pull_programs: u8,
    started: bool,
    mip_programs: bool,
    directional_program: bool,
    filter_programs: u32,
    pair_programs: u64,
    blend: Cache,
    dsa: Cache<4>,
    rs: Cache,
    samplers: Cache<6>,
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
        out.create(
            5,
            &[
                VE_FLOAT, 0, 0, 0, FLOAT4, 16, 0, 0, FLOAT4, 32, 0, 0, FLOAT4,
            ],
        )?;
        out.bind(5, VE)?;
        out.shader(VS, 0, VERTEX)?;
        out.packet(31, 0, &[VS, 0])?;
        let mut text = [0; 1024];
        for program in 0..PROGRAMS {
            let pair = f::texture_pair(program % f::COMBINES);
            if program == f::COMBINES + f::COMBINE_PRODUCT || pair && program >= f::COMBINES {
                continue;
            }
            out.shader(FS + program, 1, fragment(program, &mut text))?;
            if !pair && f::samples_texture(program % f::COMBINES) {
                let limited = program + LIMITED;
                out.shader(FS + limited, 1, fragment(limited, &mut text))?;
            }
        }
        out.packet(28, 0, &[0])?;
        self.started = true;
        Some(())
    }

    // Only create LODQ programs for devices advertising the operation.
    // Called in the same sub-context as the first mipmapped view.
    pub fn enable_mip_filter(&mut self, out: &mut Out<'_>) -> Option<()> {
        if !self.mip_programs {
            let mut text = [0; 1024];
            for combine in [f::COMBINE_REPLACE, f::COMBINE_MODULATE] {
                for program in [PROGRAMS + combine, LIMITED + PROGRAMS + combine] {
                    out.shader(FS + program, 1, fragment(program, &mut text))?;
                }
            }
            self.mip_programs = true;
        }
        Some(())
    }

    pub fn enter(out: &mut Out<'_>) -> Option<()> {
        out.packet(28, 0, &[SUB_CONTEXT])
    }

    /// Enter the sub-context and select the surface for following draws.
    pub fn begin(&mut self, out: &mut Out<'_>, slot: usize, width: u32, height: u32) -> Option<()> {
        Self::enter(out)?;
        // A previous pass may have sampled this image. Unbind before
        // making it writable again, including when it occupied unit one.
        self.unbind_view(out, TEXTURES + slot)?;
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
    pub fn create_surface(
        &mut self,
        out: &mut Out<'_>,
        slot: usize,
        kind: f::DepthFormat,
        sampleable: bool,
    ) -> Option<()> {
        for depth in [false, true] {
            let format = surface_format(depth, kind);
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
        if sampleable {
            Self::image_view(out, TEXTURES + slot, surface_resource(slot, false), 1, BGRA)?;
        }
        Some(())
    }

    pub fn release_surface(
        &mut self,
        out: &mut Out<'_>,
        slot: usize,
        sampleable: bool,
    ) -> Option<()> {
        if sampleable {
            self.release_view(out, TEXTURES + slot)?;
        }
        if self.bound.surface.is_some_and(|s| s.0 == slot) {
            out.packet(5, 0, &[0, 0])?;
            self.bound.surface = None;
        }
        out.destroy(8, surface_object(slot, false))?;
        out.destroy(8, surface_object(slot, true))
    }

    pub fn create_view(
        &mut self,
        out: &mut Out<'_>,
        slot: usize,
        levels: u32,
        format: f::TextureFormat,
    ) -> Option<()> {
        Self::typed_view(out, slot, levels, texture_format(format))
    }

    fn typed_view(out: &mut Out<'_>, slot: usize, levels: u32, format: u32) -> Option<()> {
        Self::image_view(out, slot, texture_resource(slot), levels, format)
    }

    fn image_view(
        out: &mut Out<'_>,
        slot: usize,
        resource: u32,
        levels: u32,
        format: u32,
    ) -> Option<()> {
        let xyzw = 1 << 3 | 2 << 6 | 3 << 9;
        out.create(
            6,
            &[view(slot), resource, format, 0, (levels - 1) << 8, xyzw],
        )
    }

    /// RESOURCE_COPY_REGION between distinct BGRA resources at level zero.
    pub fn copy_color(
        out: &mut Out<'_>,
        source: usize,
        [x, y, w, h]: [u32; 4],
        target: CopyTarget,
    ) -> Option<()> {
        if source >= SURFACES || w == 0 || h == 0 {
            return None;
        }
        let (dst, dx, dy) = match target {
            CopyTarget::Surface(slot, u, v) if slot < SURFACES && slot != source => {
                (surface_resource(slot, false), u, v)
            }
            CopyTarget::Texture(slot) | CopyTarget::ExistingTexture(slot) if slot < TEXTURES => {
                (texture_resource(slot), 0, 0)
            }
            _ => return None,
        };
        let src = surface_resource(source, false);
        out.packet(17, 0, &[dst, 0, dx, dy, 0, src, 0, x, y, 0, w, h, 1])?;
        if let CopyTarget::Texture(slot) = target {
            Self::typed_view(out, slot, 1, BGRA)?;
        }
        Some(())
    }

    pub fn release_view(&mut self, out: &mut Out<'_>, slot: usize) -> Option<()> {
        self.unbind_view(out, slot)?;
        out.destroy(6, view(slot))
    }

    fn unbind_view(&mut self, out: &mut Out<'_>, slot: usize) -> Option<()> {
        if let Some((first, second)) = self.bound.views
            && (slot == first || second == Some(slot))
        {
            // A single view can occupy both positions. Drop both binding
            // references before the slot can be recycled.
            out.packet(10, 0, &[1, 0, 0, 0][..3 + usize::from(second.is_some())])?;
            self.bound.views = None;
        }
        Some(())
    }

    pub fn upload(
        out: &mut Out<'_>,
        slot: usize,
        level: u32,
        width: u32,
        row_words: u32,
        y: u32,
        data: &[u32],
    ) -> Option<()> {
        if data.is_empty()
            || data.len() > UPLOAD_WORDS
            || !(row_words == width || Some(row_words) == width.checked_mul(2))
            || row_words == 0
            || !data.len().is_multiple_of(row_words as usize)
        {
            return None;
        }
        let rows = data.len() as u32 / row_words;
        out.inline_write(
            texture_resource(slot),
            level,
            [0, y, width, rows],
            row_words * 4,
            data,
        )
    }

    /// Emit a rounded-filter program only on first use. Check room
    /// for the entire state before emitting or changing any bindings.
    fn filter_program(&mut self, out: &mut Out<'_>, combine: u32) -> Option<()> {
        let bit = 1 << combine;
        if self.filter_programs & bit == 0 {
            let body = COMBINE[combine as usize];
            let end = b"END\n\0";
            let mut text = [0; 2048];
            let size = FILTER_SOURCE.len() + body.len() + end.len();
            if out.remaining() < STATE_BUDGET + 6 + size.div_ceil(4) {
                return None;
            }
            let mut len = 0;
            for part in [FILTER_SOURCE.as_bytes(), body.as_bytes(), end] {
                text.get_mut(len..len + part.len())?.copy_from_slice(part);
                len += part.len();
            }
            out.shader(FILTER_FS + combine, 1, &text[..len])?;
            self.filter_programs |= bit;
        }
        Some(())
    }

    /// Create a variant only when a pair needs interpolation or clamping.
    /// No bindings or cache entries may change if this packet is full.
    fn pair_program(&mut self, out: &mut Out<'_>, combine: u32, mask: u32) -> Option<u32> {
        let index = (mask - 1) * PAIR_MODES + (combine - f::COMBINE_TEXTURE_ADD);
        let id = PAIR_FS + index;
        let bit = 1 << index;
        if self.pair_programs & bit == 0 {
            let mut text = [0; 2048];
            let source = build_fragment(combine, mask, &mut text);
            if out.remaining() < STATE_BUDGET + 6 + source.len().div_ceil(4) {
                return None;
            }
            out.shader(id, 1, source)?;
            self.pair_programs |= bit;
        }
        Some(id)
    }

    /// Translate one decoded command. Triangles consume as many whole
    /// triangles as fit and return the number of words used.
    pub fn command(
        &mut self,
        out: &mut Out<'_>,
        command: &Command<'_>,
        views: Option<(usize, Option<usize>)>,
    ) -> Option<usize> {
        match *command {
            Command::State(s) => {
                if out.remaining() < STATE_BUDGET {
                    return None;
                }
                if s.flags & f::FILTER_UNORM8 != 0 {
                    self.filter_program(out, s.combine())?;
                }
                self.state(out, &s, views, 0)?;
                Some(0)
            }
            Command::Clear {
                buffers,
                color,
                depth,
            } => {
                let pipe = (buffers & 1) << 2 | (buffers & 6) >> 1;
                let [r, g, b, a] = color;
                out.packet(7, 0, &[pipe, r, g, b, a, depth[0], depth[1], buffers >> 8])?;
                Some(0)
            }
            Command::Triangles(color, data) => self.triangles(out, color, data, None),
            Command::Directional(lights, data) => {
                self.triangles(out, f::VertexColor::Float32, data, Some(lights))
            }
        }
    }

    fn state(
        &mut self,
        out: &mut Out<'_>,
        s: &State,
        views: Option<(usize, Option<usize>)>,
        cull: u32,
    ) -> Option<()> {
        let linear_mip = |word: u32| word >> f::MIP_SHIFT & 3 == f::MIP_LINEAR;
        let pair = f::texture_pair(s.combine());
        let limited = s.flags & (f::LIMIT_S | f::LIMIT_T) != 0;
        let mut pair_mask = if self.mip_programs && pair {
            u32::from(linear_mip(s.sampler)) | u32::from(linear_mip(s.second_sampler)) << 1
        } else {
            0
        };
        if pair && (limited || s.flags & (f::SECOND_LIMIT_S | f::SECOND_LIMIT_T) != 0) {
            pair_mask |= PAIR_CLAMP;
        }
        let pair_fs = if pair_mask != 0 {
            Some(self.pair_program(out, s.combine(), pair_mask)?)
        } else {
            None
        };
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
        let (i, create) = self.blend.lookup([rt, 0, 0], &[self.bound.blend]);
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
        // The frame face words match VIRGL_OBJ_DSA_S1 and S2. References
        // change independently and do not require a new DSA object.
        let [cw, ccw, refs] = s.stencil;
        let (i, create) = self.dsa.lookup([s0, cw, ccw, reference], &[self.bound.dsa]);
        if let Some(evict) = create {
            if evict {
                out.destroy(3, DSA + i as u32)?;
            }
            out.create(3, &[DSA + i as u32, s0, cw, ccw, reference])?;
        }
        if self.bound.dsa != Some(i) || create.is_some() {
            out.bind(3, DSA + i as u32)?;
            self.bound.dsa = Some(i);
        }
        if cw != 0 && self.bound.stencil_ref != Some(refs) {
            out.packet(13, 0, &[refs])?;
            self.bound.stencil_ref = Some(refs);
        }
        // Depth clip and half-integer pixel centers. Only resident
        // positions can reach the device without CPU face selection.
        let scissor = s.flags & f::SCISSOR != 0;
        let offset = s.flags & f::OFFSET != 0;
        let r0 = 2 | 1 << 29 | cull << 8 | u32::from(scissor) << 14 | u32::from(offset) << 20;
        let [factor, units] = if offset { s.offset } else { [0; 2] };
        let (i, create) = self.rs.lookup([r0, units, factor], &[self.bound.rs]);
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
        let mip = self.mip_programs
            && !fog
            && matches!(s.combine(), f::COMBINE_REPLACE | f::COMBINE_MODULATE)
            && linear_mip(s.sampler);
        let mut sampling = s.sampler;
        let mut second_sampling = s.second_sampler;
        let base = FS + s.combine();
        let first_box = || coordinate_box(s.flags, s.sampler, [f::LIMIT_S, f::LIMIT_T]);
        let (fs, constant) = if let Some(id) = pair_fs {
            // A native TEX beside a pair of TXL reads still needs its
            // own sampler bias and bounds. Clear only the explicit unit.
            let first = if pair_mask & 1 != 0 {
                explicit_lod(&mut sampling)
            } else {
                [0; 4]
            };
            let second = if pair_mask & 2 != 0 {
                explicit_lod(&mut second_sampling)
            } else {
                [0; 4]
            };
            let data = if pair_mask & PAIR_CLAMP != 0 {
                let other = coordinate_box(
                    s.flags,
                    s.second_sampler,
                    [f::SECOND_LIMIT_S, f::SECOND_LIMIT_T],
                );
                Constants::Four([first, second, first_box(), other])
            } else {
                Constants::Two([first, second])
            };
            (id, Some(data))
        } else if s.flags & f::FILTER_UNORM8 != 0 {
            let linear = |bit| {
                if s.sampler & bit != 0 {
                    1f32.to_bits()
                } else {
                    0
                }
            };
            sampling &= !(f::MIN_LINEAR | f::MAG_LINEAR);
            (
                FILTER_FS + s.combine(),
                Some(Constants::One([
                    linear(f::MIN_LINEAR),
                    linear(f::MAG_LINEAR),
                    0,
                    0,
                ])),
            )
        } else {
            let (program, data) = if mip {
                (base + PROGRAMS, Some(explicit_lod(&mut sampling)))
            } else if fog {
                (
                    base + f::COMBINES,
                    Some(crate::graphics::frame::fog_color(s)),
                )
            } else {
                (base, None)
            };
            if limited {
                (
                    program + LIMITED,
                    Some(Constants::Two([data.unwrap_or([0; 4]), first_box()])),
                )
            } else {
                (program, data.map(Constants::One))
            }
        };
        if let Some(key) = constant
            && self.bound.constant != Some(key)
        {
            key.bind(out)?;
            self.bound.constant = Some(key);
        }
        if self.bound.fs != Some(fs) {
            out.packet(31, 0, &[fs, 1])?;
            self.bound.fs = Some(fs);
        }
        self.textured = f::samples_texture(s.combine());
        if self.textured {
            let (slot, second) = views?;
            if f::texture_pair(s.combine()) != second.is_some() {
                return None;
            }
            // Keep both current bindings alive until a single packet
            // switches units. The second lookup also protects the first
            // selection, even if neither object was previously bound.
            let first = self.sampler(out, sampling, s.border, None)?;
            let other = if second.is_none() {
                None
            } else if s.flags & f::SEPARATE_SAMPLERS == 0 {
                Some(self.sampler(out, sampling, s.border, Some(first))?)
            } else {
                Some(self.sampler(
                    out,
                    second_sampling,
                    s.second_border.unwrap_or(s.border),
                    Some(first),
                )?)
            };
            let selected = [Some(first), other];
            if self.bound.views != views {
                let clear_second = self.bound.views.is_some_and(|(_, old)| old.is_some());
                let ids = [1, 0, view(slot), second.map_or(0, view)];
                out.packet(
                    10,
                    0,
                    &ids[..3 + usize::from(second.is_some() || clear_second)],
                )?;
                self.bound.views = views;
            }
            if self.bound.samplers != selected {
                let id = |i: usize| SAMPLER + i as u32;
                // Bind exactly the active sampler array. Views are
                // detached separately when a unit stops sampling.
                let ids = [1, 0, id(first), other.map_or(0, id)];
                out.packet(18, 0, &ids[..3 + usize::from(other.is_some())])?;
                self.bound.samplers = selected;
            }
        }
        Some(())
    }

    fn sampler(
        &mut self,
        out: &mut Out<'_>,
        sampling: u32,
        border: [u32; 4],
        pending: Option<usize>,
    ) -> Option<usize> {
        // virgl_protocol.h, VIRGL_OBJ_SAMPLER_STATE_BORDER_COLOR.
        // An edge or repeat sampler never consumes the other unit's border.
        let [r, g, b, a] = if f::uses_border(sampling) {
            border
        } else {
            [0; 4]
        };
        let [left, right] = self.bound.samplers;
        // Keep independently filtered units in distinct cache entries.
        // A sampler previously used on the other unit can otherwise
        // retain an obsolete binding on some renderers.
        let unit = u32::from(pending.is_some());
        let (i, create) = self
            .samplers
            .lookup([unit, sampling, r, g, b, a], &[left, right, pending]);
        if let Some(evict) = create {
            let sampler = SAMPLER + i as u32;
            if evict {
                out.destroy(7, sampler)?;
            }
            // PIPE_TEX_WRAP_REPEAT, CLAMP_TO_EDGE, CLAMP_TO_BORDER,
            // MIRROR_REPEAT. All four two-bit values are defined.
            let wrap = |w: u32| [0, 2, 3, 4][w as usize];
            let mip = [2, 0, 1][(sampling >> f::MIP_SHIFT & 3) as usize];
            let state = wrap(sampling & 3)
                | wrap((sampling >> 2) & 3) << 3
                | 2 << 6
                | u32::from(sampling & f::MIN_LINEAR != 0) << 9
                | mip << 11
                | u32::from(sampling & f::MAG_LINEAR != 0) << 13;
            let [bias, min, max] = sampler_lod(sampling);
            out.create(7, &[sampler, state, bias, min, max, r, g, b, a])?;
        }
        Some(i)
    }

    fn stream_cull(clip: StreamClip) -> u32 {
        // The shader reverses Y for this top-down framebuffer. With
        // FRONT_CCW clear the default D3D winding is PIPE_FACE_FRONT.
        match clip {
            StreamClip::D3dCullClockwise => 1,
            StreamClip::D3dCullCounterclockwise => 2,
            _ => 0,
        }
    }

    /// Fetch all inputs in the vertex shader. No application address,
    /// element array or vertex payload occurs in this packet.
    pub fn pull_vertices(
        &mut self,
        out: &mut Out<'_>,
        state: &State,
        fetch: &compute::stream::VertexFetch,
    ) -> Option<()> {
        let combine = if fetch.texture.is_some() {
            f::COMBINE_REPLACE
        } else {
            f::COMBINE_COLOR
        };
        if state.combine() != combine || out.remaining() < STATE_BUDGET + 1536 {
            return None;
        }
        if state.flags & f::FILTER_UNORM8 != 0 {
            self.filter_program(out, combine)?;
        }
        let views = fetch.texture.map(|slot| (slot, None));
        self.state(out, state, views, Self::stream_cull(fetch.clip))?;
        let variant = fetch.program();
        let bit = 1 << variant;
        fetch.bind(out, VS_PULL + variant as u32, self.pull_programs & bit == 0)?;
        self.pull_programs |= bit;
        // A vertex-id-only program consumes no attributes. Bind a
        // constant-stride-zero source for the ordinary vertex layout
        // so no previous draw's buffer offsets survive this one.
        out.bind(5, VE)?;
        out.packet(6, 0, &[0, 0, VBO])?;
        let n = fetch.count;
        out.packet(8, 0, &[0, n, 4, 0, 1, 0, 0, 0, 0, 0, n - 1, 0])?;
        out.packet(34, 0, &[0, 0, 0, 0, 0])?;
        out.packet(31, 0, &[VS, 0])?;
        self.bound.color = f::VertexColor::Unorm8;
        self.bound.directional = false;
        self.vertices += u64::from(n);
        self.draws += 1;
        Some(())
    }

    /// Inline positions retain the existing projected-vertex path. A
    /// resident draw transfers only the two referenced ranges on-device.
    pub fn stream_colors(
        &mut self,
        out: &mut Out<'_>,
        state: &State,
        positions: Positions<'_>,
        colors: &compute::stream::Colors,
    ) -> Option<()> {
        let n = colors.count;
        let (stride, cull) = match &positions {
            Positions::Inline(data) if data.len() == n as usize * 4 => (16, 0),
            Positions::Resident(range, clip) if range.count == n => (32, Self::stream_cull(*clip)),
            _ => return None,
        };
        if state.combine() != f::COMBINE_COLOR || out.remaining() < STATE_BUDGET {
            return None;
        }
        self.state(out, state, None, cull)?;
        let bytes = n * stride;
        let rgba_bytes = n * 8;
        if self.vbo + bytes + rgba_bytes > VBO_BYTES {
            self.vbo = 0;
        }
        // VirGL requires distinct shader-buffer and vertex-buffer bind flags.
        let copy = |out: &mut Out<'_>, dst, [step, offset, buffer]: [u32; 3]| {
            out.packet(
                17,
                0,
                &[VBO, 0, dst, 0, 0, buffer, 0, offset, 0, 0, step * n, 1, 1],
            )
        };
        let (layout, shader) = match positions {
            Positions::Inline(data) => {
                if !self.stream_layout {
                    out.create(
                        5,
                        &[VE_STREAM, 0, 0, 0, FLOAT4, 0, 0, 1, RGBA, 0, 0, 0, FLOAT4],
                    )?;
                    self.stream_layout = true;
                }
                out.inline_write(VBO, 0, [self.vbo, 0, bytes, 1], 0, data)?;
                (VE_STREAM, VS)
            }
            Positions::Resident(range, clip) => {
                if self.resident_programs == 0 {
                    out.create(
                        5,
                        &[
                            VE_RESIDENT,
                            0,
                            0,
                            0,
                            FLOAT4,
                            16,
                            0,
                            0,
                            FLOAT4,
                            0,
                            0,
                            1,
                            RGBA,
                        ],
                    )?;
                }
                let index = usize::from(clip != StreamClip::Gl);
                let shader = VS_RESIDENT + index as u32;
                if self.resident_programs & (1 << index) == 0 {
                    out.shader(shader, 0, RESIDENT_VS[index])?;
                    self.resident_programs |= 1 << index;
                }
                copy(out, self.vbo, range.binding())?;
                (VE_RESIDENT, shader)
            }
        };
        if self.bound.directional || shader != VS {
            out.packet(31, 0, &[shader, 0])?;
            self.bound.directional = false;
        }
        let rgba = self.vbo + bytes;
        copy(out, rgba, colors.binding())?;
        out.bind(5, layout)?;
        out.packet(6, 0, &[stride, self.vbo, VBO, 8, rgba, VBO])?;
        out.packet(8, 0, &[0, n, 4, 0, 1, 0, 0, 0, 0, 0, n - 1, 0])?;
        out.bind(5, VE)?;
        if shader != VS {
            out.packet(31, 0, &[VS, 0])?;
        }
        self.bound.color = f::VertexColor::Unorm8;
        self.vbo += bytes + rgba_bytes;
        self.vertices += u64::from(n);
        self.draws += 1;
        Some(())
    }

    fn triangles(
        &mut self,
        out: &mut Out<'_>,
        color: f::VertexColor,
        data: &[u32],
        lights: Option<&[u32; f::DIRECTIONAL_WORDS]>,
    ) -> Option<usize> {
        // Reserve every switch and at least one full triangle before
        // mutating the binding cache. The inline length is 16 bits.
        let switch = self.bound.color != color;
        let lit = lights.is_some();
        let change_vs = lit != self.bound.directional;
        let create = lit && !self.directional_program;
        let overhead = 12
            + 4
            + 13
            + 2 * usize::from(switch)
            + 3 * usize::from(change_vs)
            + (3 + f::DIRECTIONAL_WORDS) * usize::from(lit)
            + (6 + DIRECTIONAL.len().div_ceil(4)) * usize::from(create);
        let room = out.remaining().checked_sub(overhead)?;
        let triangle = 3 * color.words();
        let n = data.len().min(room).min(0xffff - 11) / triangle * triangle;
        if n == 0 {
            return None;
        }
        if create {
            out.shader(VS_DIRECTIONAL, 0, DIRECTIONAL)?;
            self.directional_program = true;
        }
        if change_vs {
            out.packet(31, 0, &[if lit { VS_DIRECTIONAL } else { VS }, 0])?;
            self.bound.directional = lit;
        }
        if let Some(constants) = lights {
            // Always replace every vertex constant, including unused lights,
            // on each packet. A different process may have used this context.
            let mut words = [0; 2 + f::DIRECTIONAL_WORDS];
            words[2..].copy_from_slice(constants);
            out.packet(12, 0, &words)?;
        }
        if switch {
            out.bind(
                5,
                match color {
                    f::VertexColor::Unorm8 => VE,
                    f::VertexColor::Float32 => VE_FLOAT,
                },
            )?;
            self.bound.color = color;
        }
        let bytes = (n * 4) as u32;
        if self.vbo + bytes > VBO_BYTES {
            // GL orders the rewrite after earlier draws from the same range.
            self.vbo = 0;
        }
        let offset = self.vbo;
        out.inline_write(VBO, 0, [offset, 0, bytes, 1], 0, &data[..n])?;
        out.packet(6, 0, &[(color.words() * 4) as u32, offset, VBO])?;
        let count = (n / color.words()) as u32;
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
    ReadBuffer {
        id: u32,
        start: u32,
        bytes: u32,
    },
    /// Tightly packed level-zero plane or a prefix of a byte buffer.
    Transfer {
        id: u32,
        width: u32,
        height: u32,
        stride: u32,
        to_host: bool,
    },
}

impl Control {
    pub fn vbo() -> Self {
        Self::Create([VBO, 0, R8, 16, VBO_BYTES, 1, 0])
    }

    pub fn surface(
        slot: usize,
        depth: bool,
        width: u32,
        height: u32,
        kind: f::DepthFormat,
    ) -> Self {
        let format = surface_format(depth, kind);
        let bind = if depth { 1 } else { 2 | 8 };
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

    pub fn snapshot(slot: usize, width: u32, height: u32) -> Self {
        Self::Create([texture_resource(slot), 2, BGRA, 2 | 8, width, height, 0])
    }

    pub fn texture(
        slot: usize,
        width: u32,
        height: u32,
        levels: u32,
        format: f::TextureFormat,
    ) -> Self {
        Self::Create([
            texture_resource(slot),
            2,
            texture_format(format),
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
            Self::ReadBuffer { id, start, bytes } => {
                // Keep each immutable range at its own backing offset.
                // A later read must not clobber another sleeping reader.
                (0x206, 1, &[start, 0, 0, bytes, 1, 1, start, 0, id, 0, 0, 0])
            }
            Self::Transfer {
                id,
                width,
                height,
                stride,
                to_host,
            } => (
                if to_host { 0x205 } else { 0x206 },
                1,
                &[0, 0, 0, width, height, 1, 0, 0, id, 0, stride, 0],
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
        super::SUBMIT_3D,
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

    fn packets(mut words: &[u32], header: u32) -> impl Iterator<Item = &[u32]> {
        core::iter::from_fn(move || {
            while let Some((&tag, tail)) = words.split_first() {
                let (body, next) = tail.split_at((tag >> 16) as usize);
                words = next;
                if tag & 0xffff == header & 0xffff {
                    return Some(body);
                }
            }
            None
        })
    }

    fn find(words: &[u32], header: u32) -> Option<&[u32]> {
        packets(words, header).next()
    }

    #[test]
    fn indexed_fetch_checks_elements_and_binds_storage_without_copies() {
        use compute::stream::{Job, Source, Streams};
        let mut streams = Streams::default();
        let mut ops = [[0; 2]; 8];
        ops[0] = [30, 1];
        let mut create = |owner, count| {
            streams
                .reserve(
                    owner,
                    &Job {
                        count,
                        patch: None,
                        mask: None,
                        second: None,
                        first: None,
                        source: 0,
                        ops,
                    },
                )
                .unwrap()
                .id
        };
        let c = create(1, 5);
        let p = create(1, 18);
        let i = create(1, 4);
        let other = create(2, 8);
        let clip = StreamClip::D3d as u32;
        let source = |id, start, width| Source::decode(&[p, 2, clip, id, start, width]);
        assert!(source(i, 0, 1).is_none());
        assert!(Source::decode(&[p, 2, clip, i, 0]).is_none());
        let fetch = |src| streams.vertex_fetch(1, c, 1, 6, src, None);
        let good = source(i, 2, 2).unwrap();
        assert!(fetch(source(other, 0, 2).unwrap()).is_none());
        assert!(fetch(source(i, u32::MAX, 2).unwrap()).is_none());
        assert!(fetch(source(i, 3, 2).unwrap()).is_none());
        assert!(fetch(source(i, 0, 4).unwrap()).is_none());
        assert!(fetch(Source { id: other, ..good }).is_none());
        assert!(
            fetch(Source {
                first_word: 15,
                ..good
            })
            .is_none()
        );
        assert!(
            fetch(Source {
                indices: None,
                ..good
            })
            .is_none()
        );
        let bounded = |pos, attr| Source::decode(&[p, 2, clip, i, 2, 2, pos, attr]).unwrap();
        assert!(fetch(bounded(19, 4)).is_none());
        assert!(fetch(bounded(14, 6)).is_none());
        assert!(fetch(bounded(5, 3)).is_none());
        assert!(fetch(bounded(14, 1)).is_none());
        assert!(Source::decode(&[p, 2, clip, i, 2, 2, 14]).is_none());
        let mut scratch = [0; 2048];
        let mut out = Out::new(&mut scratch);
        Encoder::default()
            .pull_vertices(&mut out, &state(0, 0), &fetch(bounded(14, 3)).unwrap())
            .unwrap();
        let data = packets(out.words(), 12).find(|v| v[0] == 0).unwrap();
        assert_eq!((data[3], data[5]), (3, 2));
        let indexed = fetch(good).unwrap();
        let mut encoder = Encoder::default();
        let mut scratch = [0; 2048];
        for first in [true, false] {
            let mut out = Out::new(&mut scratch);
            encoder
                .pull_vertices(&mut out, &state(0, 0), &indexed)
                .unwrap();
            let words = out.words();
            assert!(find(words, 9).is_none() && find(words, 17).is_none());
            assert_eq!(find(words, 1 | 4 << 8).is_some(), first);
            let constants = packets(words, 12).find(|v| v[0] == 0).unwrap();
            assert_eq!((constants[3], constants[5]), (4, 4));
            assert_eq!(&constants[7..], [2, 1, 65535]);
            assert_eq!(find(words, 8).unwrap()[1], 6);
            assert_eq!(packets(words, 34).last().unwrap(), [0; 5]);
            assert_eq!(packets(words, 31).last().unwrap(), [VS, 0]);
            assert_eq!(encoder.vbo, 0);
        }
        let wide = streams
            .vertex_fetch(1, c, 1, 3, source(i, 1, 4).unwrap(), None)
            .unwrap();
        let mut out = Out::new(&mut scratch);
        encoder
            .pull_vertices(&mut out, &state(0, 0), &wide)
            .unwrap();
        assert_eq!(&find(out.words(), 12).unwrap()[7..], [1, 0, u32::MAX]);
        assert!(streams.vertex_fetch(1, c, 4, 6, good, Some(7)).is_none());
        let uv = streams.vertex_fetch(1, c, 1, 6, good, Some(7)).unwrap();
        let mut out = Out::new(&mut scratch);
        assert!(encoder.pull_vertices(&mut out, &state(0, 0), &uv).is_none());
        let mut textured = state(f::COMBINE_REPLACE << f::COMBINE_SHIFT, 0);
        textured.texture = 42;
        encoder.pull_vertices(&mut out, &textured, &uv).unwrap();
        let words = out.words();
        assert_eq!(find(words, 12).unwrap()[5], 2);
        assert!(find(words, 9).is_none() && find(words, 17).is_none());
        assert!(words.contains(&view(7)));
        streams.release(1, i).unwrap();
        assert!(streams.vertex_fetch(1, c, 1, 6, good, None).is_none());
        assert!(streams.vertex_fetch(1, c, 1, 6, good, Some(7)).is_none());
    }

    #[test]
    fn resident_vertices_copy_only_referenced_words_and_restore_layout() {
        use compute::stream::{Job, Streams};
        let mut streams = Streams::default();
        let mut ops = [[0; 2]; 8];
        ops[0] = [30, 1];
        let job = Job {
            patch: None,
            mask: None,
            second: None,
            first: None,
            count: 48,
            source: 0,
            ops,
        };
        let id = streams.reserve(9, &job).unwrap().id;
        let colors = streams.colors(9, id, 42, 6).unwrap();
        let mut encoder = Encoder::default();
        let mut scratch = [0; 2048];
        for (clip, face) in [
            (StreamClip::D3dCullClockwise, 1),
            (StreamClip::D3dCullCounterclockwise, 2),
            (StreamClip::Gl, 0),
        ] {
            let mut out = Out::new(&mut scratch);
            let range = streams.positions(9, id, 4, 6).unwrap();
            let base = encoder.vbo;
            encoder
                .stream_colors(
                    &mut out,
                    &state(0, 0),
                    Positions::Resident(range, clip),
                    &colors,
                )
                .unwrap();
            let words = out.words();
            assert!(find(words, 9).is_none());
            assert_eq!(find(words, 1 | 2 << 8).unwrap()[1] >> 8 & 3, face);
            let mut copies = packets(words, 17);
            let a = copies.next().unwrap();
            assert_eq!((a[2], a[7], a[10]), (base, 32, 192));
            let b = copies.next().unwrap();
            assert_eq!((b[2], b[7], b[10]), (base + 192, 336, 48));
            assert!(copies.next().is_none());
            assert_eq!(find(words, 6).unwrap(), [32, base, VBO, 8, base + 192, VBO]);
            assert_eq!(packets(words, 2 | 5 << 8).last().unwrap(), [VE]);
            assert_eq!(packets(words, 31).last().unwrap(), [VS, 0]);
            assert_eq!(encoder.vbo, base + 240);
        }
    }

    #[test]
    fn surface_view_borrows_color_storage_and_unbinds_before_write_or_destroy() {
        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        let slot = 2;
        let sample = TEXTURES + slot;
        e.create_surface(&mut out, slot, f::DepthFormat::Float32, true)
            .unwrap();
        let created = find(out.words(), 1 | 6 << 8).unwrap();
        assert_eq!(
            &created[..5],
            &[view(sample), surface_resource(slot, false), BGRA, 0, 0]
        );
        e.begin(&mut out, 1, 64, 48).unwrap();
        let s = state(f::COMBINE_REPLACE << f::COMBINE_SHIFT, 0);
        e.command(&mut out, &Command::State(s), Some((sample, None)))
            .unwrap();
        assert_eq!(find(out.words(), 10).unwrap(), [1, 0, view(sample)]);
        let at = out.used();
        e.begin(&mut out, slot, 64, 48).unwrap();
        let switch = &out.words()[at..];
        assert_eq!(find(switch, 10).unwrap(), [1, 0, 0]);
        assert_eq!(switch[2] & 0xffff, 10);
        assert_eq!(switch[6] & 0xffff, 5);
        assert_eq!(e.bound.views, None);
        e.begin(&mut out, 1, 64, 48).unwrap();
        e.bound.views = Some((0, Some(sample)));
        let at = out.used();
        e.release_surface(&mut out, slot, true).unwrap();
        let release = &out.words()[at..];
        assert_eq!(find(release, 10).unwrap(), [1, 0, 0, 0]);
        assert_eq!(find(release, 3 | 6 << 8).unwrap(), [view(sample)]);
        assert_eq!(e.bound.views, None);
        assert!(find(out.words(), 17).is_none());
    }

    #[test]
    fn color_copy_preserves_offsets_and_creates_only_snapshot_views() {
        let mut words = [0; 32];
        let mut out = Out::new(&mut words);
        let rect = [4, 2, 11, 3];
        let src = surface_resource(3, false);
        let dst = surface_resource(5, false);
        for bad in [
            CopyTarget::Surface(3, 0, 0),
            CopyTarget::Surface(SURFACES, 0, 0),
            CopyTarget::Texture(TEXTURES),
            CopyTarget::ExistingTexture(TEXTURES),
        ] {
            assert!(Encoder::copy_color(&mut out, 3, rect, bad).is_none());
        }
        assert_eq!(out.used(), 0);
        Encoder::copy_color(&mut out, 3, rect, CopyTarget::Surface(5, 8, 3)).unwrap();
        assert_eq!(
            find(out.words(), 17).unwrap(),
            &[dst, 0, 8, 3, 0, src, 0, 4, 2, 0, 11, 3, 1]
        );
        assert_eq!(out.used(), 14);

        let tex = texture_resource(3);
        Control::snapshot(3, 11, 3).encode(1, &mut words).unwrap();
        assert_eq!(&words[6..15], &[tex, 2, BGRA, 10, 11, 3, 1, 1, 0]);
        let mut out = Out::new(&mut words);
        Encoder::copy_color(&mut out, 3, rect, CopyTarget::Texture(3)).unwrap();
        assert_eq!(
            find(out.words(), 17).unwrap(),
            &[tex, 0, 0, 0, 0, src, 0, 4, 2, 0, 11, 3, 1]
        );
        assert_eq!(
            &find(out.words(), 1 | 6 << 8).unwrap()[..5],
            &[view(3), tex, BGRA, 0, 0]
        );
        let mut out = Out::new(&mut words);
        Encoder::copy_color(&mut out, 3, rect, CopyTarget::ExistingTexture(3)).unwrap();
        assert_eq!(find(out.words(), 17).unwrap()[0], tex);
        assert!(find(out.words(), 1 | 6 << 8).is_none());
    }

    #[test]
    fn sampling_format_matches_the_resource_for_every_mip() {
        use f::TextureFormat::*;
        let formats = [
            (Rgba8, 67, 1),
            (Srgba8, 104, 1),
            (Rg16Unorm, 49, 1),
            (Rg32Float, 29, 2),
            (Rgba16Unorm, 51, 2),
            (Rgba16Float, 94, 2),
            (Rgb10a2Unorm, 8, 1),
            (Rg11b10Float, 124, 1),
        ];
        for (kind, format, stride) in formats {
            assert_eq!(kind.words(), stride);
            let mut caps = [0; 17];
            caps[0] = 1;
            caps[1 + format as usize / 32] = 1 << (format % 32);
            assert!(!Formats::from_caps(&caps[..16]).samples(kind));
            for (other, _, _) in formats {
                assert_eq!(Formats::from_caps(&caps).samples(other), other == kind);
            }
            let mut words = [0; 32];
            Control::texture(7, 9, 5, 4, kind)
                .encode(1, &mut words)
                .unwrap();
            assert_eq!(
                &words[6..15],
                &[texture_resource(7), 2, format, 8, 9, 5, 1, 1, 3]
            );
            let mut out = Out::new(&mut words);
            Encoder::default()
                .create_view(&mut out, 7, 4, kind)
                .unwrap();
            let v = find(out.words(), 1 | 6 << 8).unwrap();
            assert_eq!(&v[..5], &[view(7), texture_resource(7), format, 0, 3 << 8]);
        }
    }

    #[test]
    fn inline_texture_upload_distinguishes_texel_width_from_data_stride() {
        let mut words = vec![0; UPLOAD_WORDS + 12];
        let mut out = Out::new(&mut words);
        for (width, stride, count) in [(3, 6, 5), (3, 6, 7), (0, 0, 1), (2, 3, 6), (1, 1, 0)] {
            assert!(Encoder::upload(&mut out, 1, 0, width, stride, 0, &vec![0; count]).is_none());
        }
        assert_eq!(out.used(), 0);
        let pixels = vec![u32::MAX; UPLOAD_WORDS + 2];
        assert!(Encoder::upload(&mut out, 1, 0, 1, 2, 0, &pixels).is_none());
        let n = (UPLOAD_WORDS / 4096) * 4096;
        Encoder::upload(&mut out, 1, 2, 2048, 4096, 15, &pixels[..n]).unwrap();
        let data = find(out.words(), 9).unwrap();
        assert_eq!(
            &data[..11],
            &[texture_resource(1), 2, 0, 16384, 0, 0, 15, 0, 2048, 15, 1]
        );
        assert_eq!(&data[11..], &pixels[..n]);
    }

    #[test]
    fn depth_stencil_faces_clear_and_references_are_independent() {
        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        e.create_surface(&mut out, 2, f::DepthFormat::Unorm24Stencil8, false)
            .unwrap();
        assert_eq!(out.words()[9], 20);
        e.begin(&mut out, 2, 64, 48).unwrap();
        let mut s = state(f::DEPTH_TEST, 0);
        let cw = f::stencil_face(2, [1, 3, 5], 0x7f, 0xa5);
        let ccw = f::stencil_face(7, [0, 2, 6], 0xff, 0x0f);
        assert_eq!(
            cw,
            1 | 2 << 1 | 1 << 4 | 5 << 7 | 3 << 10 | 0x7f << 13 | 0xa5 << 21
        );
        s.stencil = [cw, ccw, 0x5689];
        let at = out.used();
        e.command(&mut out, &Command::State(s), None).unwrap();
        let w = &out.words()[at..];
        assert_eq!(&find(w, 1 | 3 << 8).unwrap()[2..4], &[cw, ccw]);
        assert_eq!(find(w, 13).unwrap(), [0x5689]);
        s.stencil[2] = 0x2356;
        let at = out.used();
        e.command(&mut out, &Command::State(s), None).unwrap();
        assert_eq!(&out.words()[at..], &[13 | 1 << 16, 0x2356]);
        s.stencil[1] = cw;
        let at = out.used();
        e.command(&mut out, &Command::State(s), None).unwrap();
        assert_eq!(find(&out.words()[at..], 1 | 3 << 8).unwrap()[3], cw);
        for (buffers, pipe) in [(0xab04, 2), (0xab06, 3), (0xab07, 7)] {
            let at = out.used();
            e.command(
                &mut out,
                &Command::Clear {
                    buffers,
                    color: [0; 4],
                    depth: [0; 2],
                },
                None,
            )
            .unwrap();
            assert_eq!(
                find(&out.words()[at..], 7).unwrap(),
                [pipe, 0, 0, 0, 0, 0, 0, 0xab]
            );
        }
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
    fn rounded_filters_keep_point_taps_and_rebind_the_original_sampler() {
        let one = 1f32.to_bits();
        for mode in f::COMBINE_MODULATE..=f::COMBINE_REPLACE_ALPHA {
            let mut s = state(f::FILTER_UNORM8 | mode << f::COMBINE_SHIFT, 0);
            s.texture = 7;
            s.sampler = f::MAG_LINEAR | f::WRAP_MIRROR;
            let mut e = Encoder::default();
            let mut words = vec![0; 2048];
            let mut short = Out::new(&mut words[..STATE_BUDGET + RESERVE]);
            let view = Some((2, None));
            assert!(e.command(&mut short, &Command::State(s), view).is_none());
            assert_eq!(short.used(), 0);
            assert_eq!(e.filter_programs, 0);
            let mut out = Out::new(&mut words);
            e.command(&mut out, &Command::State(s), view).unwrap();
            let shader = find(out.words(), 1 | 4 << 8).unwrap();
            assert_eq!(shader[0], FILTER_FS + mode);
            assert_eq!(find(out.words(), 31).unwrap(), [FILTER_FS + mode, 1]);
            assert_eq!(find(out.words(), 12).unwrap(), [1, 0, 0, one, 0, 0]);
            let sampler = find(out.words(), 1 | 7 << 8).unwrap();
            assert_eq!(sampler[1] & (7 | 1 << 9 | 1 << 13), 4);
            let start = out.used();
            e.command(&mut out, &Command::State(s), view).unwrap();
            assert_eq!(start, out.used());
            s.sampler ^= f::MIN_LINEAR | f::MAG_LINEAR;
            e.command(&mut out, &Command::State(s), view).unwrap();
            let delta = &out.words()[start..];
            assert_eq!(find(delta, 12).unwrap(), [1, 0, one, 0, 0, 0]);
            assert!(find(delta, 1 | 4 << 8).is_none());
            assert!(find(delta, 1 | 7 << 8).is_none());
            let start = out.used();
            s.flags &= !f::FILTER_UNORM8;
            e.command(&mut out, &Command::State(s), view).unwrap();
            let delta = &out.words()[start..];
            assert_eq!(find(delta, 31).unwrap(), [FS + mode, 1]);
            assert_ne!(find(delta, 1 | 7 << 8).unwrap()[1] & (1 << 9), 0);
        }
    }

    #[test]
    fn explicit_mip_filter_requires_lod_query_and_keeps_bias_out_of_the_sampler() {
        let mut caps = [0; 77];
        caps[65] = 1 << 22;
        assert!(!Formats::from_caps(&caps).texture_query_lod);
        caps[0] = 1;
        assert!(!Formats::from_caps(&caps[..65]).texture_query_lod);
        assert!(Formats::from_caps(&caps).texture_query_lod);
        caps[65] = (1 << 21) | (1 << 23);
        assert!(!Formats::from_caps(&caps).texture_query_lod);

        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        let mut s = state(f::COMBINE_REPLACE << f::COMBINE_SHIFT, 0);
        s.texture = 1;
        s.sampler = f::MIP_LINEAR << f::MIP_SHIFT
            | 8 << f::LOD_BIAS_SHIFT
            | 12 << f::LOD_MIN_SHIFT
            | 21 << f::LOD_MAX_SHIFT;
        let range = [0.75f32.to_bits(), 1.25f32.to_bits()];
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let original = find(out.words(), 1 | 7 << 8).unwrap();
        assert_eq!(original[2], 0.5f32.to_bits());
        assert_eq!(original[3..5], range);
        assert_eq!(find(out.words(), 31).unwrap(), [FS + f::COMBINE_REPLACE, 1]);

        e.enable_mip_filter(&mut out).unwrap();
        let start = out.used();
        e.enable_mip_filter(&mut out).unwrap();
        assert_eq!(start, out.used());
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let changed = &out.words()[start..];
        let sampler = find(changed, 1 | 7 << 8).unwrap();
        assert_eq!(sampler[1] >> 11 & 3, 0);
        assert_eq!(sampler[2..5], [0, 0, 11f32.to_bits()]);
        assert_eq!(
            find(changed, 12).unwrap(),
            [1, 0, 0.5f32.to_bits(), range[0], range[1], 0]
        );
        assert_eq!(
            find(changed, 31).unwrap(),
            [FS + PROGRAMS + f::COMBINE_REPLACE, 1]
        );

        let start = out.used();
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        assert_eq!(start, out.used());
        // Change just the limits. The shader constants must change,
        // but the explicit lookups still share one unclamped sampler.
        s.sampler = f::MIP_LINEAR << f::MIP_SHIFT | 8 << f::LOD_BIAS_SHIFT | 1 << f::LOD_MAX_SHIFT;
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let changed = &out.words()[start..];
        assert_eq!(find(changed, 12).unwrap()[3..5], [0, 0]);
        assert!(find(changed, 1 | 7 << 8).is_none());
        let start = out.used();
        s.sampler = f::MIP_LINEAR << f::MIP_SHIFT | 0xf8 << f::LOD_BIAS_SHIFT;
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let changed = &out.words()[start..];
        assert_eq!(find(changed, 12).unwrap()[2], (-0.5f32).to_bits());
        assert!(find(changed, 1 | 7 << 8).is_none());
        s.flags |= f::FOG;
        let start = out.used();
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        assert_eq!(find(&out.words()[start..], 12).unwrap()[5], 1f32.to_bits());
        s.flags &= !f::FOG;
        let start = out.used();
        for (filters, expected) in [
            (f::MAG_LINEAR, 1 << 13),
            (f::MIN_LINEAR, 1 << 9),
            (f::MAG_LINEAR | f::MIN_LINEAR, 1 << 13 | 1 << 9),
        ] {
            let at = out.used();
            s.sampler = s.sampler & !(f::MAG_LINEAR | f::MIN_LINEAR) | filters;
            e.command(&mut out, &Command::State(s), Some((0, None)))
                .unwrap();
            let changed = &out.words()[at..];
            let sampler = find(changed, 1 | 7 << 8).unwrap();
            // The nearest-mip sampler keeps both spatial modes and no bias.
            assert_eq!(sampler[1] >> 9, expected >> 9);
            assert_eq!(sampler[2..5], [0, 0, 11f32.to_bits()]);
            assert_eq!(e.bound.fs, Some(FS + PROGRAMS + f::COMBINE_REPLACE));
            assert_eq!(find(changed, 12).is_some(), at == start);
        }
        assert_eq!(
            find(&out.words()[start..], 12).unwrap()[2],
            (-0.5f32).to_bits()
        );
    }

    #[test]
    fn coordinate_limits_preserve_derivatives_mip_and_fog_constants() {
        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        let mode = f::COMBINE_MODULATE;
        let mut s = state(mode << f::COMBINE_SHIFT | f::LIMIT_S, 0);
        s.texture = 1;
        s.sampler = f::WRAP_MIRROR | f::WRAP_BORDER << 2 | f::MIN_LINEAR | f::MAG_LINEAR;
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        assert_eq!(find(out.words(), 31).unwrap(), [FS + LIMITED + mode, 1]);
        let bounds = [-1., f32::MIN, 1., f32::MAX].map(f32::to_bits);
        assert_eq!(&find(out.words(), 12).unwrap()[6..], &bounds);

        s.flags |= f::LIMIT_T | f::FOG;
        s.fog = 0xff;
        let start = out.used();
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let packet = &out.words()[start..];
        let c = find(packet, 12).unwrap();
        assert_eq!(c[2..6], crate::graphics::frame::fog_color(&s));
        assert_eq!(c[6..], [-1., 0., 1., 1.].map(f32::to_bits));
        assert!(find(packet, 1 | 7 << 8).is_none());
        e.enable_mip_filter(&mut out).unwrap();
        s.flags &= !f::FOG;
        s.sampler |= f::MIP_LINEAR << f::MIP_SHIFT | 8 << f::LOD_BIAS_SHIFT;
        let start = out.used();
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let packet = &out.words()[start..];
        assert_eq!(find(packet, 12).unwrap()[2], 0.5f32.to_bits());
        assert_eq!(find(packet, 31).unwrap()[0], FS + LIMITED + PROGRAMS + mode);
        s.flags &= !(f::LIMIT_T | f::LIMIT_S);
        let start = out.used();
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        assert_eq!(find(&out.words()[start..], 12).unwrap().len(), 6);

        let mut text = [0; 1024];
        for (program, before, after) in [(mode, "DDY", "TXD"), (PROGRAMS + mode, "LODQ", "TXL")] {
            let code = core::str::from_utf8(fragment(LIMITED + program, &mut text)).unwrap();
            let clamp = code.find("MAX TEMP[2].xy").unwrap();
            assert!(code.find(before).unwrap() < clamp && code.find(after).unwrap() > clamp);
        }
    }

    #[test]
    fn sampler_cache_includes_all_four_border_components() {
        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        let mut s = state(f::COMBINE_MODULATE << f::COMBINE_SHIFT, 0);
        s.texture = 1;
        s.sampler = f::WRAP_BORDER;
        s.border = [0.25f32, 0.5, 0.75, 1.].map(f32::to_bits);
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let original = find(out.words(), 1 | 7 << 8).unwrap()[0];
        for i in 0..4 {
            let at = out.used();
            let mut changed = s;
            changed.border[i] = 0;
            e.command(&mut out, &Command::State(changed), Some((0, None)))
                .unwrap();
            let packet = &out.words()[at..];
            let sampler = find(packet, 1 | 7 << 8).unwrap();
            assert_ne!(sampler[0], original);
            assert_eq!(sampler[5..], changed.border);
            assert!(find(packet, 10).is_none());
            let at = out.used();
            e.command(&mut out, &Command::State(s), Some((0, None)))
                .unwrap();
            let packet = &out.words()[at..];
            assert_eq!(find(packet, 18).unwrap(), [1, 0, original]);
            assert!(find(packet, 1 | 7 << 8).is_none());
        }
    }

    #[test]
    fn sampler_keeps_mirror_and_border_on_independent_axes() {
        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        let mut s = state(f::COMBINE_MODULATE << f::COMBINE_SHIFT, 0);
        s.texture = 1;
        s.sampler = f::WRAP_MIRROR | f::WRAP_BORDER << 2;
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let sampler = find(out.words(), 1 | 7 << 8).unwrap();
        assert_eq!(sampler[1] & 63, 4 | 3 << 3);
        assert_eq!(&sampler[5..], [0; 4]);
        let start = out.used();
        s.sampler = f::WRAP_EDGE | f::WRAP_MIRROR << 2;
        e.command(&mut out, &Command::State(s), Some((0, None)))
            .unwrap();
        let next = find(&out.words()[start..], 1 | 7 << 8).unwrap();
        assert_eq!(next[1] & 63, 2 | 4 << 3);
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
        let mut text = [0; 1024];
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
    fn pair_mip_programs_keep_samplers_independent_and_retry_full_packets() {
        let mut words = vec![0; 4096];
        let mut e = Encoder::default();
        let views = Some((2, Some(2)));
        let mode = f::COMBINE_TEXTURE_MUL;
        let mut s = state(mode << f::COMBINE_SHIFT | f::SEPARATE_SAMPLERS, 0);
        let point = f::MIP_NEAREST << f::MIP_SHIFT;
        let linear = f::MIP_LINEAR << f::MIP_SHIFT;
        let a = f::MAG_LINEAR | 8 << 8 | 4 << 16 | 9 << 24;
        let b = f::MIN_LINEAR | 0xf8 << 8 | 12 << 16 | 21 << 24;
        s.sampler = a | linear;
        s.second_sampler = b | point;
        let mut out = Out::new(&mut words);
        e.command(&mut out, &Command::State(s), views).unwrap();
        // Hosts without a query use the native sampler on each unit.
        assert_eq!(e.bound.fs, Some(FS + mode));
        assert_eq!(e.samplers.keys[e.bound.samplers[0].unwrap()][1], a | linear);
        assert_eq!(e.samplers.keys[e.bound.samplers[1].unwrap()][1], b | point);
        e.enable_mip_filter(&mut out).unwrap();

        let before = e.bound;
        let mut short = Out::new(&mut words[..STATE_BUDGET + RESERVE]);
        assert!(e.command(&mut short, &Command::State(s), views).is_none());
        assert_eq!(short.used(), 0);
        assert_eq!(e.pair_programs, 0);
        assert!(before == e.bound);
        for mask in [1, 2, 3, 0, 3] {
            let first = mask & 1 != 0;
            let second = mask & 2 != 0;
            s.sampler = a | if first { linear } else { point };
            s.second_sampler = b | if second { linear } else { point };
            let mut out = Out::new(&mut words);
            let old = e.pair_programs;
            e.command(&mut out, &Command::State(s), views).unwrap();
            let id = if mask == 0 {
                FS + mode
            } else {
                PAIR_FS + (mask - 1) * PAIR_MODES + (mode - f::COMBINE_TEXTURE_ADD)
            };
            assert_eq!(e.bound.fs, Some(id));
            assert_eq!(
                find(out.words(), 1 | 4 << 8).is_some(),
                old != e.pair_programs
            );
            let key = |n: usize| e.samplers.keys[e.bound.samplers[n].unwrap()][1];
            assert_eq!(
                key(0),
                if first {
                    f::MAG_LINEAR | point
                } else {
                    a | point
                }
            );
            assert_eq!(
                key(1),
                if second {
                    f::MIN_LINEAR | point
                } else {
                    b | point
                }
            );
            if mask != 0 {
                let Some(Constants::Two([low, high])) = e.bound.constant else {
                    panic!("expected both sampler LODs")
                };
                assert_eq!(
                    low,
                    if first {
                        [0.5, 0.25, 0.5, 0.].map(f32::to_bits)
                    } else {
                        [0; 4]
                    }
                );
                assert_eq!(
                    high,
                    if second {
                        [-0.5, 0.75, 1.25, 0.].map(f32::to_bits)
                    } else {
                        [0; 4]
                    }
                );
            }
            let at = out.used();
            e.command(&mut out, &Command::State(s), views).unwrap();
            assert_eq!(at, out.used());
        }
        let mut out = Out::new(&mut words);
        s.second_sampler += 1 << f::LOD_MAX_SHIFT;
        e.command(&mut out, &Command::State(s), views).unwrap();
        let constants = find(out.words(), 12).unwrap();
        assert_eq!(constants[8], 1.3125f32.to_bits());
        assert_eq!(out.used(), constants.len() + 1);
    }

    #[test]
    fn paired_limits_keep_native_derivatives_and_do_not_replace_views() {
        let mut words = vec![0; 4096];
        let mut e = Encoder::default();
        let views = Some((2, Some(2)));
        let mode = f::COMBINE_TEXTURE_MUL_COLOR;
        let mut s = state(mode << f::COMBINE_SHIFT | f::SEPARATE_SAMPLERS, 0);
        s.sampler = f::WRAP_MIRROR | f::WRAP_BORDER << 2 | f::MIN_LINEAR | f::MAG_LINEAR;
        s.second_sampler = s.sampler | f::MIP_LINEAR << f::MIP_SHIFT | 4 << 16;
        s.border = [1f32.to_bits(); 4];
        s.second_border = Some([0; 4]);
        s.flags |= f::SECOND_BORDER | f::LIMIT_S | f::SECOND_LIMIT_T;
        for mask in [4, 6, 7] {
            if mask == 6 {
                e.enable_mip_filter(&mut Out::new(&mut words)).unwrap();
            }
            if mask == 7 {
                s.sampler |= f::MIP_LINEAR << f::MIP_SHIFT;
            }
            let mut short = Out::new(&mut words[..STATE_BUDGET + RESERVE]);
            let previous = (e.bound, e.pair_programs);
            assert!(e.command(&mut short, &Command::State(s), views).is_none());
            assert!(previous == (e.bound, e.pair_programs));
            assert_eq!(short.used(), 0);
            let mut out = Out::new(&mut words);
            e.command(&mut out, &Command::State(s), views).unwrap();
            assert_eq!(e.bound.fs, Some(PAIR_FS + mask * PAIR_MODES - 1));
            let full = find(out.words(), 12).unwrap();
            assert_eq!(full.len(), 18);
            assert_eq!(full[7], if mask == 4 { 0 } else { 0.25f32.to_bits() });
            assert_eq!(
                full[10..14],
                [-1., f32::MIN, 1., f32::MAX].map(f32::to_bits)
            );
            assert_eq!(full[14..], [f32::MIN, 0., f32::MAX, 1.].map(f32::to_bits));
            let [a, b] = e.bound.samplers.map(Option::unwrap);
            assert_eq!(e.samplers.keys[a][2..], s.border);
            assert_eq!(e.samplers.keys[b][2..], [0; 4]);
            let at = out.used();
            s.flags ^= f::SECOND_LIMIT_T;
            e.command(&mut out, &Command::State(s), views).unwrap();
            let delta = &out.words()[at..];
            let limits = find(delta, 12).unwrap();
            assert_eq!(
                limits[14..],
                [f32::MIN, f32::MIN, f32::MAX, f32::MAX].map(f32::to_bits)
            );
            assert_eq!(delta.len(), 1 + limits.len());
            s.flags ^= f::SECOND_LIMIT_T;
        }
        let mut out = Out::new(&mut words[..STATE_BUDGET + RESERVE]);
        s.second_border = None;
        s.flags &= !f::SECOND_BORDER;
        e.command(&mut out, &Command::State(s), views).unwrap();
        assert_eq!(e.samplers.keys[e.bound.samplers[1].unwrap()][2..], s.border);
        assert!(find(out.words(), 10).is_none());
        assert!(find(out.words(), 31).is_none());
    }

    #[test]
    fn each_pair_operation_blends_only_the_requested_mip_chains() {
        let mut text = [0; 2048];
        for mode in (0..f::COMBINES).filter(|&m| f::texture_pair(m)) {
            for mask in 1u32..=7 {
                let code = core::str::from_utf8(build_fragment(mode, mask, &mut text)).unwrap();
                let count = (mask & 3).count_ones() as usize;
                assert_eq!(code.matches("LODQ ").count(), count);
                assert_eq!(code.matches("TXL ").count(), 2 * count);
                let limited = mask & PAIR_CLAMP != 0;
                let txd = if limited { 2 - count } else { 0 };
                assert_eq!(code.matches("TEX ").count(), 2 - count - txd);
                assert_eq!(code.matches("TXD ").count(), txd);
                if limited {
                    let mut parts = code.split("MOV TEMP[2].xy, IN[1]").skip(1);
                    for i in 0..2 {
                        let part = parts.next().unwrap();
                        let (before, after) = if mask & (1 << i) == 0 {
                            ("DDY", "TXD")
                        } else {
                            ("LODQ", "TXL")
                        };
                        let clamp = part.find("MAX TEMP[2].xy").unwrap();
                        assert!(
                            part.find(before).unwrap() < clamp && clamp < part.find(after).unwrap()
                        );
                    }
                }
                assert_eq!(code.contains(mip_sample!(0)), mask & 1 != 0);
                assert_eq!(code.contains(mip_sample!(1)), mask & 2 != 0);
                assert!(code.contains(COMBINE[mode as usize]));
                assert!(code.ends_with("END\n\0"));
            }
        }
    }

    #[test]
    fn independent_samplers_swap_slots_and_protect_both_bound_entries() {
        let mut e = Encoder::default();
        let mut s = state(
            f::COMBINE_TEXTURE_ADD << f::COMBINE_SHIFT | f::SEPARATE_SAMPLERS,
            0,
        );
        s.sampler = f::MAG_LINEAR | f::WRAP_EDGE;
        s.second_sampler = f::MIN_LINEAR | f::WRAP_BORDER << 2 | 0xf8 << f::LOD_BIAS_SHIFT;
        s.border = [1f32.to_bits(); 4];
        let views = Some((2, Some(2)));
        let mut words = [0; STATE_BUDGET + RESERVE];
        let mut out = Out::new(&mut words);
        e.command(&mut out, &Command::State(s), views).unwrap();
        let first = find(out.words(), 1 | 7 << 8).unwrap();
        assert_eq!(first[1] & (63 | 1 << 9 | 1 << 13), 2 | 1 << 13);
        assert_eq!(first[5..], [0; 4]);
        let ids = find(out.words(), 18).unwrap();
        let (a, b) = (ids[2], ids[3]);
        assert_eq!(a, first[0]);
        assert_ne!(a, b);
        assert_eq!(e.samplers.keys[(b - SAMPLER) as usize][2..], s.border);

        core::mem::swap(&mut s.sampler, &mut s.second_sampler);
        let mut out = Out::new(&mut words);
        e.command(&mut out, &Command::State(s), views).unwrap();
        let changed = find(out.words(), 18).unwrap();
        assert_ne!(changed[2], b);
        assert_ne!(changed[3], a);
        let (a, b) = (changed[2], changed[3]);
        assert!(find(out.words(), 10).is_none());
        assert_eq!(e.bound.views, views);
        assert!(find(out.words(), 1 | 7 << 8).is_some());

        // Force two misses with the currently bound entries oldest.
        // Neither old binding may be recycled before the new array binds.
        e.samplers.live = u64::MAX;
        e.samplers.stamps.fill(e.samplers.clock);
        for id in [a, b] {
            e.samplers.stamps[(id - SAMPLER) as usize] = 0;
        }
        s.sampler = f::WRAP_MIRROR;
        s.second_sampler = f::WRAP_EDGE;
        let mut out = Out::new(&mut words);
        e.command(&mut out, &Command::State(s), views).unwrap();
        let ids = find(out.words(), 18).unwrap();
        assert_ne!(ids[2], ids[3]);
        assert!(ids[2..].iter().all(|id| *id != a && *id != b));

        let one = state(f::COMBINE_REPLACE << f::COMBINE_SHIFT, 0);
        let mut out = Out::new(&mut words);
        e.command(&mut out, &Command::State(one), Some((2, None)))
            .unwrap();
        let ids = find(out.words(), 18).unwrap();
        assert_eq!(ids.len(), 3);
        assert_ne!(ids[2], 0);
    }

    #[test]
    fn returning_to_one_view_replaces_the_first_filter_with_the_second() {
        let mut e = Encoder::default();
        let mut pair = state(
            f::COMBINE_TEXTURE_ADD << f::COMBINE_SHIFT | f::SEPARATE_SAMPLERS,
            0,
        );
        pair.second_sampler = f::MIN_LINEAR | f::MAG_LINEAR;
        let mut words = [0; STATE_BUDGET + RESERVE];
        let mut out = Out::new(&mut words);
        e.command(&mut out, &Command::State(pair), Some((2, Some(2))))
            .unwrap();
        let ids = find(out.words(), 18).unwrap();
        let linear = ids[3];
        assert_ne!(linear, ids[2]);
        let mut one = state(f::COMBINE_REPLACE << f::COMBINE_SHIFT, 0);
        one.sampler = pair.second_sampler;
        let mut out = Out::new(&mut words);
        e.command(&mut out, &Command::State(one), Some((2, None)))
            .unwrap();
        assert_eq!(find(out.words(), 10).unwrap(), [1, 0, view(2), 0]);
        let current = find(out.words(), 18).unwrap();
        assert_eq!(current.len(), 3);
        assert_ne!(current[2], linear);
        let created = find(out.words(), 1 | 7 << 8).unwrap();
        assert_eq!(created[0], current[2]);
        assert_eq!(created[1] >> 9 & 17, 17);
    }

    #[test]
    fn two_views_bind_the_same_settings_and_release_both_references() {
        let mut e = Encoder::default();
        for mode in [
            f::COMBINE_TEXTURE_ADD,
            f::COMBINE_TEXTURE_MUL,
            f::COMBINE_TEXTURE_ADD_RGB,
            f::COMBINE_MODULATE_TEXTURE,
            f::COMBINE_TEXTURE_MUL_COLOR,
        ] {
            let mut text = [0; 1024];
            let program = core::str::from_utf8(fragment(mode, &mut text)).unwrap();
            assert!(program.contains("TEX TEMP[1], IN[1].zwzw, SAMP[1], 2D"));
            assert!(!program.contains("TXP"));
            if mode == f::COMBINE_TEXTURE_ADD_RGB {
                assert!(program.contains("ADD_SAT OUT[0].xyz, TEMP[0], TEMP[1]"));
                assert!(program.contains("MUL OUT[0].w, TEMP[0], TEMP[1]"));
            }
            if f::tinted_pair(mode) {
                let (first, last) = if mode == f::COMBINE_MODULATE_TEXTURE {
                    ("IN[0]", "TEMP[1]")
                } else {
                    ("TEMP[1]", "IN[0]")
                };
                assert!(program.contains(&std::format!(
                    "MUL TEMP[0], TEMP[0], {first}\nMUL OUT[0], TEMP[0], {last}\n"
                )));
            }
            let pair = state(mode << f::COMBINE_SHIFT, 0);
            let one = state(f::COMBINE_REPLACE << f::COMBINE_SHIFT, 0);
            for (s, second) in [(one, None), (pair, Some(4)), (one, None), (pair, Some(2))] {
                let mut words = [0; 512];
                let mut out = Out::new(&mut words);
                e.command(&mut out, &Command::State(s), Some((2, second)))
                    .unwrap();
                let n = out.used();
                let ids = find(&words[..n], 10).unwrap();
                assert_eq!(ids[2], view(2));
                assert_eq!(ids.get(3).copied().unwrap_or(0), second.map_or(0, view));
                let sampler = find(&words[..n], 18).unwrap();
                assert_eq!(sampler.len(), 3 + usize::from(second.is_some()));
                if second.is_some() {
                    assert_ne!(sampler[2], sampler[3]);
                }
            }
            let mut words = [0; 64];
            let mut out = Out::new(&mut words);
            e.release_view(&mut out, 2).unwrap();
            assert_eq!(e.bound.views, None);
            assert_eq!(find(&words, 10).unwrap(), &[1, 0, 0, 0]);
        }
    }

    #[test]
    fn product_uses_two_interpolated_colors_and_no_sampler() {
        let mut text = [0; 1024];
        let program = core::str::from_utf8(fragment(f::COMBINE_PRODUCT, &mut text)).unwrap();
        assert_eq!(program.matches("PERSPECTIVE").count(), 2);
        assert!(program.contains("MUL OUT[0], IN[0], IN[1]"));
        assert!(!program.contains("SAMP") && !program.contains("TXP"));

        let mut e = Encoder::default();
        let mut words = vec![0; 4096];
        let mut out = Out::new(&mut words);
        for mode in [f::COMBINE_REPLACE, f::COMBINE_PRODUCT, f::COMBINE_COLOR] {
            let mut s = state(mode << f::COMBINE_SHIFT, 0);
            let texture = mode == f::COMBINE_REPLACE;
            s.texture = u32::from(texture);
            e.command(&mut out, &Command::State(s), texture.then_some((0, None)))
                .unwrap();
            assert_eq!(e.textured, texture);
            assert_eq!(e.bound.fs, Some(FS + mode));
        }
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
    fn color_layout_switch_is_atomic_and_survives_packet_splits() {
        use f::VertexColor::{Float32, Unorm8};
        let mut e = Encoder::default();
        let mut buf = vec![0; 8192];
        let mut init = Out::new(&mut buf);
        e.start(&mut init).unwrap();
        let float = [
            VE_FLOAT, 0, 0, 0, FLOAT4, 16, 0, 0, FLOAT4, 32, 0, 0, FLOAT4,
        ];
        assert!(init.words().windows(float.len()).any(|w| w == float));
        let mut data = [0; 72];
        data[4] = 0.003f32.to_bits();
        let mut short = Out::new(&mut buf[..RESERVE + 29 + 2 + 35]);
        assert_eq!(e.triangles(&mut short, Float32, &data, None), None);
        assert_eq!(short.used(), 0);
        let mut first = Out::new(&mut buf[..RESERVE + 29 + 2 + 36]);
        assert_eq!(e.triangles(&mut first, Float32, &data, None), Some(36));
        assert_eq!(find(first.words(), 2 | 5 << 8), Some(&[VE_FLOAT][..]));
        assert_eq!(find(first.words(), 9).unwrap()[11 + 4], data[4]);
        assert_eq!(find(first.words(), 6).unwrap(), [48, 0, VBO]);
        assert_eq!(find(first.words(), 8).unwrap()[1], 3);
        let mut next = Out::new(&mut buf[..RESERVE + 29 + 36]);
        assert_eq!(e.triangles(&mut next, Float32, &data[36..], None), Some(36));
        assert_eq!(find(next.words(), 2 | 5 << 8), None);
        assert_eq!(find(next.words(), 6).unwrap(), [48, 144, VBO]);
        let mut back = Out::new(&mut buf);
        assert_eq!(e.triangles(&mut back, Unorm8, &[0; 27], None), Some(27));
        assert_eq!(find(back.words(), 2 | 5 << 8), Some(&[VE][..]));
        assert_eq!(find(back.words(), 6).unwrap(), [36, 288, VBO]);
    }

    #[test]
    fn lighting_constants_survive_packet_splits_and_plain_draws_restore_the_shader() {
        let mut e = Encoder::default();
        let mut buf = vec![0; 2048];
        let mut lights = [0; f::DIRECTIONAL_WORDS];
        lights[12] = 0.5f32.to_bits();
        let data = [0u32; 72];
        let lit = Command::Directional(&lights, &data);
        let create = 6 + DIRECTIONAL.len().div_ceil(4);
        let one = RESERVE + 29 + 36 + 3 + f::DIRECTIONAL_WORDS;
        let first = one + create + 3 + 2;
        let mut small = Out::new(&mut buf[..first - 1]);
        assert_eq!(e.command(&mut small, &lit, None), None);
        assert_eq!(small.used(), 0);
        let mut out = Out::new(&mut buf[..first]);
        assert_eq!(e.command(&mut out, &lit, None), Some(36));
        assert_eq!(find(out.words(), 31).unwrap(), [VS_DIRECTIONAL, 0]);
        assert_eq!(find(out.words(), 2 | 5 << 8).unwrap(), [VE_FLOAT]);
        assert_eq!(&find(out.words(), 12).unwrap()[2..], lights);
        let mut next = Out::new(&mut buf[..one]);
        let rest = Command::Directional(&lights, &data[36..]);
        assert_eq!(e.command(&mut next, &rest, None), Some(36));
        assert_eq!(find(next.words(), 31), None);
        assert_eq!(&find(next.words(), 12).unwrap()[2..], lights);
        let plain = Command::Triangles(f::VertexColor::Float32, &data[..36]);
        let mut short = Out::new(&mut buf[..RESERVE + 29 + 36 + 2]);
        assert_eq!(e.command(&mut short, &plain, None), None);
        assert_eq!(short.used(), 0);
        let mut restore = Out::new(&mut buf);
        assert_eq!(e.command(&mut restore, &plain, None), Some(36));
        assert_eq!(find(restore.words(), 31).unwrap(), [VS, 0]);
        assert_eq!(find(restore.words(), 12), None);
        assert_eq!(e.vertices, 9);
        assert_eq!(e.draws, 3);
    }

    #[test]
    fn inline_present_matches_a_standalone_blit_after_leaving_the_frame_context() {
        use super::super::{CursorCache, Op, Region};
        let screen = Region::full(1024, 768);
        let dst = Region {
            x: 8,
            y: 7,
            width: 64,
            height: 48,
        };
        let mut packet = [0; 512];
        let n = Op::PublishFrame(2, dst, screen, None)
            .encode(1, &mut packet)
            .unwrap();
        let mut words = [0; 512];
        let mut out = Out::new(&mut words);
        Encoder::enter(&mut out).unwrap();
        Encoder::default().end(&mut out).unwrap();
        let offset = out.used();
        out.present(2, dst, screen, None, &mut CursorCache::default())
            .unwrap();
        assert_eq!(&out.words()[offset..], &packet[8..n]);
        let before = out.used();
        assert!(
            out.present(SURFACES, dst, screen, None, &mut CursorCache::default())
                .is_none()
        );
        assert_eq!(out.used(), before);
    }

    #[test]
    fn triangles_split_at_packet_room_in_whole_triangles() {
        const TRIANGLE_WORDS: usize = 3 * f::VERTEX_WORDS;
        let mut e = Encoder::default();
        let data = vec![7u32; TRIANGLE_WORDS * 10];
        let mut words = vec![0; 29 + TRIANGLE_WORDS * 4 + 5];
        let mut out = Out::new(&mut words);
        let used = e
            .command(
                &mut out,
                &Command::Triangles(f::VertexColor::Unorm8, &data),
                None,
            )
            .unwrap();
        assert_eq!(used, TRIANGLE_WORDS * 4);
        let draw = find(out.words(), 8).unwrap();
        assert_eq!(draw[1], 12);
        assert_eq!(draw[10], 11);
        assert!(
            e.command(
                &mut out,
                &Command::Triangles(f::VertexColor::Unorm8, &data),
                None
            )
            .is_none()
        );
    }

    #[test]
    fn control_requests_match_virtio_gpu_layouts() {
        let mut out = [0; 32];
        let n = Control::surface(2, true, 640, 480, f::DepthFormat::Float32)
            .encode(9, &mut out)
            .unwrap();
        assert_eq!(
            &out[..n],
            &[
                0x204, 1, 9, 0, 0, 0, 0x205, 2, Z32, 1, 640, 480, 1, 1, 0, 0, 0, 0
            ]
        );
        Control::surface(2, true, 3, 2, f::DepthFormat::Unorm16)
            .encode(10, &mut out)
            .unwrap();
        assert_eq!(&out[6..12], &[0x205, 2, 16, 1, 3, 2]);
        Control::surface(2, false, 3, 2, f::DepthFormat::Unorm16)
            .encode(11, &mut out)
            .unwrap();
        assert_eq!(&out[6..12], &[0x204, 2, BGRA, 10, 3, 2]);
        let n = Control::Transfer {
            id: 0x205,
            width: 3,
            height: 2,
            stride: 6,
            to_host: false,
        }
        .encode(10, &mut out)
        .unwrap();
        assert_eq!(&out[6..n], &[0, 0, 0, 3, 2, 1, 0, 0, 0x205, 0, 6, 0]);
    }
}
