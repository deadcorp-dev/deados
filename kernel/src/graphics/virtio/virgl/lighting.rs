//! Fixed TGSI transform and directional lights. No shader code, register
//! numbers, resource IDs or device addresses come from the client.
use super::{ONE, Readback, SIDE, Stream, TRIANGLE_VERTICES};
use deados_abi::graphics::{
    TRIANGLE_GROUP_WORDS as WORDS, TRIANGLE_GROUPS, TRIANGLE_MULTI_WORDS as MULTI,
};
// No two supported table sizes coincide. The encoded count was checked
// before capture, so the complete slice identifies its record layout.
const _: () = assert!(WORDS == 41 && MULTI == 97 && TRIANGLE_GROUPS == 8);
const SHADER: u32 = 64;
const CULL_BACK: u32 = 65;
const MULTI_SHADER: u32 = 70;

pub(super) fn stride(groups: &[u32]) -> Option<usize> {
    [WORDS, MULTI].into_iter().find(|&n| {
        !groups.is_empty() && groups.len() % n == 0 && groups.len() <= TRIANGLE_GROUPS * n
    })
}

#[derive(Clone, Copy)]
pub struct Lighting<'a> {
    pub groups: &'a [u32],
    pub rect: Readback,
}

pub fn valid_objects(vertices: &[u32], groups: &[u32]) -> bool {
    valid_vertices(vertices) && valid_groups(vertices.len() / 8, groups)
}

fn finite(x: &u32) -> bool {
    x & 0x7fffffff <= 0x47800000 // magnitude <= 2^16
}

pub(super) fn valid_vertices(vertices: &[u32]) -> bool {
    !vertices.is_empty()
        && vertices.len() % 24 == 0
        && vertices.len() <= TRIANGLE_VERTICES * 8
        && vertices
            .chunks_exact(8)
            .all(|v| v[3] == ONE && v[7] == 0 && v.iter().all(finite))
}

pub fn valid_groups(count: usize, groups: &[u32]) -> bool {
    let Some(width) = stride(groups) else {
        return false;
    };
    let mut start = 0;
    for group in groups.chunks_exact(width) {
        let end = group[0] as usize;
        if end <= start
            || end > count
            || end % 3 != 0
            || !group[1..].iter().all(finite)
            || group[36] != ONE
            || group[40] != 0
            || group[WORDS..]
                .chunks_exact(8)
                .any(|p| p[3] != 0 || p[7] != 0)
        {
            return false;
        }
        start = end;
    }
    start == count
}

// Exact binary32 encoding of a dimension divided by two, without FP state.
fn half(n: u32) -> u32 {
    let e = n.ilog2();
    ((126 + e) << 23) | ((n << (23 - e)) & 0x7fffff)
}

impl Stream<'_> {
    pub(super) fn lighting_pipeline(&mut self) -> Option<()> {
        // Keep the GL front-face convention for the top-down viewport.
        // The shader reflects Y and the render target uses a bottom origin.
        self.packet(
            1,
            2,
            &[
                CULL_BACK,
                2 | (2 << 8) | (1 << 15) | (1 << 29),
                ONE,
                0,
                0,
                ONE,
                0,
                0,
                0,
            ],
        )?;
        // The two programs share transformation and normalization. Only
        // saturate the final sum, since individual products may be negative.
        macro_rules! vertex_shader {
            ($last:literal, $temp:literal, $shade:expr) => {
                concat!(
                    "VERT
DCL IN[0..2]
DCL OUT[0], POSITION
DCL OUT[1], GENERIC[0]
DCL OUT[2], GENERIC[1]
DCL CONST[0..",
                    $last,
                    "]
DCL TEMP[0..",
                    $temp,
                    "]
IMM[0] FLT32 {1.0e-30, 0.0, 0.0, 1.0}
DP4 TEMP[0].x, IN[0], CONST[0]
DP4 TEMP[0].y, IN[0], CONST[1]
DP4 TEMP[0].z, IN[0], CONST[2]
DP4 TEMP[0].w, IN[0], CONST[3]
MOV OUT[0].xzw, TEMP[0]
MOV OUT[0].y, -TEMP[0]
DP3 TEMP[1].x, IN[1], CONST[4]
DP3 TEMP[1].y, IN[1], CONST[5]
DP3 TEMP[1].z, IN[1], CONST[6]
DP3 TEMP[2].x, TEMP[1], TEMP[1]
MAX TEMP[2].x, TEMP[2].xxxx, IMM[0].xxxx
RSQ TEMP[2].x, TEMP[2].xxxx
MUL TEMP[1].xyz, TEMP[1], TEMP[2].xxxx
DP3 TEMP[2].x, TEMP[1], CONST[7]
MAX TEMP[2].x, TEMP[2].xxxx, IMM[0].yyyy
",
                    $shade,
                    "MOV OUT[2], IN[2]
END
\0"
                )
                .as_bytes()
            };
        }
        macro_rules! add_light {
            ($direction:literal, $color:literal, $op:literal) => {
                concat!(
                    "DP3 TEMP[2].x, TEMP[1], CONST[",
                    $direction,
                    "]\n",
                    "MAX TEMP[2].x, TEMP[2].xxxx, IMM[0].yyyy\n",
                    $op,
                    ", TEMP[2].xxxx, CONST[",
                    $color,
                    "], TEMP[3]\n"
                )
            };
        }
        self.shader(
            SHADER,
            0,
            vertex_shader!(9, 2, "MAD_SAT OUT[1], TEMP[2].xxxx, CONST[9], CONST[8]\n"),
        )?;
        self.shader(
            MULTI_SHADER,
            0,
            vertex_shader!(
                23,
                3,
                concat!(
                    "MAD TEMP[3], TEMP[2].xxxx, CONST[9], CONST[8]\n",
                    add_light!(10, 11, "MAD TEMP[3]"),
                    add_light!(12, 13, "MAD TEMP[3]"),
                    add_light!(14, 15, "MAD TEMP[3]"),
                    add_light!(16, 17, "MAD TEMP[3]"),
                    add_light!(18, 19, "MAD TEMP[3]"),
                    add_light!(20, 21, "MAD TEMP[3]"),
                    add_light!(22, 23, "MAD_SAT OUT[1]")
                )
            ),
        )
    }

    pub(super) fn viewport(&mut self, w: u32, h: u32) -> Option<()> {
        let (x, y, z) = (half(w), half(h), 0x3f000000);
        self.packet(4, 0, &[0, x, y, z, x, y, z])
    }

    pub(super) fn lit_draws(
        &mut self,
        light: Lighting<'_>,
        indices: Option<u32>,
        unique: u32,
    ) -> Option<()> {
        let width = stride(light.groups)?;
        let shader = if width == WORDS { SHADER } else { MULTI_SHADER };
        self.packet(2, 2, &[CULL_BACK])?;
        self.packet(31, 0, &[shader, 0])?;
        self.viewport(light.rect.width, light.rect.height)?;
        let mut start = 0;
        for g in light.groups.chunks_exact(width) {
            // SET_CONSTANT_BUFFER, vertex stage, slot zero.
            self.put(&[12 | (((width + 1) as u32) << 16), 0, 0])?;
            self.put(&g[1..])?;
            // Bind the first index explicitly. Some hosts draw from
            // the start of the bound range for every indexed draw.
            let first = if let Some(base) = indices {
                self.packet(
                    11,
                    0,
                    &[super::Resource::Indices as u32, 2, base + 2 * start],
                )?;
                0
            } else {
                start
            };
            self.primitive(first, g[0] - start, indices.is_some(), unique)?;
            start = g[0];
        }
        self.viewport(SIDE, SIDE)?;
        self.packet(2, 2, &[4])?;
        self.packet(31, 0, &[7, 0])
    }
}
