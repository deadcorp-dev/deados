//! Shared hashing and data protection primitives.
#![no_std]
// Bare-metal builds use the portable cipher on every architecture.
#[cfg(any(target_arch = "x86_64", target_arch = "x86", target_os = "none"))]
pub mod aes;
pub mod digest;
pub mod drbg;
#[cfg(all(
    any(target_arch = "x86_64", target_arch = "x86"),
    not(target_os = "none")
))]
pub mod tls;
#[cfg(any(target_arch = "x86_64", target_arch = "x86", target_os = "none"))]
pub mod wpa2;

use digest::{Digest, SHA256};

/// RFC 2104, with a SHA-256 compression block of 64 bytes.
pub fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut pad = [0u8; 64];
    if key.len() > 64 {
        let mut d = Digest::new(SHA256);
        d.update(key);
        pad[..32].copy_from_slice(&d.finish())
    } else {
        pad[..key.len()].copy_from_slice(key)
    }
    for b in &mut pad {
        *b ^= 0x36
    }
    let mut inner = Digest::new(SHA256);
    inner.update(&pad);
    for part in parts {
        inner.update(part)
    }
    for b in &mut pad {
        *b ^= 0x36 ^ 0x5c
    }
    let mut outer = Digest::new(SHA256);
    outer.update(&pad);
    outer.update(&inner.finish());
    clear(&mut pad);
    outer.finish()
}
pub fn clear(bytes: &mut [u8]) {
    for b in bytes {
        unsafe { core::ptr::write_volatile(b, 0) }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rfc4231_case_one() {
        assert_eq!(
            super::hmac(&[0x0b; 20], &[b"Hi ", b"There"]),
            [
                0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b,
                0xf1, 0x2b, 0x88, 0x1d, 0xc2, 0x00, 0xc9, 0x83, 0x3d, 0xa7, 0x26, 0xe9, 0x37, 0x6c,
                0x2e, 0x32, 0xcf, 0xf7
            ]
        );
    }
}
