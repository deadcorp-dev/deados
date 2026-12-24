//! VirGL2 compute for independent 256-lane DWORD transforms. The only
//! program inputs are validated operations. Data, constants, and global
//! indices never become shader text or resource addresses.
use super::{Cache, Control, Out, R8};
use deados_abi::LabWordPair;

const STAGE: u32 = 5;
const CONTEXT: u32 = 2;
const BUFFER: u32 = 0x101;
const LANES: u32 = 256;
const BYTES: u32 = 4096;
const SOURCE_BYTES: usize = 2048;

fn float_operand(bits: u32) -> bool {
    bits & 0x7fff_ffff == 0 || matches!((bits >> 23) & 255, 1..=254)
}

/// virgl_caps_v2 begins with the 77 DWORDs of virgl_caps_v1. Require
/// shader storage, barriers and one 256x1x1 work group. Later versions
/// can append fields without moving this prefix.
pub fn supported(caps: &[u32]) -> bool {
    const FLAGS: u32 = (1 << 6) | (1 << 7);
    caps.len() >= 121
        && caps[0] != 0
        && caps[98] & FLAGS == FLAGS
        && caps[108] != 0
        && caps[113] >= LANES
        && caps[115..118].iter().all(|&n| n != 0)
        && caps[118] >= LANES
        && caps[119] != 0
        && caps[120] != 0
}

pub fn create() -> Control {
    // PIPE_BUFFER, VIRGL_BIND_SHADER_BUFFER.
    Control::Create([BUFFER, 0, R8, 1 << 14, BYTES, 1, 0])
}

pub fn attach(address: u64) -> Control {
    Control::Attach {
        id: BUFFER,
        address,
        bytes: BYTES,
    }
}

pub fn link() -> Control {
    Control::Link(BUFFER)
}

pub fn read() -> Control {
    Control::Transfer {
        id: BUFFER,
        width: BYTES,
        height: 1,
        stride: 0,
        to_host: false,
    }
}

pub struct Tile<'a> {
    input: &'a LabWordPair,
    kinds: [u32; 8],
}

impl<'a> Tile<'a> {
    pub fn new(input: &'a LabWordPair, paired: bool) -> Option<Self> {
        let ops = &input.first.operations;
        if input.first.base % LANES != 0 || input.first.base >= 1 << 20 {
            return None;
        }
        let count = ops.iter().position(|v| *v == [0, 0]).unwrap_or(8);
        if count == 0
            || ops[count..].iter().any(|v| *v != [0, 0])
            || ops.iter().any(|v| v[0] & 512 != 0) != paired
        {
            return None;
        }
        let floating = ops[0][0] & 128;
        if floating != 0
            && (!input.first.values.iter().copied().all(float_operand)
                || paired && !input.second.iter().copied().all(float_operand))
        {
            return None;
        }
        for &[op, rhs] in &ops[..count] {
            if op & 128 != floating {
                return None;
            }
            match op {
                128 | 184 if float_operand(rhs) => (),
                640 | 696 if rhs == 0 => (),
                1 | 30 | 60 | 82 | 87 => (),
                41 | 85 if rhs < 32 => (),
                257 | 286 | 316 | 343 | 513 | 542 | 572 | 594 | 599 if rhs == 0 => (),
                _ => return None,
            }
        }
        Some(Self {
            input,
            kinds: ops.map(|[op, _]| op),
        })
    }
}

// Input columns occupy [0,1024) and [1024,2048). Each invocation writes
// one pair (value, sequence) at 2048 + 8*thread. The SSBO is fully
// overwritten before each use, including inactive inputs and old stamps.
const HEADER: &str = "COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 256
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL BUFFER[0]
DCL CONST[0..2]
DCL TEMP[0..3]
IMM[0] UINT32 {4, 1024, 8, 2048}
IMM[1] UINT32 {2139095040, 2147483648, 0, 0}
UMUL TEMP[0].x, SV[0].xxxx, IMM[0].xxxx
UADD TEMP[0].y, TEMP[0].xxxx, IMM[0].yyyy
UMUL TEMP[0].z, SV[0].xxxx, IMM[0].zzzz
UADD TEMP[0].z, TEMP[0].zzzz, IMM[0].wwww
UADD TEMP[0].w, SV[0].xxxx, CONST[0].xxxx
LOAD TEMP[1].x, BUFFER[0], TEMP[0].xxxx
LOAD TEMP[2].x, BUFFER[0], TEMP[0].yyyy
";
// Read the rounded bits after every float operation, including the
// multiply of a split MAD. An exponent of zero keeps only the sign.
const FLUSH: &str = "AND TEMP[3].xy, TEMP[1].xxxx, IMM[1].xyxy
UCMP TEMP[1].x, TEMP[3].xxxx, TEMP[1].xxxx, TEMP[3].yyyy
";
const TAIL: &str = "MOV TEMP[1].y, CONST[0].yyyy
STORE BUFFER[0].xy, TEMP[0].zzzz, TEMP[1]
END\n\0";

fn shader<'a>(kinds: &[u32; 8], buf: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut at = 0;
    let mut put = |part: &str| {
        let end = at + part.len();
        buf.get_mut(at..end)?.copy_from_slice(part.as_bytes());
        at = end;
        Some(())
    };
    put(HEADER)?;
    for (i, &op) in kinds.iter().enumerate() {
        if op == 0 {
            break;
        }
        put(match op & 255 {
            1 => "AND",
            30 => "UADD",
            41 => "SHL",
            60 => "OR",
            82 => "UMUL",
            85 => "USHR",
            87 => "XOR",
            128 => "ADD",
            184 => "MUL",
            _ => return None,
        })?;
        put(" TEMP[1].x, TEMP[1].xxxx, ")?;
        if op & 512 != 0 {
            put("TEMP[2].xxxx")?;
        } else if op & 256 != 0 {
            put("TEMP[0].wwww")?;
        } else {
            put(if i < 4 { "CONST[1]" } else { "CONST[2]" })?;
            put([".xxxx", ".yyyy", ".zzzz", ".wwww"][i % 4])?;
        }
        put("\n")?;
        if op & 128 != 0 {
            put(FLUSH)?;
        }
    }
    put(TAIL)?;
    Some(&buf[..at])
}

#[derive(Default)]
pub struct Encoder {
    programs: Cache<8>,
    bound: Option<usize>,
    sequence: u32,
}

impl Encoder {
    /// Each packet enters a compute-only sub-context. Like the graphics
    /// encoder, discard this cache on a failed submission or device reset.
    pub fn dispatch(&mut self, out: &mut Out<'_>, tile: &Tile<'_>) -> Option<()> {
        if self.sequence == 0 {
            out.packet(29, 0, &[CONTEXT])?;
        }
        out.packet(28, 0, &[CONTEXT])?;
        let (slot, change) = self.programs.lookup(tile.kinds, &[self.bound]);
        let id = slot as u32 + 1;
        if let Some(evict) = change {
            if evict {
                out.destroy(4, id)?;
            }
            let mut source = [0; SOURCE_BYTES];
            out.shader(id, STAGE, shader(&tile.kinds, &mut source)?)?;
        }
        if self.bound != Some(slot) {
            out.packet(31, 0, &[id, STAGE])?;
            self.bound = Some(slot);
        }
        self.sequence = self.sequence.checked_add(1)?;
        let mut constants = [0; 14];
        constants[0] = STAGE;
        constants[2] = tile.input.first.base;
        constants[3] = self.sequence;
        for (dst, op) in constants[6..].iter_mut().zip(tile.input.first.operations) {
            *dst = op[1];
        }
        out.packet(12, 0, &constants)?;
        out.inline_write(BUFFER, 0, [0, 0, 1024, 1], 0, &tile.input.first.values)?;
        out.inline_write(BUFFER, 0, [1024, 0, 1024, 1], 0, &tile.input.second)?;
        out.inline_write(BUFFER, 0, [2048, 0, 2048, 1], 0, &[0; 512])?;
        out.packet(34, 0, &[STAGE, 0, 0, BYTES, BUFFER])?;
        out.packet(37, 0, &[LANES, 1, 1, 1, 1, 1, 0, 0])?;
        // PIPE_BARRIER_SHADER_BUFFER | PIPE_BARRIER_UPDATE_BUFFER.
        out.packet(36, 0, &[(1 << 1) | (1 << 11)])?;
        out.packet(28, 0, &[0])
    }

    /// The caller has observed the readback fence. Reject incomplete and
    /// stale lanes before changing the first word of the caller's result.
    pub fn finish(&self, words: &[u32], output: &mut [u32; 256]) -> Option<u32> {
        let result = words.get(512..1024)?;
        if self.sequence == 0 || result.chunks_exact(2).any(|p| p[1] != self.sequence) {
            return None;
        }
        for (dst, pair) in output.iter_mut().zip(result.chunks_exact(2)) {
            *dst = pair[0];
        }
        Some(self.sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deados_abi::LabWords;
    extern crate std;
    use std::vec;

    fn input() -> LabWordPair {
        LabWordPair {
            first: LabWords {
                base: 256,
                operations: [[0; 2]; 8],
                values: [0; 256],
            },
            second: [0; 256],
        }
    }

    #[test]
    fn word_dispatch_requires_complete_limits_and_barriers() {
        let mut caps = [0; 121];
        caps[0] = 2;
        caps[98] = 192;
        caps[108] = 1;
        caps[113] = 256;
        caps[115..121].fill(1);
        caps[118] = 256;
        assert!(supported(&caps));
        assert!(!supported(&caps[..120]));
        for (i, v) in [
            (0, 0),
            (98, 64),
            (98, 128),
            (108, 0),
            (113, 255),
            (115, 0),
            (116, 0),
            (117, 0),
            (118, 255),
            (119, 0),
            (120, 0),
        ] {
            let mut short = caps;
            short[i] = v;
            assert!(!supported(&short));
        }
    }

    #[test]
    fn only_valid_integer_chains_reach_compute() {
        let mut p = input();
        assert!(Tile::new(&p, false).is_none());
        for bad in [
            [0, 1],
            [128 | 256, 0],
            [184 | 512, 1],
            [30 | 1024, 0],
            [41, 32],
            [85, 32],
            [82 | 256, 0],
            [30 | 256, 1],
            [30 | 512, 1],
            [30 | 768, 0],
        ] {
            p.first.operations[0] = bad;
            assert!(Tile::new(&p, bad[0] & 512 != 0).is_none());
        }
        p.first.operations[0] = [30, 789];
        p.first.operations[2] = [1, 5];
        assert!(Tile::new(&p, false).is_none());
        p.first.operations[1] = [87 | 512, 0];
        assert!(Tile::new(&p, false).is_none());
        assert!(Tile::new(&p, true).is_some());
        for bad in [1, 255, 1 << 20, u32::MAX] {
            p.first.base = bad;
            assert!(Tile::new(&p, true).is_none());
        }
    }

    #[test]
    fn float_tiles_require_normal_operands_or_signed_zero() {
        let mut p = input();
        let tiny = 0x0080_0000;
        p.first.operations[0] = [184, 0x8000_0000];
        p.first.operations[1] = [640, 0];
        p.first.values[255] = tiny;
        p.second[255] = 0xff7f_ffff;
        assert!(Tile::new(&p, true).is_some());
        for v in [
            1,
            tiny - 1,
            0x8000_0001,
            0x7f80_0000,
            0xff80_0000,
            0x7fc0_0000,
        ] {
            p.first.operations[0][1] = v;
            assert!(Tile::new(&p, true).is_none());
            p.first.operations[0][1] = 0;
            p.first.values[255] = v;
            assert!(Tile::new(&p, true).is_none());
            p.first.values[255] = tiny;
            p.second[255] = v;
            assert!(Tile::new(&p, true).is_none());
            p.second[255] = 0;
        }
        p.first.operations[0] = [30, 0];
        assert!(Tile::new(&p, true).is_none());
        p.first.operations[0] = [696, 0];
        p.first.operations[1] = [87, 0];
        assert!(Tile::new(&p, true).is_none());
    }

    #[test]
    fn full_float_chain_flushes_each_intermediate_before_reuse() {
        let mut p = input();
        p.first.operations = [[184, 0x3f00_0000]; 8];
        p.first.operations[6] = [696, 0];
        p.first.operations[7] = [640, 0];
        let tile = Tile::new(&p, true).unwrap();
        let mut buf = [0; SOURCE_BYTES];
        let source = core::str::from_utf8(shader(&tile.kinds, &mut buf).unwrap()).unwrap();
        assert_eq!(source.matches(FLUSH).count(), 8);
        assert!(source.contains("MUL TEMP[1].x, TEMP[1].xxxx, CONST[2].yyyy"));
        assert!(source.contains("ADD TEMP[1].x, TEMP[1].xxxx, TEMP[2].xxxx"));
        let mut words = vec![0; 2048];
        Encoder::default()
            .dispatch(&mut Out::new(&mut words), &tile)
            .unwrap();
    }

    #[test]
    fn compute_packet_binds_constants_and_reuses_the_program() {
        let mut p = input();
        p.first.operations = [
            [30, 1],
            [1, 2],
            [60, 3],
            [41, 31],
            [85, 4],
            [82, 5],
            [30 | 256, 0],
            [87 | 512, 0],
        ];
        let tile = Tile::new(&p, true).unwrap();
        let mut buf = [0; 1024];
        let source = core::str::from_utf8(shader(&tile.kinds, &mut buf).unwrap()).unwrap();
        assert!(source.contains("USHR TEMP[1].x, TEMP[1].xxxx, CONST[2].xxxx"));
        assert!(source.contains("UADD TEMP[1].x, TEMP[1].xxxx, TEMP[0].wwww"));
        assert!(source.contains("XOR TEMP[1].x, TEMP[1].xxxx, TEMP[2].xxxx"));
        assert!(shader(&tile.kinds, &mut [0; 16]).is_none());
        let mut encoder = Encoder::default();
        for seq in 1..=2 {
            p.first.operations[0][1] = u32::MAX - seq;
            let mut words = vec![0; 2048];
            let mut out = Out::new(&mut words);
            encoder
                .dispatch(&mut out, &Tile::new(&p, true).unwrap())
                .unwrap();
            let mut data = out.words();
            let mut codes = vec![];
            while let Some((&h, rest)) = data.split_first() {
                let (payload, remaining) = rest.split_at((h >> 16) as usize);
                data = remaining;
                codes.push(h & 255);
                match h & 255 {
                    12 => assert_eq!(
                        payload,
                        [5, 0, 256, seq, 0, 0, u32::MAX - seq, 2, 3, 31, 4, 5, 0, 0]
                    ),
                    34 => assert_eq!(payload, [5, 0, 0, 4096, BUFFER]),
                    37 => assert_eq!(payload, [256, 1, 1, 1, 1, 1, 0, 0]),
                    36 => assert_eq!(payload, [2050]),
                    _ => {}
                }
            }
            if seq == 1 {
                assert_eq!(codes, [29, 28, 1, 31, 12, 9, 9, 9, 34, 37, 36, 28]);
            } else {
                assert_eq!(codes, [28, 12, 9, 9, 9, 34, 37, 36, 28]);
            }
        }
    }

    #[test]
    fn stale_last_lane_cannot_commit_a_partial_tile() {
        let encoder = Encoder {
            sequence: 7,
            ..Default::default()
        };
        let mut words = [0; 1024];
        let mut output = [0x12345678; 256];
        for (i, pair) in words[512..].chunks_exact_mut(2).enumerate() {
            pair.copy_from_slice(&[!(i as u32), 7]);
        }
        assert_eq!(encoder.finish(&words[..1023], &mut output), None);
        words[1023] = 6;
        assert_eq!(encoder.finish(&words, &mut output), None);
        assert_eq!(output, [0x12345678; 256]);
        words[1023] = 7;
        assert_eq!(encoder.finish(&words, &mut output), Some(7));
        assert_eq!(output, core::array::from_fn(|i| !(i as u32)));
    }
}
