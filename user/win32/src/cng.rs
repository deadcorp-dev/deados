//! CNG streaming hashes use the same SHA implementation as CryptoAPI.
//! Each hash owns its digest independently of the algorithm handle.
use crate::{
    AcquireSRWLockExclusive, ReleaseSRWLockExclusive,
    digest::{Digest, SHA1, SHA256},
};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr, slice};
use deados_bindings::SrwLock;
const INVALID: u32 = 0xc000000d;
const HANDLE: u32 = 0xc0000008;
const UNSUPPORTED: u32 = 0xc00000bb;
const SMALL: u32 = 0xc0000023;
const MEMORY: u32 = 0xc0000017;
enum Kind {
    Algorithm(u32),
    Hash(Digest),
}
struct Table {
    next: usize,
    entries: Vec<(usize, Kind)>,
}
impl Table {
    fn add(&mut self, object: Kind) -> Result<usize, u32> {
        self.entries.try_reserve(1).map_err(|_| MEMORY)?;
        let id = self.next;
        self.next = id.checked_add(1).ok_or(MEMORY)?;
        self.entries.push((id, object));
        Ok(id)
    }
    fn find(&mut self, h: usize) -> Result<&mut Kind, u32> {
        self.entries
            .iter_mut()
            .find(|e| e.0 == h)
            .map(|e| &mut e.1)
            .ok_or(HANDLE)
    }
    fn remove(&mut self, h: usize, hash: bool) -> Result<(), u32> {
        let index = self
            .entries
            .iter()
            .position(|(id, obj)| *id == h && matches!(obj, Kind::Hash(_)) == hash)
            .ok_or(HANDLE)?;
        self.entries.swap_remove(index);
        Ok(())
    }
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
static mut OBJECTS: Table = Table {
    next: 0x240000,
    entries: Vec::new(),
};
fn access(f: impl FnOnce(&mut Table) -> Result<(), u32>) -> u32 {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut OBJECTS));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result.err().unwrap_or(0)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptOpenAlgorithmProvider(
    out: *mut usize,
    name: *const u16,
    implementation: *const u16,
    flags: u32,
) -> u32 {
    if out.is_null() || name.is_null() {
        return INVALID;
    }
    unsafe { out.write(0) }
    if !implementation.is_null() || flags != 0 {
        return UNSUPPORTED;
    }
    let Some(text) = (unsafe { crate::process::units(name, 128) }) else {
        return INVALID;
    };
    let id = if text.iter().copied().eq("SHA256".encode_utf16()) {
        SHA256
    } else if text.iter().copied().eq("SHA1".encode_utf16()) {
        SHA1
    } else {
        return UNSUPPORTED;
    };
    access(|t| {
        unsafe { out.write(t.add(Kind::Algorithm(id))?) };
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptCloseAlgorithmProvider(h: usize, flags: u32) -> u32 {
    if flags != 0 {
        return INVALID;
    }
    access(|t| t.remove(h, false))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptGetProperty(
    h: usize,
    property: *const u16,
    data: *mut u8,
    len: u32,
    written: *mut u32,
    flags: u32,
) -> u32 {
    if property.is_null() || written.is_null() || flags != 0 {
        return INVALID;
    }
    let Some(name) = (unsafe { crate::process::units(property, 128) }) else {
        return INVALID;
    };
    access(|t| {
        let obj = t.find(h)?;
        let size = if name.iter().copied().eq("HashDigestLength".encode_utf16()) {
            match obj {
                Kind::Algorithm(id) => Digest::new(*id).size(),
                Kind::Hash(hash) => hash.size(),
            }
        } else if matches!(obj, Kind::Algorithm(_))
            && name.iter().copied().eq("ObjectLength".encode_utf16())
        {
            size_of::<Digest>()
        } else {
            return Err(UNSUPPORTED);
        };
        unsafe { written.write(4) }
        if !data.is_null() {
            if len < 4 {
                return Err(SMALL);
            }
            unsafe { data.cast::<u32>().write_unaligned(size as u32) }
        }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptCreateHash(
    h: usize,
    out: *mut usize,
    object: *mut u8,
    len: u32,
    secret: *const u8,
    key_len: u32,
    flags: u32,
) -> u32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(0) }
    if !secret.is_null() || key_len != 0 || flags != 0 {
        return UNSUPPORTED;
    }
    if object.is_null() && len != 0 {
        return INVALID;
    }
    if !object.is_null() && (len as usize) < size_of::<Digest>() {
        return SMALL;
    }
    access(|t| {
        let Kind::Algorithm(id) = *t.find(h)? else {
            return Err(HANDLE);
        };
        let id = t.add(Kind::Hash(Digest::new(id)))?;
        unsafe { out.write(id) }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptHashData(
    h: usize,
    bytes: *const u8,
    len: u32,
    flags: u32,
) -> u32 {
    if flags != 0 || len as usize > isize::MAX as usize || (len != 0 && bytes.is_null()) {
        return INVALID;
    }
    access(|t| {
        let Kind::Hash(hash) = t.find(h)? else {
            return Err(HANDLE);
        };
        if hash.result.is_some() {
            return Err(INVALID);
        }
        if len != 0 {
            hash.update(unsafe { slice::from_raw_parts(bytes, len as usize) })
        }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptFinishHash(
    h: usize,
    out: *mut u8,
    len: u32,
    flags: u32,
) -> u32 {
    if flags != 0 || out.is_null() {
        return INVALID;
    }
    access(|t| {
        let Kind::Hash(hash) = t.find(h)? else {
            return Err(HANDLE);
        };
        if hash.result.is_some() || len as usize != hash.size() {
            return Err(INVALID);
        }
        unsafe { ptr::copy_nonoverlapping(hash.finish().as_ptr(), out, len as usize) }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptDestroyHash(h: usize) -> u32 {
    access(|t| t.remove(h, true))
}
// No public-key provider is installed. Never produce a key or accept a signature.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptGenerateKeyPair(
    _: usize,
    _: *mut usize,
    _: u32,
    _: u32,
) -> u32 {
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptImportKeyPair(
    _: usize,
    _: usize,
    _: *const u16,
    _: *mut usize,
    _: *const u8,
    _: u32,
    _: u32,
) -> u32 {
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptExportKey(
    _: usize,
    _: usize,
    _: *const u16,
    _: *mut u8,
    _: u32,
    _: *mut u32,
    _: u32,
) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptFinalizeKeyPair(_: usize, _: u32) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptDestroyKey(_: usize) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptSignHash(
    _: usize,
    _: *const c_void,
    _: *const u8,
    _: u32,
    _: *mut u8,
    _: u32,
    _: *mut u32,
    _: u32,
) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptVerifySignature(
    _: usize,
    _: *const c_void,
    _: *const u8,
    _: u32,
    _: *const u8,
    _: u32,
    _: u32,
) -> u32 {
    HANDLE
}

// No cipher or key-agreement object can be created by this hash-only
// provider. Do not copy data, publish lengths or produce derived material.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptSetProperty(
    h: usize,
    _: *const u16,
    _: *const u8,
    _: u32,
    _: u32,
) -> u32 {
    access(|table| {
        table.find(h)?;
        Err(UNSUPPORTED)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptImportKey(
    _: usize,
    _: usize,
    _: *const u16,
    _: *mut usize,
    _: *mut u8,
    _: u32,
    _: *const u8,
    _: u32,
    _: u32,
) -> u32 {
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptEncrypt(
    _: usize,
    _: *const u8,
    _: u32,
    _: *const c_void,
    _: *mut u8,
    _: u32,
    _: *mut u8,
    _: u32,
    _: *mut u32,
    _: u32,
) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptDecrypt(
    _: usize,
    _: *const u8,
    _: u32,
    _: *const c_void,
    _: *mut u8,
    _: u32,
    _: *mut u8,
    _: u32,
    _: *mut u32,
    _: u32,
) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptSecretAgreement(
    _: usize,
    _: usize,
    _: *mut usize,
    _: u32,
) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptDeriveKey(
    _: usize,
    _: *const u16,
    _: *const c_void,
    _: *mut u8,
    _: u32,
    _: *mut u32,
    _: u32,
) -> u32 {
    HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptDestroySecret(_: usize) -> u32 {
    HANDLE
}
