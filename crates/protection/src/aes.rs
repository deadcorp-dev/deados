//! AES-NI for fixed-size memory blocks and authenticated records.
//! All input and output buffers may be unaligned.
use super::clear;
#[cfg(not(target_os = "none"))]
use super::hmac;
#[cfg(all(target_arch = "x86", not(target_os = "none")))]
use core::arch::x86::*;
#[cfg(all(target_arch = "x86_64", not(target_os = "none")))]
use core::arch::x86_64::*;
type Block = [u8; 16];

pub mod gcm;
mod portable;

#[cfg(not(target_os = "none"))]
pub(crate) struct Schedule([__m128i; 11]);
#[cfg(not(target_os = "none"))]
impl Drop for Schedule {
    fn drop(&mut self) {
        for word in &mut self.0 {
            unsafe { core::ptr::write_volatile(word, core::mem::zeroed()) }
        }
    }
}
#[cfg(not(target_os = "none"))]
pub fn available() -> bool {
    __cpuid(1).ecx & (1 << 25) != 0
}
#[cfg(not(target_os = "none"))]
#[target_feature(enable = "aes,sse2")]
unsafe fn expand(key: &[u8]) -> Schedule {
    let mut keys = Schedule([_mm_setzero_si128(); 11]);
    let mut current = unsafe { _mm_loadu_si128(key.as_ptr().cast()) };
    keys.0[0] = current;
    macro_rules! next {
        ($i:expr,$rc:expr) => {{
            let last = _mm_shuffle_epi32::<255>(_mm_aeskeygenassist_si128::<$rc>(current));
            let x = _mm_xor_si128(current, _mm_slli_si128::<4>(current));
            current = _mm_xor_si128(_mm_xor_si128(x, _mm_slli_si128::<8>(x)), last);
            keys.0[$i] = current;
        }};
    }
    next!(1, 1);
    next!(2, 2);
    next!(3, 4);
    next!(4, 8);
    next!(5, 16);
    next!(6, 32);
    next!(7, 64);
    next!(8, 128);
    next!(9, 27);
    next!(10, 54);
    keys
}
#[cfg(not(target_os = "none"))]
#[target_feature(enable = "aes,sse2")]
unsafe fn block(keys: &Schedule, data: &mut [u8], inverse: bool) {
    let k = &keys.0;
    let mut state = unsafe { _mm_loadu_si128(data.as_ptr().cast()) };
    if inverse {
        state = _mm_xor_si128(state, k[10]);
        for key in k[1..10].iter().rev() {
            state = _mm_aesdec_si128(state, _mm_aesimc_si128(*key))
        }
        state = _mm_aesdeclast_si128(state, k[0])
    } else {
        state = _mm_xor_si128(state, k[0]);
        for key in &k[1..10] {
            state = _mm_aesenc_si128(state, *key)
        }
        state = _mm_aesenclast_si128(state, k[10])
    }
    unsafe { _mm_storeu_si128(data.as_mut_ptr().cast(), state) }
}
/// RFC 3394 section 2.2.2. The caller owns the temporary plaintext
/// buffer. Clear it on failure, including when the integrity check fails.
pub(crate) fn unwrap_key(key: &Block, wrapped: &[u8], out: &mut [u8]) -> bool {
    clear(out);
    if out.len() < 16 || out.len() % 8 != 0 || wrapped.len() != out.len() + 8 {
        return false;
    }
    let schedule = gcm::Key::new(key);
    let mut block_data = [0; 16];
    block_data[..8].copy_from_slice(&wrapped[..8]);
    out.copy_from_slice(&wrapped[8..]);
    let mut t = (out.len() / 8) as u64 * 6;
    for _ in 0..6 {
        for part in out.rchunks_exact_mut(8) {
            for (dst, byte) in block_data.iter_mut().zip(t.to_be_bytes()) {
                *dst ^= byte;
            }
            block_data[8..].copy_from_slice(part);
            match &schedule {
                // Key::new gates this schedule on AES-NI support.
                #[cfg(not(target_os = "none"))]
                gcm::Key::Native(keys) => unsafe { block(keys, &mut block_data, true) },
                gcm::Key::Portable(keys) => keys.decrypt(&mut block_data),
            }
            part.copy_from_slice(&block_data[8..]);
            t -= 1;
        }
    }
    let ok = gcm::equal(&block_data[..8], &[0xa6; 8]);
    clear(&mut block_data);
    if !ok {
        clear(out);
    }
    ok
}

fn xor(data: &mut [u8], mask: &Block) {
    for (b, m) in data.iter_mut().zip(mask) {
        *b ^= m
    }
}

/// XTS-AES-128 for whole blocks, one data unit per memory operation.
/// As for XTS disk sectors, identical input under one tweak is deterministic.
/// The memory API provides no space for an authentication tag.
#[cfg(not(target_os = "none"))]
pub fn memory(key: &[u8; 32], data: &mut [u8], inverse: bool) -> bool {
    if !available() || data.is_empty() || data.len() % 16 != 0 || data.len() > 16 * 1024 * 1024 {
        return false;
    }
    unsafe {
        let keys = expand(&key[..16]);
        let mut tweak = [0u8; 16];
        block(&expand(&key[16..]), &mut tweak, false);
        for b in data.chunks_exact_mut(16) {
            xor(b, &tweak);
            block(&keys, b, inverse);
            xor(b, &tweak);
            let mut carry = 0;
            for x in &mut tweak {
                let next = *x >> 7;
                *x = (*x << 1) | carry;
                carry = next;
            }
            tweak[0] ^= 0x87 & 0u8.wrapping_sub(carry);
        }
        clear(&mut tweak);
    }
    true
}
#[cfg(not(target_os = "none"))]
fn cbc(key: &[u8], iv: &Block, data: &mut [u8], inverse: bool) {
    unsafe {
        let keys = expand(key);
        let mut chain = *iv;
        for b in data.chunks_exact_mut(16) {
            if inverse {
                let ciphertext: Block = (&*b).try_into().unwrap();
                block(&keys, b, true);
                xor(b, &chain);
                chain = ciphertext
            } else {
                xor(b, &chain);
                block(&keys, b, false);
                chain.copy_from_slice(b)
            }
        }
        clear(&mut chain);
    }
}
#[cfg(not(target_os = "none"))]
fn tag(key: &[u8; 32], aad: &[u8], iv: &Block, data: &[u8]) -> Block {
    let bits = (aad.len() as u64 * 8).to_be_bytes();
    hmac(&key[..16], &[aad, iv, data, &bits])[..16]
        .try_into()
        .unwrap()
}
/// RFC 7518 section 5.2.3. The caller supplies exactly the padded capacity
/// and an independent unpredictable IV.
#[cfg(not(target_os = "none"))]
pub fn seal(key: &[u8; 32], aad: &[u8], iv: &Block, data: &mut [u8], used: usize) -> Option<Block> {
    if !available() || data.len() % 16 != 0 {
        return None;
    }
    let pad = data.len().checked_sub(used)?;
    if !(1..=16).contains(&pad) {
        return None;
    }
    data[used..].fill(pad as u8);
    cbc(&key[16..], iv, data, false);
    Some(tag(key, aad, iv, data))
}
#[cfg(not(target_os = "none"))]
pub fn open(key: &[u8; 32], aad: &[u8], iv: &Block, data: &mut [u8], mac: &Block) -> Option<usize> {
    if !available() || data.len() % 16 != 0 || data.is_empty() {
        return None;
    }
    let expected = tag(key, aad, iv, data);
    let mut diff = 0u8;
    for i in 0..16 {
        diff |= unsafe { core::ptr::read_volatile(&expected[i]) } ^ mac[i]
    }
    if diff != 0 {
        return None;
    }
    cbc(&key[16..], iv, data, true);
    let pad = data[data.len() - 1] as usize;
    if !(1..=16).contains(&pad) || !data[data.len() - pad..].iter().all(|&b| b as usize == pad) {
        clear(data);
        return None;
    }
    Some(data.len() - pad)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3394_section_4_1() {
        let kek = core::array::from_fn(|n| n as u8);
        let mut wrapped = [
            0x1f, 0xa6, 0x8b, 0x0a, 0x81, 0x12, 0xb4, 0x47, 0xae, 0xf3, 0x4b, 0xd8, 0xfb, 0x5a,
            0x7b, 0x82, 0x9d, 0x3e, 0x86, 0x23, 0x71, 0xd2, 0xcf, 0xe5,
        ];
        let mut plain = [0; 16];
        assert!(unwrap_key(&kek, &wrapped, &mut plain));
        assert_eq!(plain, core::array::from_fn(|n| n as u8 * 17));
        wrapped[23] ^= 1;
        assert!(!unwrap_key(&kek, &wrapped, &mut plain));
        assert_eq!(plain, [0; 16]);
    }
    #[test]
    fn rfc7518_appendix_b1() {
        if !available() {
            return;
        }
        let key = core::array::from_fn(|i| i as u8);
        let plain = [
            0x41, 0x20, 0x63, 0x69, 0x70, 0x68, 0x65, 0x72, 0x20, 0x73, 0x79, 0x73, 0x74, 0x65,
            0x6d, 0x20, 0x6d, 0x75, 0x73, 0x74, 0x20, 0x6e, 0x6f, 0x74, 0x20, 0x62, 0x65, 0x20,
            0x72, 0x65, 0x71, 0x75, 0x69, 0x72, 0x65, 0x64, 0x20, 0x74, 0x6f, 0x20, 0x62, 0x65,
            0x20, 0x73, 0x65, 0x63, 0x72, 0x65, 0x74, 0x2c, 0x20, 0x61, 0x6e, 0x64, 0x20, 0x69,
            0x74, 0x20, 0x6d, 0x75, 0x73, 0x74, 0x20, 0x62, 0x65, 0x20, 0x61, 0x62, 0x6c, 0x65,
            0x20, 0x74, 0x6f, 0x20, 0x66, 0x61, 0x6c, 0x6c, 0x20, 0x69, 0x6e, 0x74, 0x6f, 0x20,
            0x74, 0x68, 0x65, 0x20, 0x68, 0x61, 0x6e, 0x64, 0x73, 0x20, 0x6f, 0x66, 0x20, 0x74,
            0x68, 0x65, 0x20, 0x65, 0x6e, 0x65, 0x6d, 0x79, 0x20, 0x77, 0x69, 0x74, 0x68, 0x6f,
            0x75, 0x74, 0x20, 0x69, 0x6e, 0x63, 0x6f, 0x6e, 0x76, 0x65, 0x6e, 0x69, 0x65, 0x6e,
            0x63, 0x65,
        ];
        let iv = [
            0x1a, 0xf3, 0x8c, 0x2d, 0xc2, 0xb9, 0x6f, 0xfd, 0xd8, 0x66, 0x94, 0x09, 0x23, 0x41,
            0xbc, 0x04,
        ];
        let aad = [
            0x54, 0x68, 0x65, 0x20, 0x73, 0x65, 0x63, 0x6f, 0x6e, 0x64, 0x20, 0x70, 0x72, 0x69,
            0x6e, 0x63, 0x69, 0x70, 0x6c, 0x65, 0x20, 0x6f, 0x66, 0x20, 0x41, 0x75, 0x67, 0x75,
            0x73, 0x74, 0x65, 0x20, 0x4b, 0x65, 0x72, 0x63, 0x6b, 0x68, 0x6f, 0x66, 0x66, 0x73,
        ];
        let mut data = [0; 144];
        data[..plain.len()].copy_from_slice(&plain);
        let mac = seal(&key, &aad, &iv, &mut data, plain.len()).unwrap();
        assert_eq!(
            mac,
            [
                0x65, 0x2c, 0x3f, 0xa3, 0x6b, 0x0a, 0x7c, 0x5b, 0x32, 0x19, 0xfa, 0xb3, 0xa3, 0x0b,
                0xc1, 0xc4
            ]
        );
        assert_eq!(
            data,
            [
                0xc8, 0x0e, 0xdf, 0xa3, 0x2d, 0xdf, 0x39, 0xd5, 0xef, 0x00, 0xc0, 0xb4, 0x68, 0x83,
                0x42, 0x79, 0xa2, 0xe4, 0x6a, 0x1b, 0x80, 0x49, 0xf7, 0x92, 0xf7, 0x6b, 0xfe, 0x54,
                0xb9, 0x03, 0xa9, 0xc9, 0xa9, 0x4a, 0xc9, 0xb4, 0x7a, 0xd2, 0x65, 0x5c, 0x5f, 0x10,
                0xf9, 0xae, 0xf7, 0x14, 0x27, 0xe2, 0xfc, 0x6f, 0x9b, 0x3f, 0x39, 0x9a, 0x22, 0x14,
                0x89, 0xf1, 0x63, 0x62, 0xc7, 0x03, 0x23, 0x36, 0x09, 0xd4, 0x5a, 0xc6, 0x98, 0x64,
                0xe3, 0x32, 0x1c, 0xf8, 0x29, 0x35, 0xac, 0x40, 0x96, 0xc8, 0x6e, 0x13, 0x33, 0x14,
                0xc5, 0x40, 0x19, 0xe8, 0xca, 0x79, 0x80, 0xdf, 0xa4, 0xb9, 0xcf, 0x1b, 0x38, 0x4c,
                0x48, 0x6f, 0x3a, 0x54, 0xc5, 0x10, 0x78, 0x15, 0x8e, 0xe5, 0xd7, 0x9d, 0xe5, 0x9f,
                0xbd, 0x34, 0xd8, 0x48, 0xb3, 0xd6, 0x95, 0x50, 0xa6, 0x76, 0x46, 0x34, 0x44, 0x27,
                0xad, 0xe5, 0x4b, 0x88, 0x51, 0xff, 0xb5, 0x98, 0xf7, 0xf8, 0x00, 0x74, 0xb9, 0x47,
                0x3c, 0x82, 0xe2, 0xdb
            ]
        );
        let mut altered = data;
        altered[19] ^= 1;
        assert!(open(&key, &aad, &iv, &mut altered, &mac).is_none());
        assert_eq!(open(&key, &aad, &iv, &mut data, &mac), Some(plain.len()));
        assert_eq!(&data[..plain.len()], &plain);
    }
    #[test]
    fn memory_round_trip() {
        if !available() {
            return;
        }
        let key = core::array::from_fn(|i| i as u8);
        let mut data = [42; 64];
        assert!(memory(&key, &mut data, false));
        assert_ne!(&data[..16], &data[16..32]);
        assert!(memory(&key, &mut data, true));
        assert_eq!(data, [42; 64]);
    }
}
