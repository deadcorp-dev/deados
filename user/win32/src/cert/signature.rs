//! Public RSA verification only. RFC 8017 sections 5.2.2, 8.2.2 and 9.2.
//! Arithmetic is variable time and must never be used on private exponents.
use super::*;

const ALGORITHM: u32 = 0x80090008;
const SIGNATURE: u32 = 0x80090006;
const BAD_DER: u32 = 0x8009310b;
const RSA: &[u8] = b"1.2.840.113549.1.1.1";
const SHA256_RSA: &[u8] = b"1.2.840.113549.1.1.11";
const DIGEST_INFO: &[u8] = &[
    0x30, 0x31, 0x30, 0x0d, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1, 5, 0, 4, 0x20,
];

fn integer<'a>(der: &mut &'a [u8]) -> Option<&'a [u8]> {
    let value = item(der, 2)?;
    match value {
        [0, a, ..] if *a >= 128 => Some(&value[1..]),
        [1..=127, ..] => Some(value),
        _ => None,
    }
}
fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .rchunks(4)
        .map(|p| p.iter().fold(0u32, |v, b| (v << 8) | u32::from(*b)))
        .collect()
}
// Each operand is below n. Reducing the sum therefore takes at most one subtraction.
fn add(out: &mut [u32], other: Option<&[u32]>, n: &[u32]) {
    let mut carry = 0u64;
    for (i, d) in out.iter_mut().enumerate() {
        let sum = u64::from(*d) + u64::from(other.map_or(*d, |v| v[i])) + carry;
        *d = sum as u32;
        carry = sum >> 32;
    }
    if carry != 0 || out.iter().rev().cmp(n.iter().rev()).is_ge() {
        let mut borrow = 0i64;
        for (d, b) in out.iter_mut().zip(n) {
            let diff = i64::from(*d) - i64::from(*b) - borrow;
            *d = diff as u32;
            borrow = i64::from(diff < 0);
        }
    }
}
fn product(a: &[u32], b: &[u32], n: &[u32]) -> Vec<u32> {
    let mut result = alloc::vec![0u32;n.len()];
    for &word in b.iter().rev() {
        for bit in (0..32).rev() {
            add(&mut result, None, n);
            if word & (1 << bit) != 0 {
                add(&mut result, Some(a), n)
            }
        }
    }
    result
}
fn check(n: &[u8], exponent: u32, signature: &[u8], data: &[u8]) -> bool {
    if !(128..=512).contains(&n.len())
        || signature.len() != n.len()
        || signature >= n
        || n[n.len() - 1] & 1 == 0
        || exponent < 3
        || exponent & 1 == 0
    {
        return false;
    }
    let modulus = words(n);
    let base = words(signature);
    let mut result = base.clone();
    for bit in (0..31 - exponent.leading_zeros()).rev() {
        result = product(&result, &result, &modulus);
        if exponent & (1 << bit) != 0 {
            result = product(&result, &base, &modulus)
        }
    }
    let mut hash = Digest::new(SHA256);
    hash.update(data);
    let digest = hash.finish();
    let mut expected = alloc::vec![0xff;n.len()];
    expected[0] = 0;
    expected[1] = 1;
    let start = n.len() - 32 - DIGEST_INFO.len();
    expected[start - 1] = 0;
    expected[start..start + DIGEST_INFO.len()].copy_from_slice(DIGEST_INFO);
    expected[n.len() - 32..].copy_from_slice(&digest);
    result == words(&expected)
}
unsafe fn matches(a: &Algorithm, oid: &[u8]) -> bool {
    !a.oid.is_null()
        && unsafe { core::ffi::CStr::from_ptr(a.oid.cast()) }.to_bytes() == oid
        && (a.params.len == 0
            || a.params.len == 2
                && !a.params.data.is_null()
                && unsafe { slice::from_raw_parts(a.params.data, 2) } == [5, 0])
}
pub(super) unsafe fn verify(encoded: &[u8], key: &PublicKeyInfo) -> Result<(), u32> {
    if !unsafe { matches(&key.algorithm, RSA) } || key.key.unused != 0 {
        return Err(ALGORITHM);
    }
    if key.key.data.is_null() || key.key.len > 1024 {
        return Err(BAD_DER);
    }
    let mut input = unsafe { slice::from_raw_parts(key.key.data, key.key.len as usize) };
    let mut rsa = item(&mut input, 0x30).ok_or(BAD_DER)?;
    let n = integer(&mut rsa).ok_or(BAD_DER)?;
    let e = integer(&mut rsa).ok_or(BAD_DER)?;
    if e.len() > 4 || !rsa.is_empty() || !input.is_empty() {
        return Err(BAD_DER);
    }
    let exponent = e.iter().fold(0u32, |v, b| (v << 8) | u32::from(*b));
    let mut input = encoded;
    let mut cert = item(&mut input, 0x30).ok_or(BAD_DER)?;
    let full = cert;
    item(&mut cert, 0x30).ok_or(BAD_DER)?;
    let data = &full[..full.len() - cert.len()];
    let algorithm = algorithm(&mut cert).ok_or(ALGORITHM)?;
    if !unsafe { matches(&algorithm, SHA256_RSA) } {
        return Err(ALGORITHM);
    }
    let signature = item(&mut cert, 3).ok_or(BAD_DER)?;
    if !input.is_empty() || !cert.is_empty() || signature.first() != Some(&0) {
        return Err(BAD_DER);
    }
    if check(n, exponent, &signature[1..], data) {
        Ok(())
    } else {
        Err(SIGNATURE)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptVerifyCertificateSignatureEx(
    provider: usize,
    encoding: u32,
    subject_type: u32,
    subject: *const c_void,
    issuer_type: u32,
    issuer: *const c_void,
    flags: u32,
    extra: *mut c_void,
) -> i32 {
    let result = (|| unsafe {
        if provider != 0 || encoding & 65535 != 1 || flags != 0 || !extra.is_null() {
            return Err(50);
        }
        if issuer.is_null() || subject.is_null() {
            return Err(87);
        }
        let key = match issuer_type {
            1 => &*issuer.cast::<PublicKeyInfo>(),
            2 => &(*(*issuer.cast::<CertContext>()).info).public_key,
            _ => return Err(50),
        };
        let (p, len) = match subject_type {
            1 => {
                let b = &*subject.cast::<Blob>();
                (b.data, b.len)
            }
            2 => {
                let c = &*subject.cast::<CertContext>();
                (c.encoded, c.len)
            }
            _ => return Err(50),
        };
        if p.is_null() || len > 1048576 {
            return Err(87);
        }
        verify(slice::from_raw_parts(p, len as usize), key)
    })();
    match result {
        Ok(()) => 1,
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
