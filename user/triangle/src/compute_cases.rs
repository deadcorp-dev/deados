//! The same DXBC, initial buffers and independent results feed WARP,
//! packet replay, and the installed DeadOS D3D11 runtime.
use alloc::{vec, vec::Vec};

#[derive(Clone, Copy, PartialEq)]
pub enum Case {
    Scalar,
    Bits,
    Pair,
    Fields,
    Raw,
    Float40,
    Float41,
    Scale,
    Magnitude,
    Weighted40,
    Weighted41,
    MixBits,
    RawMix,
    Matrix40,
    Matrix41,
    RawTile,
    RowId,
    Clip,
    Inside,
    Pack40,
    Pack41,
    Unpack,
    GroupColor,
    GroupRow,
    SharedTile,
    Broadcast,
    SharedRow,
}
use Case::*;

pub const CASES: [Case; 27] = [
    Scalar, Bits, Pair, Fields, Raw, Float40, Float41, Scale, Magnitude, Weighted40, Weighted41,
    MixBits, RawMix, Matrix40, Matrix41, RawTile, RowId, Clip, Inside, Pack40, Pack41, Unpack,
    GroupColor, GroupRow, SharedTile, Broadcast, SharedRow,
];
pub const GUARD: u32 = 0xbada55;
pub const LANES: usize = 272;

pub struct Data {
    pub a: Vec<u32>,
    pub b: Vec<u32>,
    pub cb: [u32; 4],
    pub expected: Vec<u32>,
}

impl Case {
    // A boot with the original diagnostic DLL supports the first eight
    // programs. Test later lowering changes through the linked compiler.
    pub fn linked(self) -> bool {
        matches!(
            self,
            Magnitude
                | Weighted40
                | Weighted41
                | MixBits
                | RawMix
                | Matrix40
                | Matrix41
                | RawTile
                | RowId
                | Clip
                | Inside
                | Pack40
                | Pack41
                | Unpack
                | GroupColor
                | GroupRow
                | SharedTile
                | Broadcast
                | SharedRow
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Scalar => "scalar40",
            Bits => "bits41",
            Pair => "pair41",
            Fields => "fields41",
            Raw => "raw41",
            Float40 => "float40",
            Float41 => "float41",
            Scale => "scale41",
            Magnitude => "magnitude41",
            Weighted40 => "weighted40",
            Weighted41 => "weighted41",
            MixBits => "mixbits41",
            RawMix => "rawmix41",
            Matrix40 => "matrix40",
            Matrix41 => "matrix41",
            RawTile => "rawtile41",
            RowId => "rowid41",
            Clip => "clip41",
            Inside => "inside40",
            Pack40 => "pack40",
            Pack41 => "pack41",
            Unpack => "unpack41",
            GroupColor => "groupcolor41",
            GroupRow => "grouprow41",
            SharedTile => "sharedtile41",
            Broadcast => "broadcast41",
            SharedRow => "sharedrow40",
        }
    }

    pub fn code(self) -> &'static [u8] {
        macro_rules! blob {
            ($name:literal) => {
                include_bytes!(concat!(env!("DEADOS_COMPUTE_DIR"), "/", $name, ".dxbc"))
            };
        }
        match self {
            Scalar => blob!("compute40"),
            Bits => blob!("bits"),
            Pair => blob!("pair"),
            Fields => blob!("fields"),
            Raw => blob!("rawmap"),
            Float40 => blob!("floats40"),
            Float41 => blob!("floats"),
            Scale => blob!("scale"),
            Magnitude => blob!("magnitude"),
            Weighted40 => blob!("weightedSum40"),
            Weighted41 => blob!("weightedSum"),
            MixBits => blob!("mixbits"),
            RawMix => blob!("rawmix"),
            Matrix40 => blob!("matrixTile40"),
            Matrix41 => blob!("matrixTile"),
            RawTile => blob!("rawTile"),
            RowId => blob!("rowId"),
            Clip => blob!("clipRows"),
            Inside => blob!("insideRows40"),
            Pack40 => blob!("packTiles40"),
            Pack41 => blob!("packTiles"),
            Unpack => blob!("unpackTiles"),
            GroupColor => blob!("groupColor"),
            GroupRow => blob!("groupRow"),
            SharedTile => blob!("sharedTile"),
            Broadcast => blob!("broadcast"),
            SharedRow => blob!("sharedRow40"),
        }
    }

    pub fn groups(self) -> [u32; 2] {
        match self {
            Matrix40 | Matrix41 | RawTile | RowId | Clip | Inside => [3, 4],
            Pack40 | Pack41 | Unpack | GroupColor | SharedTile | Broadcast | SharedRow => [4, 4],
            GroupRow => [16, 1],
            Scalar | Bits | Scale => [34, 1],
            _ => [17, 1],
        }
    }

    pub fn stride(self) -> u32 {
        match self {
            Scalar | Bits | Scale | RowId | Clip | Inside | Pack40 | Pack41 | GroupRow => 4,
            Raw | RawMix | RawTile | Unpack | Broadcast => 0,
            _ => 16,
        }
    }

    pub fn requests(self) -> u64 {
        // Each stored component needs a full 256-lane tile and a short tail.
        match self {
            Scalar | Bits | Scale | RowId | Clip | Inside | Pack40 | Pack41 | GroupRow
            | Broadcast => 2,
            Fields | Raw | RawTile | Unpack => 4,
            Weighted40 | Weighted41 | MixBits | SharedTile | SharedRow => 16,
            _ => 8,
        }
    }

    pub fn data(self) -> Data {
        // The 24 by 16 dispatches include padding between records and
        // guards around the largest transposed view.
        let lanes = if self.groups()[1] == 1 {
            LANES
        } else {
            24 * 16
        };
        let records = if lanes == LANES { lanes } else { 24 * 20 };
        let n = records * if self.stride() == 4 { 1 } else { 4 };
        let floating = matches!(
            self,
            Float40
                | Float41
                | Scale
                | Magnitude
                | Weighted40
                | Weighted41
                | Matrix40
                | Matrix41
                | GroupColor
                | SharedRow
        );
        let source = |seed: u32| -> Vec<u32> {
            (0..n + 16)
                .map(|i| {
                    let j = i as u32 + seed;
                    if floating {
                        // Exact dyadic products also agree under fused MAD.
                        (((j * 17 % 61) as f32 - 30.) * 0.125).to_bits()
                    } else {
                        j.wrapping_mul(0xf923abcd) ^ (j * j + 0x1234)
                    }
                })
                .collect()
        };
        let swap = matches!(self, Float41 | Weighted41 | Matrix41 | Pack41);
        let a = source(if swap { 17 } else { 3 });
        let b = if self.stride() == 16 {
            source(if swap { 3 } else { 17 })
        } else {
            Vec::new()
        };
        let cb = match self {
            Float40 | Float41 | Scale | Magnitude | Weighted40 | Weighted41 => {
                [-2.0f32, 0.25, 3.5, if swap { 4.25 } else { -0.75 }].map(f32::to_bits)
            }
            Raw | RawMix => [24, 0x7fffffff, 0, 0],
            Matrix40 | Matrix41 => [27, 17, 28, 2],
            RawTile => [27 * 16, 20 * 16, 24, 0x7fffffff],
            RowId => [24, 31, 0, 0],
            Clip | Inside => [21, 13, 0x7fffffff, 0],
            Pack40 | Pack41 => [22, 14, 4, 27],
            Unpack => [4, 27 * 16, 28 * 16, 0x7fffffff],
            GroupColor => [5, 28, 0, 0],
            SharedTile => [26, 29, 17, 0x9e3779b9],
            Broadcast => [25 * 16, 28 * 16, 19, 0xeca86420],
            _ => [17, 91, 0xdeadbeef, 0x80000000],
        };
        // Include untouched fields and a full guard region after the dispatch.
        let mut expected = vec![GUARD; n + 16];
        for i in 0..lanes {
            let at = 4 * i;
            let (x, y) = (i % 24, i / 24);
            let tile = (y / 4) * 4 + x / 6;
            let local = (y % 4) * 6 + x % 6;
            let transpose = (x % 6) * 4 + y % 4;
            match self {
                SharedTile => {
                    let sx = x / 6 * 6 + transpose % 6;
                    let sy = y / 4 * 4 + transpose / 6;
                    let fetch = |u: usize, v: usize, k: usize| {
                        a[(v * 26 + u) * 4 + [2, 0, 1, 3][k]] ^ cb[3]
                    };
                    for k in 0..4 {
                        expected[(y * 29 + x) * 4 + k] = fetch(sx, sy, k)
                            .wrapping_mul(17)
                            .wrapping_add(fetch(x, y, 3 - k));
                    }
                }
                Broadcast => {
                    let leader = (y / 4 * 4 + 3) * 25 + x / 6 * 6 + 1;
                    expected[(y * 28 + x) * 4 + 1] =
                        (a[leader * 4] ^ cb[3]).wrapping_add(a[(y * 25 + x) * 4]);
                }
                SharedRow => {
                    let head = (i - x % 6) * 4;
                    for k in 0..4 {
                        let sample = f32::from_bits(a[at + (k + 3) % 4]);
                        let first = f32::from_bits(a[head + [2, 1, 0, 3][k]]);
                        expected[at + k] = (sample * 0.25 + first * 0.5).to_bits();
                    }
                }
                GroupRow => expected[i] = (a[i / 17] ^ a[i % 17 + 23]).wrapping_add(i as u32),
                Pack40 | Pack41 => {
                    if x < 22 && y < 14 {
                        expected[tile * 27 + local] =
                            a[y * 22 + x].wrapping_mul(13) ^ transpose as u32;
                    }
                }
                Unpack => {
                    let src = (tile * 27 + transpose) * 4;
                    let dst = (y * 28 + x) * 4;
                    for k in 0..2 {
                        expected[dst + 1 + k] = a[src + 1 - k]
                            .wrapping_mul(cb[3])
                            .wrapping_add(local as u32);
                    }
                }
                GroupColor => {
                    let palette = ((y / 4) * 5 + x / 6) * 4;
                    for k in 0..4 {
                        expected[(y * 28 + x) * 4 + k] = (f32::from_bits(a[palette + 3 - k])
                            + f32::from_bits(b[local * 4 + (k + 1) % 4]) * 0.25)
                            .to_bits();
                    }
                }
                Clip | Inside => {
                    if x < 21 && y < 13 {
                        let j = y * 21 + x;
                        expected[j] = if self == Clip {
                            (a[j] ^ cb[2]).wrapping_add(x as u32)
                        } else {
                            a[j].wrapping_add(cb[2]) ^ y as u32
                        };
                    }
                }
                Matrix40 | Matrix41 => {
                    let src = (y * 27 + x) * 4;
                    let transpose = (x * 17 + y) * 4;
                    let dst = (y * 28 + x + 2) * 4;
                    for (k, j) in [2, 0, 1, 3].into_iter().enumerate() {
                        expected[dst + k] = (f32::from_bits(a[src + j]) * 0.5
                            + f32::from_bits(b[transpose + 3 - k]))
                        .to_bits();
                    }
                }
                RawTile => {
                    let src = (y * 27 + x) * 4 + 6;
                    let dst = (x * 20 + y) * 4;
                    expected[dst + 1] = a[src + 3].wrapping_mul(cb[3]) ^ y as u32;
                    expected[dst + 2] = a[src + 1].wrapping_mul(cb[3]) ^ y as u32;
                }
                RowId => expected[i] = a[i].wrapping_mul(cb[1]) ^ i as u32,
                Scale => {
                    expected[i] = (f32::from_bits(a[i]) * f32::from_bits(cb[0])
                        + f32::from_bits(cb[2]))
                    .to_bits()
                }
                Weighted40 | Weighted41 => {
                    for k in 0..4 {
                        let x = f32::from_bits(a[at + (k ^ 1)]);
                        let y = f32::from_bits(b[at + 3 - k]);
                        expected[at + k] =
                            (x * f32::from_bits(cb[k]) + y * f32::from_bits(cb[k ^ 2])).to_bits();
                    }
                }
                MixBits => {
                    for (k, j) in [2, 0, 1, 3].into_iter().enumerate() {
                        let x = (a[at + j] ^ cb[k]).wrapping_mul(17);
                        let y = b[at + 3 - k].wrapping_add(i as u32) >> 3;
                        expected[at + k] = (x ^ y).wrapping_add(cb[(k + 1) % 4]);
                    }
                }
                RawMix => {
                    let s = at + 6;
                    expected[at + 1] = (a[s + 3] ^ cb[1]).wrapping_add(a[s] >> 5);
                    expected[at + 2] = (a[s + 1] ^ cb[1]).wrapping_add(a[s + 2] >> 5);
                }
                Magnitude => {
                    for k in 0..4 {
                        let x = f32::from_bits(a[at + (k ^ 1)]);
                        let y = f32::from_bits(b[at + 3 - k]);
                        expected[at + k] = (-x.abs() * f32::from_bits(cb[k]).abs() - y).to_bits();
                    }
                }
                Scalar => expected[i] = a[i].wrapping_mul(cb[0]).wrapping_add(cb[1]) ^ i as u32,
                Bits => expected[i] = (((a[i] >> 3 & 0x07ff0fff) | 0x00402010) << 4) + i as u32,
                Fields => {
                    expected[at + 1] = a[at + 2].wrapping_add(21) ^ b[at + 1];
                    expected[at + 2] = a[at + 1].wrapping_add(4369) ^ b[at];
                }
                Raw => {
                    let s = at + 6;
                    expected[at + 1] = a[s + 3].wrapping_mul(cb[1]).wrapping_add(a[s]) ^ i as u32;
                    expected[at + 2] =
                        a[s + 1].wrapping_mul(cb[1]).wrapping_add(a[s + 2]) ^ i as u32;
                }
                Pair | Float40 | Float41 => {
                    for k in 0..4 {
                        let x = a[at + k];
                        let y = b[at + (4 - k) % 4];
                        let bias = cb[(k + 1) % 4];
                        expected[at + k] = if floating {
                            ((f32::from_bits(x) * f32::from_bits(y) + f32::from_bits(bias)) * 0.5
                                + 0.125)
                                .to_bits()
                        } else {
                            (x.wrapping_mul(y).wrapping_add(bias) ^ i as u32)
                                .wrapping_add(0x7fffffff)
                        };
                    }
                }
            }
        }
        Data { a, b, cb, expected }
    }
}
