//! FIPS 197 AES-128 for GCM and key unwrapping on CPUs without AES-NI.
//! Evaluate SubBytes in GF(256), eight lanes at a time, with fixed
//! iteration counts and no key-indexed table reads.
use super::{Block, clear, xor};
const LOW: u64 = 0x0101010101010101;

fn mul(mut x: u64, mut y: u64) -> u64 {
    let mut result = 0;
    for _ in 0..8 {
        result ^= x & ((y & LOW) * 255);
        let carries = (x >> 7) & LOW;
        x = ((x << 1) & !LOW) ^ (carries * 0x1b);
        y = (y >> 1) & !(LOW << 7);
    }
    result
}

fn inverse(x: u64) -> u64 {
    // x^254 is the multiplicative inverse for nonzero x and maps 0 to 0.
    let x2 = mul(x, x);
    let x3 = mul(x, x2);
    let x6 = mul(x3, x3);
    let x12 = mul(x6, x6);
    let x15 = mul(x12, x3);
    let x30 = mul(x15, x15);
    let x60 = mul(x30, x30);
    let x120 = mul(x60, x60);
    let x240 = mul(x120, x120);
    mul(mul(x240, x12), x2)
}

fn sub(x: u64) -> u64 {
    let a = inverse(x);
    let mut value = a ^ (LOW * 0x63);
    for i in 1..=4 {
        let mask = LOW * ((1 << i) - 1);
        value ^= ((a << i) & !mask) | ((a >> (8 - i)) & mask);
    }
    value
}

// Undo the affine transform independently in each byte before inversion.
fn inv_sub(x: u64) -> u64 {
    let mut a = LOW * 5;
    for i in [1, 3, 6] {
        let mask = LOW * ((1 << i) - 1);
        a ^= ((x << i) & !mask) | ((x >> (8 - i)) & mask);
    }
    inverse(a)
}

pub(crate) struct Keys([Block; 11]);

impl Drop for Keys {
    fn drop(&mut self) {
        for k in &mut self.0 {
            clear(k);
        }
    }
}

impl Keys {
    pub(super) fn expand(key: &Block) -> Self {
        let mut keys = Self([[0; 16]; 11]);
        keys.0[0] = *key;
        for (i, rc) in [1, 2, 4, 8, 16, 32, 64, 128, 27, 54]
            .into_iter()
            .enumerate()
        {
            let prev = &keys.0[i];
            let mut k = *prev;
            let last = u32::from_le_bytes(prev[12..].try_into().unwrap());
            let next = sub(u64::from(last.rotate_right(8))).to_le_bytes();
            k[0] ^= rc;
            for j in 0..4 {
                k[j] ^= next[j];
            }
            for j in 4..16 {
                k[j] ^= k[j - 4];
            }
            keys.0[i + 1] = k;
        }
        keys
    }

    pub(super) fn decrypt(&self, b: &mut Block) {
        xor(b, &self.0[10]);
        for round in (0..10).rev() {
            let prev = *b;
            for i in 0..16 {
                b[i] = prev[(i + 16 - 4 * (i % 4)) % 16];
            }
            for lane in b.chunks_exact_mut(8) {
                let x = u64::from_le_bytes(lane[..].try_into().unwrap());
                lane.copy_from_slice(&inv_sub(x).to_le_bytes());
            }
            xor(b, &self.0[round]);
            if round != 0 {
                for col in b.chunks_exact_mut(4) {
                    let x = u32::from_le_bytes(col[..].try_into().unwrap());
                    let y = mul(x as u64, LOW * 14)
                        ^ mul(x.rotate_right(8) as u64, LOW * 11)
                        ^ mul(x.rotate_right(16) as u64, LOW * 13)
                        ^ mul(x.rotate_right(24) as u64, LOW * 9);
                    col.copy_from_slice(&(y as u32).to_le_bytes());
                }
            }
        }
    }

    pub(super) fn encrypt(&self, b: &mut Block) {
        xor(b, &self.0[0]);
        for round in 1..=10 {
            for lane in b.chunks_exact_mut(8) {
                let x = u64::from_le_bytes(lane[..].try_into().unwrap());
                lane.copy_from_slice(&sub(x).to_le_bytes());
            }
            let a = *b;
            for i in 0..16 {
                b[i] = a[(i + 4 * (i % 4)) % 16];
            }
            if round < 10 {
                for col in b.chunks_exact_mut(4) {
                    let a: [u8; 4] = col[..].try_into().unwrap();
                    let t = a[0] ^ a[1] ^ a[2] ^ a[3];
                    for j in 0..4 {
                        let d = a[j] ^ a[(j + 1) % 4];
                        col[j] ^= t ^ (d << 1) ^ ((d >> 7) * 0x1b);
                    }
                }
            }
            xor(b, &self.0[round]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fips197_appendix_c() {
        let keys = Keys::expand(&core::array::from_fn(|i| i as u8));
        let mut data = core::array::from_fn(|i| (17 * i) as u8);
        keys.encrypt(&mut data);
        assert_eq!(
            u128::from_be_bytes(data),
            0x69c4e0d86a7b0430d8cdb78070b4c55a
        );
        keys.decrypt(&mut data);
        assert_eq!(data, core::array::from_fn(|i| (17 * i) as u8));
    }
}
