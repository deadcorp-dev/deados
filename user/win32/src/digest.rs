//! Streaming SHA-1 and SHA-256 compression and padding (FIPS 180-4).
pub(super) const SHA1: u32 = 0x8004;
pub(super) const SHA256: u32 = 0x800c;
pub(super) struct Digest {
    pub algorithm: u32,
    state: [u32; 8],
    block: [u8; 64],
    len: u64,
    pub result: Option<[u8; 32]>,
}
impl Digest {
    pub fn new(algorithm: u32) -> Self {
        let state = if algorithm == SHA1 {
            [
                0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0, 0, 0, 0,
            ]
        } else {
            [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ]
        };
        Self {
            algorithm,
            state,
            block: [0; 64],
            len: 0,
            result: None,
        }
    }
    pub fn size(&self) -> usize {
        if self.algorithm == SHA1 { 20 } else { 32 }
    }
    pub fn update(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let at = self.len as usize % 64;
            let n = (64 - at).min(bytes.len());
            self.block[at..at + n].copy_from_slice(&bytes[..n]);
            self.len = self.len.wrapping_add(n as u64);
            bytes = &bytes[n..];
            if at + n == 64 {
                self.compress()
            }
        }
    }
    pub fn finish(&mut self) -> [u8; 32] {
        if let Some(result) = self.result {
            return result;
        }
        let mut pad = [0; 72];
        pad[0] = 0x80;
        let n = 64 - ((self.len as usize).wrapping_add(8) & 63);
        pad[n..n + 8].copy_from_slice(&self.len.wrapping_mul(8).to_be_bytes());
        self.update(&pad[..n + 8]);
        let mut result = [0; 32];
        for (out, x) in result.chunks_exact_mut(4).zip(self.state) {
            out.copy_from_slice(&x.to_be_bytes())
        }
        self.result = Some(result);
        result
    }
    fn compress(&mut self) {
        let mut w = [0u32; 80];
        for (out, bytes) in w.iter_mut().zip(self.block.chunks_exact(4)) {
            *out = u32::from_be_bytes(bytes.try_into().unwrap());
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        if self.algorithm == SHA1 {
            for i in 0..80 {
                if i >= 16 {
                    w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1)
                }
                let (mix, k) = match i {
                    0..20 => ((b & c) | (!b & d), 0x5a827999),
                    20..40 => (b ^ c ^ d, 0x6ed9eba1),
                    40..60 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                    _ => (b ^ c ^ d, 0xca62c1d6),
                };
                let t = a
                    .rotate_left(5)
                    .wrapping_add(mix)
                    .wrapping_add(e)
                    .wrapping_add(k)
                    .wrapping_add(w[i]);
                (a, b, c, d, e) = (t, a, b.rotate_left(30), c, d);
            }
        } else {
            for i in 0..64 {
                if i >= 16 {
                    let x = w[i - 15];
                    let y = w[i - 2];
                    let s = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
                    let t = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
                    w[i] = s
                        .wrapping_add(t)
                        .wrapping_add(w[i - 7])
                        .wrapping_add(w[i - 16]);
                }
                let s = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let t = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let p = h
                    .wrapping_add(s)
                    .wrapping_add((e & f) ^ (!e & g))
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let q = t.wrapping_add((a & b) ^ (a & c) ^ (b & c));
                (a, b, c, d, e, f, g, h) = (p.wrapping_add(q), a, b, c, d.wrapping_add(p), e, f, g);
            }
        }
        for (s, x) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(x)
        }
    }
}
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
