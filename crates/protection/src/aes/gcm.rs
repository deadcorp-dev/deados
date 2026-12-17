//! NIST SP 800-38D. AES-128, 96-bit IV and full 128-bit tag. Intended
//! only for bounded TLS records. Authenticate before exposing plaintext.
use super::Block;
#[cfg(not(target_os = "none"))]
use super::xor;
#[cfg(not(target_os = "none"))]
use super::{Schedule, available, block, expand};

#[cfg(not(target_os = "none"))]
fn multiply(x: u128, mut y: u128) -> u128 {
    let mut z = 0;
    for bit in (0..128).rev() {
        z ^= y & 0u128.wrapping_sub((x >> bit) & 1);
        y = (y >> 1) ^ ((0xe1u128 << 120) & 0u128.wrapping_sub(y & 1));
    }
    z
}

#[cfg(not(target_os = "none"))]
fn hash(h: u128, aad: &[u8], data: &[u8]) -> u128 {
    let mut sum = 0;
    for piece in [aad, data] {
        for bytes in piece.chunks(16) {
            let mut word = [0; 16];
            word[..bytes.len()].copy_from_slice(bytes);
            sum = multiply(sum ^ u128::from_be_bytes(word), h);
        }
    }
    let lengths = ((aad.len() as u128 * 8) << 64) | (data.len() as u128 * 8);
    multiply(sum ^ lengths, h)
}

pub(crate) fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub(crate) enum Key {
    #[cfg(not(target_os = "none"))]
    Native(Schedule),
    Portable(super::portable::Keys),
}

impl Key {
    pub fn new(key: &Block) -> Self {
        // The kernel does not own SIMD state, even on AES-NI CPUs.
        #[cfg(not(target_os = "none"))]
        if available() {
            return Self::Native(unsafe { expand(key) });
        }
        Self::Portable(super::portable::Keys::expand(key))
    }

    pub(crate) fn encrypt(&self, mut b: Block) -> Block {
        // The constructor checks AES-NI availability before expansion.
        match self {
            #[cfg(not(target_os = "none"))]
            Self::Native(keys) => unsafe { block(keys, &mut b, false) },
            Self::Portable(keys) => keys.encrypt(&mut b),
        }
        b
    }

    #[cfg(not(target_os = "none"))]
    fn tag(&self, nonce: &[u8; 12], aad: &[u8], data: &[u8]) -> Block {
        let mut j = [0; 16];
        j[..12].copy_from_slice(nonce);
        j[15] = 1;
        let h = u128::from_be_bytes(self.encrypt([0; 16]));
        let mut tag = self.encrypt(j);
        xor(&mut tag, &hash(h, aad, data).to_be_bytes());
        tag
    }

    #[cfg(not(target_os = "none"))]
    pub fn record(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        data: &mut [u8],
        tag: &mut Block,
        open: bool,
    ) -> bool {
        if data.len() > 16640 || aad.len() > 16 {
            return false;
        }
        if open && !equal(&self.tag(nonce, aad, data), tag) {
            return false;
        }
        let mut counter = [0; 16];
        counter[..12].copy_from_slice(nonce);
        for (i, chunk) in data.chunks_mut(16).enumerate() {
            counter[12..].copy_from_slice(&(i as u32 + 2).to_be_bytes());
            xor(chunk, &self.encrypt(counter));
        }
        if !open {
            *tag = self.tag(nonce, aad, data);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_block_and_modified_tag() {
        for key in [
            Key::new(&[0; 16]),
            Key::Portable(super::super::portable::Keys::expand(&[0; 16])),
        ] {
            check(key);
        }
    }
    fn check(key: Key) {
        let mut data = [0; 16];
        let mut tag = [0; 16];
        assert!(key.record(&[0; 12], &[], &mut data, &mut tag, false));
        assert_eq!(
            u128::from_be_bytes(data),
            0x0388dace60b6a392f328c2b971b2fe78
        );
        assert_eq!(u128::from_be_bytes(tag), 0xab6e47d42cec13bdf53a67b21257bddf);
        let before = data;
        tag[9] ^= 128;
        assert!(!key.record(&[0; 12], &[], &mut data, &mut tag, true));
        assert_eq!(data, before);
        tag[9] ^= 128;
        assert!(key.record(&[0; 12], &[], &mut data, &mut tag, true));
        assert_eq!(data, [0; 16]);
    }
}
