//! VirGL2 compute for independent 256-lane DWORD transforms. The only
//! program inputs are validated operations. Data, constants, and global
//! indices never become shader text or resource addresses.
use super::{Cache, Control, Out, R8};
use deados_abi::{LabWordPair, LabWords, WORD_WRITE_SECOND};
pub mod stream;

const STAGE: u32 = 5;
const CONTEXT: u32 = 2;
const BUFFER: u32 = 0x101;
const LANES: u32 = 256;
const BYTES: u32 = 4096;
pub const RESULT_BYTES: u32 = LANES * 8;
const SOURCE_BYTES: usize = 2048;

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
        width: RESULT_BYTES,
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
        LabWords::virgl_program(input.first.base, ops, paired)?;
        if ops[0][0] & 128 != 0
            && (!input
                .first
                .values
                .iter()
                .copied()
                .all(LabWords::float_operand)
                || paired && !input.second.iter().copied().all(LabWords::float_operand))
        {
            return None;
        }
        Some(Self {
            input,
            kinds: ops.map(|[op, _]| op),
        })
    }
}

// Each lane writes (value, sequence) at 8*thread. Only this prefix is
// transferred back. Input A starts at 2048, optional B at 3072.
const HEADER: &str = "COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 256
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL BUFFER[0]
DCL CONST[0..2]
DCL TEMP[0..3]
IMM[0] UINT32 {4, 2048, 8, 3072}
IMM[1] UINT32 {2139095040, 2147483648, 31, 0}
UMUL TEMP[0].x, SV[0].xxxx, IMM[0].xxxx
UMUL TEMP[0].z, SV[0].xxxx, IMM[0].zzzz
UADD TEMP[0].w, SV[0].xxxx, CONST[0].xxxx
";
const LOAD_FIRST: &str = "UADD TEMP[0].y, TEMP[0].xxxx, IMM[0].yyyy
LOAD TEMP[1].x, BUFFER[0], TEMP[0].yyyy
";
const LOAD_SECOND: &str = "UADD TEMP[0].y, TEMP[0].xxxx, IMM[0].wwww
LOAD TEMP[2].x, BUFFER[0], TEMP[0].yyyy
";
// Read the rounded bits after every float operation, including the
// multiply of a split MAD. An exponent of zero keeps only the sign.
const FLUSH: &str = "AND TEMP[3].xy, TEMP[1].xxxx, IMM[1].xyxy
UCMP TEMP[1].x, TEMP[3].xxxx, TEMP[1].xxxx, TEMP[3].yyyy
";
const FLUSH_SECOND: &str = "AND TEMP[3].xy, TEMP[2].xxxx, IMM[1].xyxy
UCMP TEMP[2].x, TEMP[3].xxxx, TEMP[2].xxxx, TEMP[3].yyyy
";
const TAIL: &str = "MOV TEMP[1].y, CONST[0].yyyy
STORE BUFFER[0].xy, TEMP[0].zzzz, TEMP[1]
END\n\0";

fn shader<'a>(kinds: &[u32; 8], reuse: u32, buf: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut at = 0;
    let mut put = |part: &str| {
        let end = at + part.len();
        buf.get_mut(at..end)?.copy_from_slice(part.as_bytes());
        at = end;
        Some(())
    };
    put(HEADER)?;
    // Reading the preceding result in place is safe only for the same
    // lane. Both reads precede this lane's unique final STORE.
    put(if reuse & 1 == 0 {
        LOAD_FIRST
    } else {
        "LOAD TEMP[1].x, BUFFER[0], TEMP[0].zzzz\n"
    })?;
    if kinds.iter().any(|op| op & 512 != 0) {
        put(if reuse & 2 == 0 {
            LOAD_SECOND
        } else {
            "LOAD TEMP[2].x, BUFFER[0], TEMP[0].zzzz\n"
        })?;
    }
    arithmetic(kinds, &mut put)?;
    put(TAIL)?;
    Some(&buf[..at])
}

fn arithmetic(kinds: &[u32; 8], put: &mut impl FnMut(&str) -> Option<()>) -> Option<()> {
    for (i, &op) in kinds.iter().enumerate() {
        if op == 0 {
            break;
        }
        // SM4 shifts use the five low count bits. Keep both
        // inputs intact for later operations. Masked writes retain the
        // original value and predicate in TEMP[3].xy.
        let shift = matches!(op & 255, 41 | 42 | 85) && op & (256 | 512) != 0;
        if shift {
            put(if op & 512 != 0 {
                "AND TEMP[3].z, TEMP[2].xxxx, IMM[1].zzzz\n"
            } else {
                "AND TEMP[3].z, TEMP[0].wwww, IMM[1].zzzz\n"
            })?;
        }
        put(match op & 255 {
            1 => "AND",
            30 => "UADD",
            32 => "USEQ",
            33 => "ISGE",
            34 => "ISLT",
            36 => "IMAX",
            37 => "IMIN",
            39 => "USNE",
            41 => "SHL",
            42 => "ISHR",
            60 => "OR",
            79 => "USLT",
            80 => "USGE",
            82 => "UMUL",
            83 => "UMAX",
            84 => "UMIN",
            85 => "USHR",
            87 => "XOR",
            128 => "ADD",
            184 => "MUL",
            _ => return None,
        })?;
        let second = op & WORD_WRITE_SECOND != 0;
        put(if second {
            " TEMP[2].x, TEMP[2].xxxx, "
        } else {
            " TEMP[1].x, TEMP[1].xxxx, "
        })?;
        if shift {
            put("TEMP[3].zzzz")?;
        } else if op & 512 != 0 {
            put("TEMP[2].xxxx")?;
        } else if op & 256 != 0 {
            put("TEMP[0].wwww")?;
        } else {
            put(if i < 4 { "CONST[1]" } else { "CONST[2]" })?;
            put([".xxxx", ".yyyy", ".zzzz", ".wwww"][i % 4])?;
        }
        put("\n")?;
        if op & 128 != 0 {
            put(if second { FLUSH_SECOND } else { FLUSH })?;
        }
    }
    Some(())
}

#[derive(Default)]
pub struct Encoder {
    programs: Cache<9>,
    completed_owner: Option<u32>,
    bound: Option<usize>,
    sequence: u32,
}

impl Encoder {
    /// Each packet enters a compute-only sub-context. Like the graphics
    /// encoder, discard this cache on a failed submission or device reset.
    pub fn dispatch(
        &mut self,
        out: &mut Out<'_>,
        tile: &Tile<'_>,
        owner: u32,
        previous: &[u32],
    ) -> Option<u32> {
        let paired = tile.kinds.iter().any(|op| op & 512 != 0);
        // Keep no user pointers or hash-only identities. The backing
        // contains the exact previous transfer until this submit returns.
        let mut reuse = 0;
        if self.completed_owner.take() == Some(owner) && previous.len() == 512 {
            let matches = |column: &[u32; 256]| {
                previous
                    .chunks_exact(2)
                    .zip(column)
                    .all(|(lane, &word)| lane[0] == word && lane[1] == self.sequence)
            };
            if matches(&tile.input.first.values) {
                reuse |= 1;
            }
            if paired && matches(&tile.input.second) {
                reuse |= 2;
            }
        }
        if self.sequence == 0 {
            out.packet(29, 0, &[CONTEXT])?;
        }
        out.packet(28, 0, &[CONTEXT])?;
        let mut key = [0; 9];
        key[..8].copy_from_slice(&tile.kinds);
        key[8] = reuse;
        let (slot, change) = self.programs.lookup(key, &[self.bound]);
        let id = slot as u32 + 1;
        if let Some(evict) = change {
            if evict {
                out.destroy(4, id)?;
            }
            let mut source = [0; SOURCE_BYTES];
            out.shader(id, STAGE, shader(&tile.kinds, reuse, &mut source)?)?;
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
        // Clear uninitialized stamps once. Checked increments never reuse
        // a stamp within the lifetime of this context, even across clients.
        if self.sequence == 1 {
            out.inline_write(BUFFER, 0, [0, 0, RESULT_BYTES, 1], 0, &[0; 512])?;
        }
        if reuse & 1 == 0 {
            out.inline_write(BUFFER, 0, [2048, 0, 1024, 1], 0, &tile.input.first.values)?;
        }
        if paired && reuse & 2 == 0 {
            out.inline_write(BUFFER, 0, [3072, 0, 1024, 1], 0, &tile.input.second)?;
        }
        out.packet(34, 0, &[STAGE, 0, 0, BYTES, BUFFER])?;
        out.packet(37, 0, &[LANES, 1, 1, 1, 1, 1, 0, 0])?;
        // PIPE_BARRIER_SHADER_BUFFER | PIPE_BARRIER_UPDATE_BUFFER.
        out.packet(36, 0, &[(1 << 1) | (1 << 11)])?;
        out.packet(28, 0, &[0])?;
        Some(reuse)
    }

    pub fn retire(&mut self, owner: u32) {
        if self.completed_owner == Some(owner) {
            self.completed_owner = None;
        }
    }

    /// The caller has observed the readback fence. Reject incomplete and
    /// stale lanes before changing the first word of the caller's result.
    pub fn finish(&mut self, owner: u32, words: &[u32], output: &mut [u32; 256]) -> Option<u32> {
        let result = words.get(..RESULT_BYTES as usize / 4)?;
        if self.sequence == 0 || result.chunks_exact(2).any(|p| p[1] != self.sequence) {
            return None;
        }
        for (dst, pair) in output.iter_mut().zip(result.chunks_exact(2)) {
            *dst = pair[0];
        }
        self.completed_owner = Some(owner);
        Some(self.sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn lane_multiply_rejects_noncanonical_parameters_and_unsupported_backends() {
        let mut p = input();
        p.first.operations = [[0; 2]; 8];
        p.first.operations[0] = [82 | 256, 0];
        assert!(LabWords::program(0, &p.first.operations, false).is_none());
        let tile = Tile::new(&p, false).unwrap();
        let mut buf = [0; 4096];
        let text = core::str::from_utf8(shader(&tile.kinds, 0, &mut buf).unwrap()).unwrap();
        assert!(text.contains("UMUL TEMP[1].x, TEMP[1].xxxx, TEMP[0].wwww"));
        p.first.operations[0][1] = 1;
        assert!(Tile::new(&p, false).is_none());
    }

    #[test]
    fn compare_masks_reject_mixed_selectors_and_unimplemented_backends() {
        let mut p = input();
        p.first.operations = [[0; 2]; 8];
        for (code, name) in [
            (32, "USEQ"),
            (33, "ISGE"),
            (34, "ISLT"),
            (39, "USNE"),
            (79, "USLT"),
            (80, "USGE"),
        ] {
            for source in [0, 256, 512] {
                let paired = source == 512;
                p.first.operations[0] = [code | source, 0];
                assert!(LabWords::program(0, &p.first.operations, paired).is_none());
                let kinds = Tile::new(&p, paired).unwrap().kinds;
                let mut buf = [0; 4096];
                let text = core::str::from_utf8(shader(&kinds, 0, &mut buf).unwrap()).unwrap();
                assert!(text.contains(name));
                p.first.operations[0][1] = u32::MAX;
                assert_eq!(Tile::new(&p, paired).is_some(), source == 0);
            }
            p.first.operations[0] = [code | 256 | 512, 0];
            assert!(Tile::new(&p, true).is_none());
        }
    }

    #[test]
    fn shift_counts_preserve_both_operands_and_reject_invalid_selectors() {
        let mut p = input();
        p.first.operations = [[0; 2]; 8];
        for op in [41, 42, 85] {
            for source in [256, 512] {
                let paired = source == 512;
                p.first.operations[0] = [op | source, 0];
                assert!(LabWords::program(0, &p.first.operations, paired).is_none());
                let kinds = Tile::new(&p, paired).unwrap().kinds;
                let mut buf = [0; 4096];
                let text = core::str::from_utf8(shader(&kinds, 0, &mut buf).unwrap()).unwrap();
                assert!(text.contains(if paired {
                    "AND TEMP[3].z, TEMP[2].xxxx, IMM[1].zzzz"
                } else {
                    "AND TEMP[3].z, TEMP[0].wwww, IMM[1].zzzz"
                }));
                assert!(text.contains(match op {
                    41 => "SHL TEMP[1].x, TEMP[1].xxxx, TEMP[3].zzzz",
                    42 => "ISHR TEMP[1].x, TEMP[1].xxxx, TEMP[3].zzzz",
                    _ => "USHR TEMP[1].x, TEMP[1].xxxx, TEMP[3].zzzz",
                }));
                p.first.operations[0][1] = 1;
                assert!(Tile::new(&p, paired).is_none());
            }
            p.first.operations[0] = [op | 256 | 512, 0];
            assert!(Tile::new(&p, true).is_none());
            p.first.operations[0] = [op, 32];
            assert!(Tile::new(&p, false).is_none());
        }
    }

    #[test]
    fn signed_extrema_and_arithmetic_shift_are_virgl_only() {
        let mut p = input();
        let ops = &mut p.first.operations;
        *ops = [[0; 2]; 8];
        for op in [36, 37, 42] {
            ops[0] = [op, 31];
            assert!(LabWords::program(0, ops, false).is_none());
        }
        ops[1] = [36 | 256, 0];
        ops[2] = [37 | 512, 0];
        let kinds = Tile::new(&p, true).unwrap().kinds;
        let mut buf = [0; 4096];
        let text = core::str::from_utf8(shader(&kinds, 0, &mut buf).unwrap()).unwrap();
        assert!(text.contains("ISHR TEMP[1].x, TEMP[1].xxxx, CONST[1].xxxx"));
        assert!(text.contains("IMAX TEMP[1].x, TEMP[1].xxxx, TEMP[0].wwww"));
        assert!(text.contains("IMIN TEMP[1].x, TEMP[1].xxxx, TEMP[2].xxxx"));
    }

    #[test]
    fn unsigned_extrema_are_virgl_only_and_keep_operand_selection() {
        let mut p = input();
        let ops = &mut p.first.operations;
        ops[0] = [83, 0x80000000];
        ops[1] = [84 | 256, 0];
        assert!(LabWords::program(0, ops, false).is_none());
        let kinds = Tile::new(&p, false).unwrap().kinds;
        let mut buf = [0; 4096];
        let text = core::str::from_utf8(shader(&kinds, 0, &mut buf).unwrap()).unwrap();
        assert!(text.contains("UMAX TEMP[1].x, TEMP[1].xxxx, CONST[1].xxxx"));
        assert!(text.contains("UMIN TEMP[1].x, TEMP[1].xxxx, TEMP[0].wwww"));
        p.first.operations[1] = [84 | 512, 0];
        assert!(Tile::new(&p, false).is_none());
        assert!(Tile::new(&p, true).is_some());
        p.first.operations[1][1] = 1;
        assert!(Tile::new(&p, true).is_none());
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
            [82 | 256, 1],
            [82 | 768, 0],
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
    fn paired_prefix_updates_only_the_second_column_before_the_join() {
        let mut p = input();
        p.first.operations = [[184, 0x3f00_0000]; 8];
        p.first.operations[0][0] |= 1024;
        p.first.operations[6] = [696, 0];
        p.first.operations[7] = [640, 0];
        let tile = Tile::new(&p, true).unwrap();
        let mut buf = [0; SOURCE_BYTES];
        let s = core::str::from_utf8(shader(&tile.kinds, 0, &mut buf).unwrap()).unwrap();
        assert!(
            s.contains("MUL TEMP[2].x, TEMP[2].xxxx, CONST[1].xxxx\nAND TEMP[3].xy, TEMP[2].xxxx")
        );
        assert!(s.contains("UCMP TEMP[2].x, TEMP[3].xxxx, TEMP[2].xxxx, TEMP[3].yyyy"));
        assert_eq!(s.matches(FLUSH).count(), 7);
        assert_eq!(s.matches("STORE ").count(), 1);
        assert!(Tile::new(&p, false).is_none());
        for (i, flag) in [(0, 2048), (2, 1024), (6, 1024)] {
            let mut bad = p;
            bad.first.operations[i][0] |= flag;
            assert!(Tile::new(&bad, true).is_none());
        }
        p.first.operations[1..].fill([0; 2]);
        assert!(Tile::new(&p, true).is_none());
        assert!(Tile::new(&p, false).is_none());
    }

    #[test]
    fn full_float_chain_flushes_each_intermediate_before_reuse() {
        let mut p = input();
        p.first.operations = [[184, 0x3f00_0000]; 8];
        p.first.operations[6] = [696, 0];
        p.first.operations[7] = [640, 0];
        let tile = Tile::new(&p, true).unwrap();
        let mut buf = [0; SOURCE_BYTES];
        let source = core::str::from_utf8(shader(&tile.kinds, 0, &mut buf).unwrap()).unwrap();
        assert_eq!(source.matches(FLUSH).count(), 8);
        assert!(source.contains("MUL TEMP[1].x, TEMP[1].xxxx, CONST[2].yyyy"));
        assert!(source.contains("ADD TEMP[1].x, TEMP[1].xxxx, TEMP[2].xxxx"));
        let mut words = vec![0; 2048];
        Encoder::default()
            .dispatch(&mut Out::new(&mut words), &tile, 1, &[])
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
        let source = core::str::from_utf8(shader(&tile.kinds, 0, &mut buf).unwrap()).unwrap();
        assert!(source.contains("USHR TEMP[1].x, TEMP[1].xxxx, CONST[2].xxxx"));
        assert!(source.contains("UADD TEMP[1].x, TEMP[1].xxxx, TEMP[0].wwww"));
        assert!(source.contains("XOR TEMP[1].x, TEMP[1].xxxx, TEMP[2].xxxx"));
        assert!(shader(&tile.kinds, 0, &mut [0; 16]).is_none());
        let mut encoder = Encoder::default();
        for seq in 1..=2 {
            p.first.operations[0][1] = u32::MAX - seq;
            let mut words = vec![0; 2048];
            let mut out = Out::new(&mut words);
            encoder
                .dispatch(&mut out, &Tile::new(&p, true).unwrap(), 1, &[])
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
                assert_eq!(codes, [28, 12, 9, 9, 34, 37, 36, 28]);
            }
        }
    }

    #[test]
    fn scalar_dispatch_skips_b_and_reads_only_results() {
        let mut p = input();
        p.first.operations[0] = [30, 2];
        p.second.fill(0xdeadbeef);
        let tile = Tile::new(&p, false).unwrap();
        let mut buf = [0; SOURCE_BYTES];
        let s = core::str::from_utf8(shader(&tile.kinds, 0, &mut buf).unwrap()).unwrap();
        assert_eq!(s.matches("LOAD ").count(), 1);
        let mut encoder = Encoder::default();
        for seq in 1..=2 {
            let mut words = vec![0; 2048];
            let mut out = Out::new(&mut words);
            encoder.dispatch(&mut out, &tile, 1, &[]).unwrap();
            let mut data = out.words();
            let mut writes = vec![];
            while let Some((&h, rest)) = data.split_first() {
                let (payload, remaining) = rest.split_at((h >> 16) as usize);
                if h & 255 == 9 {
                    writes.push((payload[5], payload[8]));
                    assert!(!payload.contains(&0xdeadbeef));
                }
                data = remaining;
            }
            if seq == 1 {
                assert_eq!(writes, [(0, 2048), (2048, 1024)]);
            } else {
                assert_eq!(writes, [(2048, 1024)]);
            }
        }
        let mut control = [0; 18];
        assert_eq!(read().encode(42, &mut control), Some(18));
        assert_eq!(control[0], 0x206);
        assert_eq!(&control[6..12], &[0, 0, 0, 2048, 1, 1]);
        encoder.sequence = u32::MAX;
        assert!(
            encoder
                .dispatch(&mut Out::new(&mut [0; 2048]), &tile, 1, &[])
                .is_none()
        );
    }

    #[test]
    fn reuse_requires_the_complete_previous_transfer_and_same_live_owner() {
        let mut p = input();
        p.first.operations[0] = [542, 0];
        let mut encoder = Encoder::default();
        let mut previous = [0; 512];
        let mut output = [0; 256];
        for (i, (owner, expected)) in [(7, 0), (7, 3), (7, 2), (7, 1), (8, 0), (8, 0), (8, 0)]
            .into_iter()
            .enumerate()
        {
            if i == 2 {
                p.first.values[255] = 9;
            }
            if i == 3 {
                p.first.values[255] = 0;
                p.second[0] = 42;
            }
            if i == 4 {
                p.second[0] = 0;
            }
            if i == 5 {
                encoder.retire(owner);
            }
            if i == 6 {
                previous[511] -= 1;
            }
            let tile = Tile::new(&p, true).unwrap();
            let mut words = vec![0; 2048];
            let mut out = Out::new(&mut words);
            assert_eq!(
                encoder.dispatch(&mut out, &tile, owner, &previous),
                Some(expected)
            );
            let mut data = out.words();
            let mut writes = vec![];
            let mut created = false;
            while let Some((&h, rest)) = data.split_first() {
                let (payload, remaining) = rest.split_at((h >> 16) as usize);
                created |= h & 255 == 1;
                if h & 255 == 9 {
                    writes.push(payload[5]);
                }
                data = remaining;
            }
            assert_eq!(created, i < 4);
            assert_eq!(writes.contains(&2048), expected & 1 == 0);
            assert_eq!(writes.contains(&3072), expected & 2 == 0);
            for lane in previous.chunks_exact_mut(2) {
                lane[1] = i as u32 + 1;
            }
            assert_eq!(
                encoder.finish(owner, &previous, &mut output),
                Some(i as u32 + 1)
            );
        }
    }

    #[test]
    fn stale_last_lane_cannot_commit_a_partial_tile() {
        let mut encoder = Encoder {
            sequence: 7,
            ..Default::default()
        };
        let mut words = [0; 512];
        let mut output = [0x12345678; 256];
        for (i, pair) in words.chunks_exact_mut(2).enumerate() {
            pair.copy_from_slice(&[!(i as u32), 7]);
        }
        assert_eq!(encoder.finish(1, &words[..511], &mut output), None);
        words[511] = 6;
        assert_eq!(encoder.finish(1, &words, &mut output), None);
        assert_eq!(output, [0x12345678; 256]);
        words[511] = 7;
        assert_eq!(encoder.finish(1, &words, &mut output), Some(7));
        assert_eq!(output, core::array::from_fn(|i| !(i as u32)));
    }
}
