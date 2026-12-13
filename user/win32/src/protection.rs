//! Boot-scoped data and memory protection. The record format is private
//! to DeadOS and carries a random salt, IV, ciphertext and authentication tag.
use crate::{LocalAlloc, LocalFree, SetLastError, ntdll, random};
use core::{ffi::c_void, slice};
use deados_bindings::crypt32::Blob;
use deados_protection::{aes, clear, hmac};

const INVALID: u32 = 87;
const MALFORMED: u32 = 13;
const MAX: usize = 16 * 1024 * 1024;
const HEADER: usize = 24;

struct Key([u8; 32]);
impl Drop for Key {
    fn drop(&mut self) {
        clear(&mut self.0)
    }
}
fn derive(domain: u32, salt: &[u8; 16]) -> Result<Key, u32> {
    if !aes::available() {
        return Err(50);
    }
    let mut key = Key([0; 32]);
    let status = unsafe {
        ntdll::invoke(
            deados_abi::PROTECTION_KEY_SERVICE,
            domain as u64,
            salt.as_ptr() as u64,
            key.0.as_mut_ptr() as u64,
            0,
            0,
            0,
        )
    };
    if status != 0 {
        return Err(crate::files::status_error(status));
    }
    Ok(key)
}
fn report(result: Result<(), u32>) -> i32 {
    match result {
        Ok(()) => 1,
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
unsafe fn memory(buffer: *mut u8, len: u32, scope: u32, inverse: bool) -> Result<(), u32> {
    if buffer.is_null() || scope > 2 || len == 0 || len % 16 != 0 || len as usize > MAX {
        return Err(INVALID);
    }
    let key = derive(scope, &[0; 16])?;
    if !aes::memory(
        &key.0,
        unsafe { slice::from_raw_parts_mut(buffer, len as usize) },
        inverse,
    ) {
        return Err(50);
    }
    Ok(())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptProtectMemory(buffer: *mut u8, len: u32, scope: u32) -> i32 {
    report(unsafe { memory(buffer, len, scope, false) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptUnprotectMemory(buffer: *mut u8, len: u32, scope: u32) -> i32 {
    report(unsafe { memory(buffer, len, scope, true) })
}

struct Output {
    p: *mut u8,
    len: usize,
}
impl Output {
    fn new(len: usize) -> Result<Self, u32> {
        let p = unsafe { LocalAlloc(0x40, len.max(1)) } as *mut u8;
        if p.is_null() {
            return Err(8);
        }
        Ok(Self { p, len })
    }
    fn bytes(&mut self) -> &mut [u8] {
        unsafe { slice::from_raw_parts_mut(self.p, self.len) }
    }
    fn take(self) -> *mut u8 {
        let p = self.p;
        core::mem::forget(self);
        p
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        clear(self.bytes());
        unsafe { LocalFree(self.p as usize) };
    }
}
unsafe fn read<'a>(blob: *const Blob) -> Result<&'a [u8], u32> {
    let Some(b) = (unsafe { blob.as_ref() }) else {
        return Err(INVALID);
    };
    if b.len == 0 {
        return Ok(&[]);
    }
    if b.data.is_null() || b.len as usize > MAX + 65536 + 64 {
        return Err(INVALID);
    }
    Ok(unsafe { slice::from_raw_parts(b.data, b.len as usize) })
}
unsafe fn record_key(domain: u32, salt: &[u8; 16], entropy: *const Blob) -> Result<Key, u32> {
    let secret = derive(domain, salt)?;
    let extra = if entropy.is_null() {
        &[][..]
    } else {
        unsafe { read(entropy)? }
    };
    Ok(Key(hmac(&secret.0, &[b"DeadOS A128CBC-HS256", extra])))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptProtectData(
    input: *const Blob,
    description: *const u16,
    entropy: *const Blob,
    reserved: *mut c_void,
    prompt: *const c_void,
    flags: u32,
    out: *mut Blob,
) -> i32 {
    report((|| unsafe {
        if out.is_null() || !reserved.is_null() || !prompt.is_null() || flags & !5 != 0 {
            return Err(INVALID);
        }
        let data = read(input)?;
        if data.len() > MAX {
            return Err(INVALID);
        }
        let desc = if description.is_null() {
            &[][..]
        } else {
            crate::process::units(description, 32767).ok_or(INVALID)?
        };
        let prefix = 4 + desc.len() * 2;
        let size = prefix + data.len();
        let padded = (size / 16 + 1) * 16;
        let mut salt = [0u8; 16];
        let mut iv = [0u8; 16];
        if !random::fill(&mut salt) || !random::fill(&mut iv) {
            return Err(31);
        }
        let domain = if flags & 4 != 0 { 4 } else { 3 };
        let key = record_key(domain, &salt, entropy)?;
        let len = HEADER + 16 + padded + 16;
        let mut output = Output::new(len)?;
        let (header, tail) = output.bytes().split_at_mut(HEADER);
        header[..7].copy_from_slice(b"DOSDP01");
        header[7] = domain as u8;
        header[8..].copy_from_slice(&salt);
        tail[..16].copy_from_slice(&iv);
        let (cipher, tag) = tail[16..].split_at_mut(padded);
        cipher[..4].copy_from_slice(&(desc.len() as u32).to_le_bytes());
        for (pair, ch) in cipher[4..prefix].chunks_exact_mut(2).zip(desc) {
            pair.copy_from_slice(&ch.to_le_bytes())
        }
        cipher[prefix..size].copy_from_slice(data);
        tag.copy_from_slice(&aes::seal(&key.0, header, &iv, cipher, size).ok_or(50u32)?);
        out.write(Blob {
            len: len as u32,
            data: output.take(),
        });
        Ok(())
    })())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptUnprotectData(
    input: *const Blob,
    description: *mut *mut u16,
    entropy: *const Blob,
    reserved: *mut c_void,
    prompt: *const c_void,
    flags: u32,
    out: *mut Blob,
) -> i32 {
    report((|| unsafe {
        if out.is_null() || !reserved.is_null() || !prompt.is_null() || flags & !1 != 0 {
            return Err(INVALID);
        }
        let data = read(input)?;
        if data.len() < HEADER + 48 || !data.starts_with(b"DOSDP01") || !matches!(data[7], 3 | 4) {
            return Err(MALFORMED);
        }
        let (header, tail) = data.split_at(HEADER);
        let key = record_key(header[7] as u32, header[8..].try_into().unwrap(), entropy)?;
        let iv = tail[..16].try_into().unwrap();
        let (cipher, mac) = tail[16..].split_at(tail.len() - 32);
        let mut temp = Output::new(cipher.len())?;
        let plain = temp.bytes();
        plain.copy_from_slice(cipher);
        let len = aes::open(&key.0, header, iv, plain, mac.try_into().unwrap()).ok_or(MALFORMED)?;
        if len < 4 {
            return Err(MALFORMED);
        }
        let units = u32::from_le_bytes(plain[..4].try_into().unwrap()) as usize;
        if units > 32767 || 4 + 2 * units > len {
            return Err(MALFORMED);
        }
        let start = 4 + 2 * units;
        let mut result = Output::new(len - start)?;
        result.bytes().copy_from_slice(&plain[start..len]);
        if !description.is_null() {
            let mut text = Output::new(2 * (units + 1))?;
            text.bytes()[..units * 2].copy_from_slice(&plain[4..start]);
            description.write(text.take().cast())
        }
        out.write(Blob {
            len: (len - start) as u32,
            data: result.take(),
        });
        Ok(())
    })())
}
