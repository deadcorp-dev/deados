//! A2DP 1.4.1 Appendix B. 48 kHz, stereo, 8 subbands, 16 blocks.
//! Integer filter bank. Table 8.24 rounded to Q20 and the cosine
//! matrix of B.7.1 rounded to Q14. Samples stay in Q10 until packing.
pub const BYTES: usize = 76;
pub const POOL: u8 = 32;
const FILTER: [i32; 80] = [
    0, 164, 360, 582, 864, 1195, 1548, 1870, 2110, 2206, 2091, 1695, 946, -187, -1730, -3667, 5934,
    8419, 10966, 13366, 15364, 16677, 17009, 16063, 13566, 9288, 3066, -5155, -15352, -27378,
    -40973, -55771, 71302, 87016, 102315, 116598, 129252, 139738, 147591, 152452, 154094, 152452,
    147591, 139738, 129252, 116598, 102315, 87016, -71302, -55771, -40973, -27378, -15352, -5155,
    3066, 9288, 13566, 16063, 17009, 16677, 15364, 13366, 10966, 8419, -5934, -3667, -1730, -187,
    946, 1695, 2091, 2206, 2110, 1870, 1548, 1195, 864, 582, 360, 164,
];
const MATRIX: [[i32; 16]; 8] = [
    [
        11585, 13623, 15137, 16069, 16384, 16069, 15137, 13623, 11585, 9102, 6270, 3196, 0, -3196,
        -6270, -9102,
    ],
    [
        -11585, -3196, 6270, 13623, 16384, 13623, 6270, -3196, -11585, -16069, -15137, -9102, 0,
        9102, 15137, 16069,
    ],
    [
        -11585, -16069, -6270, 9102, 16384, 9102, -6270, -16069, -11585, 3196, 15137, 13623, 0,
        -13623, -15137, -3196,
    ],
    [
        11585, -9102, -15137, 3196, 16384, 3196, -15137, -9102, 11585, 13623, -6270, -16069, 0,
        16069, 6270, -13623,
    ],
    [
        11585, 9102, -15137, -3196, 16384, -3196, -15137, 9102, 11585, -13623, -6270, 16069, 0,
        -16069, 6270, 13623,
    ],
    [
        -11585, 16069, -6270, -9102, 16384, -9102, -6270, 16069, -11585, -3196, 15137, -13623, 0,
        13623, -15137, 3196,
    ],
    [
        -11585, 3196, 6270, -13623, 16384, -13623, 6270, 3196, -11585, 16069, -15137, 9102, 0,
        -9102, 15137, -16069,
    ],
    [
        11585, -13623, 15137, -16069, 16384, -16069, 15137, -13623, 11585, -9102, 6270, -3196, 0,
        3196, -6270, 9102,
    ],
];

pub struct Encoder {
    history: [[i16; 2]; 80],
}

impl Encoder {
    pub const fn new() -> Self {
        Self {
            history: [[0; 2]; 80],
        }
    }

    pub fn encode(&mut self, pcm: &[[i16; 2]; 128], out: &mut [u8; BYTES]) {
        let mut blocks = [[0i32; 16]; 16];
        let mut scales = [0u8; 16];
        for (samples, block) in pcm.chunks_exact(8).zip(&mut blocks) {
            self.history.copy_within(0..72, 8);
            for (dest, src) in self.history[..8].iter_mut().zip(samples.iter().rev()) {
                *dest = *src;
            }
            for ch in 0..2 {
                let mut sums = [0i64; 16];
                for (i, &w) in FILTER.iter().enumerate() {
                    sums[i % 16] += i64::from(self.history[i][ch]) * i64::from(w);
                }
                for (band, row) in MATRIX.iter().enumerate() {
                    let v = row
                        .iter()
                        .zip(sums)
                        .map(|(&a, b)| i64::from(a) * b)
                        .sum::<i64>();
                    let x = ((v + (1 << 23)) >> 24) as i32;
                    let i = ch * 8 + band;
                    block[i] = x;
                    while scales[i] < 15 && x.unsigned_abs() >= 2048 << scales[i] {
                        scales[i] += 1;
                    }
                }
            }
        }
        let bits = allocation(scales);
        out.fill(0);
        out[..3].copy_from_slice(&[0x9c, 0xf9, POOL]);
        for (dst, pair) in out[4..12].iter_mut().zip(scales.chunks_exact(2)) {
            *dst = pair[0] << 4 | pair[1];
        }
        let mut crc = 15u8;
        for &b in out[1..3].iter().chain(&out[4..12]) {
            crc ^= b;
            for _ in 0..8 {
                crc = if crc & 128 != 0 {
                    (crc << 1) ^ 0x1d
                } else {
                    crc << 1
                };
            }
        }
        out[3] = crc;
        let mut pos = 96;
        for block in blocks {
            for i in 0..16 {
                let n = bits[i];
                let limit = 2048i64 << scales[i];
                let value = (i64::from(block[i]) + limit).clamp(0, limit * 2);
                let code = value * ((1i64 << n) - 1) >> (12 + scales[i]);
                for bit in (0..n).rev() {
                    out[pos / 8] |= (((code >> bit) & 1) as u8) << (7 - pos % 8);
                    pos += 1;
                }
            }
        }
        debug_assert_eq!(pos, BYTES * 8);
    }
}

// B.6.3.2. Find the lowest complete slice that fits. Residual bits
// alternate left/right within each band, unlike the stored sample order.
fn allocation(scales: [u8; 16]) -> [u8; 16] {
    let offsets = [-4, 0, 0, 0, 0, 0, 1, 2];
    let need = core::array::from_fn::<_, 16, _>(|i| {
        let loud = scales[i] as i32 - offsets[i % 8];
        if scales[i] == 0 {
            -5
        } else if loud > 0 {
            loud / 2
        } else {
            loud
        }
    });
    let mut slice = 10;
    let (mut bits, mut left) = loop {
        let n = need.map(|v| {
            if v - slice < 2 {
                0
            } else {
                (v - slice).min(16) as u8
            }
        });
        let count = n.iter().copied().map(u16::from).sum::<u16>();
        let next = need
            .iter()
            .map(|&v| match v - slice {
                1 => 2,
                2..=15 => 1,
                _ => 0,
            })
            .sum::<u16>();
        if count + next > u16::from(POOL) {
            break (n, POOL - count as u8);
        }
        slice -= 1;
    };
    for pass in 0..2 {
        for j in 0..16 {
            if left == 0 {
                return bits;
            }
            let i = j / 2 + (j % 2) * 8;
            let add = if bits[i] == 16 {
                0
            } else if pass == 1 || bits[i] >= 2 {
                1
            } else if left >= 2 && need[i] == slice + 1 {
                2
            } else {
                0
            };
            bits[i] += add;
            left -= add;
        }
    }
    bits
}
