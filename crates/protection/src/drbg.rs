//! HMAC_DRBG with SHA-256, SP 800-90A Rev. 1 section 10.1.2.
//! Fixed request size. The caller must provision fresh seed material.
use super::{clear, hmac};

pub struct Generator {
    key: [u8; 32],
    value: [u8; 32],
    requests: u64,
}

impl Generator {
    /// 32 bytes of entropy and an independent 16-byte nonce.
    pub fn new(seed: &[u8; 48]) -> Self {
        let mut g = Self {
            key: [0; 32],
            value: [1; 32],
            requests: 0,
        };
        g.update(0, seed);
        g.update(1, seed);
        g
    }

    fn update(&mut self, step: u8, seed: &[u8]) {
        self.key = hmac(&self.key, &[&self.value, &[step], seed]);
        self.value = hmac(&self.key, &[&self.value]);
    }

    pub fn generate(&mut self) -> Option<[u8; 32]> {
        if self.requests >= 1 << 48 {
            return None;
        }
        self.requests += 1;
        let result = hmac(&self.key, &[&self.value]);
        self.value = result;
        self.update(0, &[]);
        Some(result)
    }
}

impl Drop for Generator {
    fn drop(&mut self) {
        clear(&mut self.value);
        clear(&mut self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consecutive_requests() {
        let mut g = Generator::new(&core::array::from_fn(|i| i as u8));
        // Independent Python hmac.digest calculation, two 256-bit requests.
        for value in [
            [
                0x0ffb80875a3e9022a4941a3fa1b0d361u128,
                0x1df14e1cf651a73ce9229b9f3ad56887,
            ],
            [
                0x08767656d3e9669eb668d1e1f5b80d27,
                0xbb1aee12ff719eeb83e3dce006718c16,
            ],
        ] {
            let b = g.generate().unwrap();
            assert_eq!(b[..16], value[0].to_be_bytes());
            assert_eq!(b[16..], value[1].to_be_bytes());
        }
        g.requests = 1 << 48;
        assert!(g.generate().is_none());
    }
}
