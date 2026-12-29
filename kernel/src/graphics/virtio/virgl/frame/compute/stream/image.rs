//! Compute unpack from the value lanes of a resident stream directly
//! into the RGBA8 image that subsequent fragment shaders sample.
use super::super::super::{RGBA, TEXTURES, texture_resource};
use super::{BYTES, CONTEXT, ID, Out, STAGE, Streams};

const PROGRAM: u32 = 65; // The arithmetic program cache owns 1..=64.
const SHADER: &[u8] = b"COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 256
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL SV[1], BLOCK_ID
DCL BUFFER[0]
DCL IMAGE[0], 2D, WR, PIPE_FORMAT_R8G8B8A8_UNORM
DCL CONST[0..1]
DCL TEMP[0..2]
IMM[0] UINT32 {0, 8, 16, 24}
IMM[1] UINT32 {255, 0, 0, 0}
IMM[2] FLT32 {0.00392156862745, 0, 0, 1}
SHL TEMP[0].x, SV[1].xxxx, IMM[0].yyyy
UADD TEMP[0].x, TEMP[0].xxxx, SV[0].xxxx
UADD TEMP[0].x, TEMP[0].xxxx, CONST[0].xxxx
USLT TEMP[0].y, TEMP[0].xxxx, CONST[0].zzzz
UIF TEMP[0].yyyy
UMOD TEMP[1].x, TEMP[0].xxxx, CONST[0].yyyy
UDIV TEMP[1].y, TEMP[0].xxxx, CONST[0].yyyy
UMUL TEMP[0].z, TEMP[1].yyyy, CONST[1].zzzz
UADD TEMP[0].z, TEMP[0].zzzz, TEMP[1].xxxx
UADD TEMP[1].xy, TEMP[1], CONST[1]
UMUL TEMP[0].z, TEMP[0].zzzz, IMM[0].yyyy
UADD TEMP[0].z, TEMP[0].zzzz, CONST[0].wwww
LOAD TEMP[2].x, BUFFER[0], TEMP[0].zzzz
USHR TEMP[2], TEMP[2].xxxx, IMM[0]
AND TEMP[2], TEMP[2], IMM[1].xxxx
UCMP TEMP[2], CONST[1].wwww, TEMP[2].zyxw, TEMP[2]
U2F TEMP[2], TEMP[2]
MUL TEMP[2], TEMP[2], IMM[2].xxxx
STORE IMAGE[0], TEMP[1], TEMP[2], 2D, PIPE_FORMAT_R8G8B8A8_UNORM
ENDIF
END\n\0";

pub struct Image {
    offset: u32,
    width: u32,
    count: u32,
    pitch: u32,
    bgra: bool,
}

impl Streams {
    pub fn image(
        &self,
        owner: u32,
        id: u32,
        first: u32,
        width: u32,
        height: u32,
        layout: u32,
    ) -> Option<Image> {
        let (slot, words) = self.slots.find(owner, id)?;
        let count = width.checked_mul(height)?;
        let flag = deados_abi::graphics::STREAM_BGRA;
        let pitch = layout & !flag;
        let extent = height
            .checked_sub(1)?
            .checked_mul(pitch)?
            .checked_add(width)?;
        (count != 0 && pitch >= width && first.checked_add(extent)? <= words).then(|| Image {
            pitch,
            bgra: layout & flag != 0,
            offset: self.spans[slot].start + first * 8,
            width,
            count,
        })
    }

    pub fn store_image(
        &mut self,
        out: &mut Out<'_>,
        image: Image,
        slot: usize,
        overwrite: bool,
        [x, y]: [u32; 2],
        groups_x: u32,
    ) -> Option<()> {
        if slot >= TEXTURES || groups_x == 0 {
            return None;
        }
        out.packet(28, 0, &[CONTEXT])?;
        if !self.image_program {
            out.shader(PROGRAM, STAGE, SHADER)?;
            self.image_program = true;
        }
        out.packet(31, 0, &[PROGRAM, STAGE])?;
        self.bound = None;
        out.packet(34, 0, &[STAGE, 0, 0, BYTES, ID])?;
        if overwrite {
            // Complete prior texture fetches before writing the same
            // storage, even across draws in one deferred submission.
            out.packet(36, 0, &[1 << 8])?;
        }
        // SET_SHADER_IMAGES: write-only level zero, layer zero.
        out.packet(35, 0, &[STAGE, 0, RGBA, 2, 0, 0, texture_resource(slot)])?;
        let groups = image.count.div_ceil(256);
        for group in (0..groups).step_by(groups_x as usize) {
            out.packet(
                12,
                0,
                &[
                    STAGE,
                    0,
                    group * 256,
                    image.width,
                    image.count,
                    image.offset,
                    x,
                    y,
                    image.pitch,
                    u32::from(image.bgra),
                ],
            )?;
            out.packet(
                37,
                0,
                &[256, 1, 1, groups_x.min(groups - group), 1, 1, 0, 0],
            )?;
        }
        // Order image writes, sampler fetches and subsequent stream reuse.
        out.packet(36, 0, &[(1 << 8) | (1 << 7) | (1 << 1)])?;
        out.packet(35, 0, &[STAGE, 0, 0, 0, 0, 0, 0])?;
        out.packet(28, 0, &[0])
    }
}
