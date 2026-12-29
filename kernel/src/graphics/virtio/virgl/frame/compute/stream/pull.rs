//! Vertex pulling from immutable word slots. The driver supplies every
//! byte base and length. No index value can select a different slot.
use super::{BYTES, ID, Out, Streams};
use deados_abi::graphics::{STREAM_VERTICES, StreamClip};

#[derive(Clone, Copy)]
pub struct Source {
    pub id: u32,
    pub first_word: u32,
    pub clip: StreamClip,
    pub ends: Option<[u32; 2]>,
    pub indices: Option<[u32; 3]>,
}

impl Source {
    pub fn decode(words: &[u32]) -> Option<Self> {
        let &[id, first_word, clip, ref suffix @ ..] = words else {
            return None;
        };
        let (indices, ends) = match *suffix {
            [] => (None, None),
            [handle, start, width @ (2 | 4), ref bounds @ ..] => {
                let ends = match *bounds {
                    [] => None,
                    [position, varying] => Some([position, varying]),
                    _ => return None,
                };
                (Some([handle, start, width]), ends)
            }
            _ => return None,
        };
        Some(Self {
            id,
            first_word,
            clip: StreamClip::decode(clip)?,
            ends,
            indices,
        })
    }
}

pub struct VertexFetch {
    constants: [u32; 8],
    pub(crate) texture: Option<usize>,
    pub(crate) clip: StreamClip,
    pub(crate) count: u32,
}

impl Streams {
    pub fn vertex_fetch(
        &self,
        owner: u32,
        varying: u32,
        first: u32,
        count: u32,
        source: Source,
        texture: Option<usize>,
    ) -> Option<VertexFetch> {
        if !(1..=STREAM_VERTICES).contains(&count) || count % 3 != 0 {
            return None;
        }
        let span = |id, start, stride, limit: Option<u32>| {
            let (slot, words) = self.slots.find(owner, id)?;
            // Clamp fetches to the logical IA resource, including when
            // the backing allocation contains later records.
            let end = limit.unwrap_or(words);
            if end > words {
                return None;
            }
            let records = end.checked_sub(start)? / stride;
            if records == 0 {
                return None;
            }
            Some((self.spans[slot].start + start * 8, records))
        };
        let (p, np) = span(source.id, source.first_word, 4, source.ends.map(|v| v[0]))?;
        let (c, nc) = span(
            varying,
            first,
            if texture.is_some() { 2 } else { 1 },
            source.ends.map(|v| v[1]),
        )?;
        let mut constants = [p, np, c, nc, 0, 0, 0, 0];
        if let Some([handle, start, width]) = source.indices {
            let (base, words) = span(handle, 0, 1, None)?;
            let (shift, mask) = match width {
                2 => (1, 0xffff),
                4 => (0, u32::MAX),
                _ => return None,
            };
            if start.checked_add(count)? > words << shift {
                return None;
            }
            constants[4..].copy_from_slice(&[base, start, shift, mask]);
        } else if count > np.min(nc) {
            return None;
        }
        Some(VertexFetch {
            constants,
            texture,
            clip: source.clip,
            count,
        })
    }
}

impl VertexFetch {
    pub(crate) fn program(&self) -> usize {
        usize::from(self.clip != StreamClip::Gl)
            + 2 * usize::from(self.constants[7] != 0)
            + 4 * usize::from(self.texture.is_some())
    }

    pub(crate) fn bind(&self, out: &mut Out<'_>, id: u32, create: bool) -> Option<()> {
        if create {
            out.shader(id, 0, PROGRAMS[self.program()])?;
        }
        out.packet(31, 0, &[id, 0])?;
        out.packet(34, 0, &[0, 0, 0, BYTES, ID])?;
        let mut data = [0; 10];
        data[2..].copy_from_slice(&self.constants);
        out.packet(12, 0, &data)
    }
}

// VERTEXID starts at zero. For 16-bit indices select the low or high
// half of the addressed word after adding the logical start element.
// For 32-bit indices both shifts are zero and the mask retains all bits.
macro_rules! index {
    () => {
        "UADD TEMP[0].x, SV[0].xxxx, CONST[1].yyyy
USHR TEMP[0].y, TEMP[0].xxxx, CONST[1].zzzz
UMUL TEMP[0].y, TEMP[0].yyyy, IMM[0].xxxx
UADD TEMP[0].y, TEMP[0].yyyy, CONST[1].xxxx
LOAD TEMP[1].x, BUFFER[0], TEMP[0].yyyy
AND TEMP[0].z, TEMP[0].xxxx, CONST[1].zzzz
UMUL TEMP[0].z, TEMP[0].zzzz, IMM[0].yyyy
USHR TEMP[0].x, TEMP[1].xxxx, TEMP[0].zzzz
AND TEMP[0].x, TEMP[0].xxxx, CONST[1].wwww\n"
    };
}

// Mask each out-of-range index to record zero *before* multiplying by
// its stride, then zero the fetched attribute. Both ranges are nonempty.
// Position words alternate with stamps. Packed colors are RGBA8 UNORM.
macro_rules! vertex {
    ($index:expr, $depth:expr) => {
        vertex!(
            $index,
            $depth,
            "",
            "zxzx",
            "LOAD TEMP[4].x, BUFFER[0], TEMP[1].yyyy
AND TEMP[4].x, TEMP[4].xxxx, TEMP[0].zzzz
USHR TEMP[4], TEMP[4].xxxx, IMM[1]
AND TEMP[4], TEMP[4], IMM[0].wwww
U2F TEMP[4], TEMP[4]
MUL OUT[1], TEMP[4], IMM[2].xxxx\n"
        )
    };
    ($index:expr, $depth:expr, $decl:expr, $stride:expr, $varying:expr) => {
        concat!(
            "VERT
DCL SV[0], VERTEXID
DCL BUFFER[0]
DCL CONST[0..1]
DCL OUT[0], POSITION
DCL OUT[1], GENERIC[0]
",
            $decl,
            "DCL TEMP[0..4]
IMM[0] UINT32 {8, 16, 32, 255}
IMM[1] UINT32 {0, 8, 16, 24}
IMM[2] FLT32 {0.00392156862745, 0, 0, 1}
",
            $index,
            "USLT TEMP[0].yz, TEMP[0].xxxx, CONST[0].xyww
AND TEMP[1].xy, TEMP[0].xxxx, TEMP[0].yzyz
UMUL TEMP[1].xy, TEMP[1], IMM[0].",
            $stride,
            "
UADD TEMP[1].xy, TEMP[1], CONST[0].xzxz
LOAD TEMP[2], BUFFER[0], TEMP[1].xxxx
UADD TEMP[1].x, TEMP[1].xxxx, IMM[0].yyyy
LOAD TEMP[3], BUFFER[0], TEMP[1].xxxx
AND TEMP[2].xz, TEMP[2], TEMP[0].yyyy
AND TEMP[3].xz, TEMP[3], TEMP[0].yyyy
MOV OUT[0].x, TEMP[2].xxxx
MOV OUT[0].y, -TEMP[2].zzzz
MOV OUT[0].w, TEMP[3].zzzz
",
            $depth,
            $varying,
            "END\n\0"
        )
        .as_bytes()
    };
}

macro_rules! d3d_depth {
    () => {
        "ADD TEMP[3].y, TEMP[3].xxxx, -TEMP[3].zzzz
ADD OUT[0].z, TEMP[3].xxxx, TEMP[3].yyyy\n"
    };
}

// A float2 spans two value/stamp pairs. The ordinary projected
// fragment sampler expects ST in XY and a homogeneous Q of one.
macro_rules! textured {
    ($index:expr, $depth:expr) => {
        vertex!(
            $index,
            $depth,
            "DCL OUT[2], GENERIC[1]\n",
            "zyzy",
            "LOAD TEMP[4], BUFFER[0], TEMP[1].yyyy
AND TEMP[4].xz, TEMP[4], TEMP[0].zzzz
MOV OUT[1], IMM[2].wwww
MOV OUT[2].xy, TEMP[4].xzxz
MOV OUT[2].zw, IMM[2]\n"
        )
    };
}

const PROGRAMS: [&[u8]; 8] = [
    vertex!(
        "MOV TEMP[0].x, SV[0].xxxx\n",
        "MOV OUT[0].z, TEMP[3].xxxx\n"
    ),
    vertex!("MOV TEMP[0].x, SV[0].xxxx\n", d3d_depth!()),
    vertex!(index!(), "MOV OUT[0].z, TEMP[3].xxxx\n"),
    vertex!(index!(), d3d_depth!()),
    textured!(
        "MOV TEMP[0].x, SV[0].xxxx\n",
        "MOV OUT[0].z, TEMP[3].xxxx\n"
    ),
    textured!("MOV TEMP[0].x, SV[0].xxxx\n", d3d_depth!()),
    textured!(index!(), "MOV OUT[0].z, TEMP[3].xxxx\n"),
    textured!(index!(), d3d_depth!()),
];
