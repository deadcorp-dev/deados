//! Verification contexts do not have a persisted keyset or a signing key.
//! Session keys and hashes remain live until their own destroy calls.
use super::{failure, random};
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive, digest::*};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr, slice};
use deados_bindings::SrwLock;

const BAD_FLAGS: u32 = 0x80090009;
const BAD_TYPE: u32 = 0x8009000a;
const BAD_ALG: u32 = 0x80090008;
const BAD_STATE: u32 = 0x8009000c;
const PROVIDERS: [(u32, &[u8]); 2] = [
    (1, b"Microsoft Strong Cryptographic Provider\0"),
    (
        24,
        b"Microsoft Enhanced RSA and AES Cryptographic Provider\0",
    ),
];

enum Object {
    Provider(u32),
    Hash(Digest),
    Key(alloc::boxed::Box<Session>),
    Source(Vec<u16>),
}
struct Objects {
    next: usize,
    entries: Vec<(usize, Object)>,
}
impl Objects {
    fn add(&mut self, object: Object) -> Result<usize, u32> {
        self.entries.try_reserve(1).map_err(|_| 8u32)?;
        let id = self.next;
        self.next = id.checked_add(1).ok_or(8u32)?;
        self.entries.push((id, object));
        Ok(id)
    }
    fn get(&mut self, id: usize) -> Result<&mut Object, u32> {
        self.entries
            .iter_mut()
            .find(|e| e.0 == id)
            .map(|e| &mut e.1)
            .ok_or(87)
    }
    fn provider(&mut self, id: usize) -> Result<u32, u32> {
        match self.get(id)? {
            Object::Provider(kind) => Ok(*kind),
            _ => Err(87),
        }
    }
    fn hash(&mut self, id: usize) -> Result<&mut Digest, u32> {
        match self.get(id)? {
            Object::Hash(h) => Ok(h),
            _ => Err(87),
        }
    }
}
static mut TABLE: Objects = Objects {
    next: 1,
    entries: Vec::new(),
};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
fn access(f: impl FnOnce(&mut Objects) -> Result<(), u32>) -> i32 {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let r = f(&mut *(&raw mut TABLE));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        match r {
            Ok(()) => 1,
            Err(e) => failure(e),
        }
    }
}
fn remove(id: usize, kind: fn(&Object) -> bool) -> i32 {
    access(|t| {
        let i = t
            .entries
            .iter()
            .position(|(k, o)| *k == id && kind(o))
            .ok_or(87u32)?;
        t.entries.swap_remove(i);
        Ok(())
    })
}
unsafe fn copy(data: *mut u8, len: *mut u32, bytes: &[u8]) -> Result<(), u32> {
    if len.is_null() {
        return Err(87);
    }
    unsafe {
        let cap = if data.is_null() { 0 } else { *len };
        *len = bytes.len() as u32;
        if !data.is_null() {
            if cap < *len {
                return Err(234);
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        }
    }
    Ok(())
}
unsafe fn matches_name<T: Copy + Into<u32>>(name: *const T, kind: u32) -> bool {
    name.is_null()
        || PROVIDERS.iter().any(|&(k, n)| {
            k == kind
                && n.iter().enumerate().all(|(i, &b)| {
                    let c: u32 = unsafe { *name.add(i) }.into();
                    c < 128 && (c as u8).eq_ignore_ascii_case(&b)
                })
        })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptAcquireContextW(
    result: *mut usize,
    container: *const u16,
    provider: *const u16,
    kind: u32,
    flags: u32,
) -> i32 {
    unsafe {
        acquire(
            result,
            !container.is_null() || !matches_name(provider, kind),
            kind,
            flags,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptAcquireContextA(
    result: *mut usize,
    container: *const u8,
    provider: *const u8,
    kind: u32,
    flags: u32,
) -> i32 {
    unsafe {
        acquire(
            result,
            !container.is_null() || !matches_name(provider, kind),
            kind,
            flags,
        )
    }
}
unsafe fn acquire(result: *mut usize, named: bool, kind: u32, flags: u32) -> i32 {
    if result.is_null() {
        return failure(87);
    }
    if !matches!(kind, 1 | 24) {
        return failure(0x80090014);
    }
    if flags & !0x40 != 0xf0000000 {
        return failure(BAD_FLAGS);
    }
    if named {
        return failure(50);
    }
    access(|t| {
        unsafe { *result = t.add(Object::Provider(kind))? };
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptReleaseContext(provider: usize, flags: u32) -> i32 {
    if flags != 0 {
        return failure(BAD_FLAGS);
    }
    remove(provider, |o| matches!(o, Object::Provider(_)))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptGenRandom(provider: usize, size: u32, bytes: *mut u8) -> i32 {
    if bytes.is_null() {
        return failure(87);
    }
    if access(|t| t.provider(provider).map(|_| ())) == 0 {
        return 0;
    }
    if !unsafe { random::generate(bytes, size) } {
        return failure(0x80090020);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptEnumProvidersW(
    index: u32,
    reserved: *mut u32,
    flags: u32,
    kind: *mut u32,
    name: *mut u16,
    size: *mut u32,
) -> i32 {
    if !reserved.is_null() || kind.is_null() || size.is_null() {
        return failure(87);
    }
    if flags != 0 {
        return failure(BAD_FLAGS);
    }
    let Some(&(k, n)) = PROVIDERS.get(index as usize) else {
        return failure(259);
    };
    unsafe {
        *kind = k;
        let need = n.len() as u32 * 2;
        let short = !name.is_null() && *size < need;
        *size = need;
        if short {
            return failure(234);
        }
        if !name.is_null() {
            for (i, &b) in n.iter().enumerate() {
                name.add(i).write(b as u16)
            }
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptGetProvParam(
    provider: usize,
    param: u32,
    data: *mut u8,
    len: *mut u32,
    flags: u32,
) -> i32 {
    access(|t| {
        let kind = t.provider(provider)?;
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        let name = PROVIDERS[usize::from(kind == 24)].1;
        unsafe {
            match param {
                4 => copy(data, len, name),
                16 => copy(data, len, &kind.to_le_bytes()),
                _ => Err(BAD_TYPE),
            }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptGetUserKey(provider: usize, spec: u32, key: *mut usize) -> i32 {
    access(|t| {
        t.provider(provider)?;
        if key.is_null() {
            return Err(87);
        }
        if !matches!(spec, 1 | 2) {
            return Err(0x80090003);
        }
        Err(0x8009000d) // NTE_NO_KEY
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptCreateHash(
    provider: usize,
    algorithm: u32,
    key: usize,
    flags: u32,
    out: *mut usize,
) -> i32 {
    access(|t| {
        let kind = t.provider(provider)?;
        if out.is_null() {
            return Err(87);
        }
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if key != 0 {
            return Err(0x80090003);
        }
        if algorithm != SHA1 && !(kind == 24 && algorithm == SHA256) {
            return Err(BAD_ALG);
        }
        unsafe { *out = t.add(Object::Hash(Digest::new(algorithm)))? }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptHashData(
    hash: usize,
    bytes: *const u8,
    len: u32,
    flags: u32,
) -> i32 {
    access(|t| {
        let h = t.hash(hash)?;
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if h.result.is_some() {
            return Err(BAD_STATE);
        }
        if len != 0 {
            if bytes.is_null() || len as usize > isize::MAX as usize {
                return Err(87);
            }
            h.update(unsafe { slice::from_raw_parts(bytes, len as usize) })
        }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptGetHashParam(
    hash: usize,
    param: u32,
    data: *mut u8,
    len: *mut u32,
    flags: u32,
) -> i32 {
    access(|t| {
        let h = t.hash(hash)?;
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        unsafe {
            match param {
                1 => copy(data, len, &h.algorithm.to_le_bytes()),
                2 => {
                    let bytes = if data.is_null() { [0; 32] } else { h.finish() };
                    copy(data, len, &bytes[..h.size()])
                }
                4 => copy(data, len, &(h.size() as u32).to_le_bytes()),
                _ => Err(BAD_TYPE),
            }
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptSetHashParam(
    hash: usize,
    param: u32,
    data: *const u8,
    flags: u32,
) -> i32 {
    access(|t| {
        let h = t.hash(hash)?;
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if param != 2 {
            return Err(BAD_TYPE);
        }
        if data.is_null() {
            return Err(87);
        }
        let mut bytes = [0; 32];
        unsafe { ptr::copy_nonoverlapping(data, bytes.as_mut_ptr(), h.size()) }
        h.result = Some(bytes);
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptSignHashW(
    hash: usize,
    spec: u32,
    description: *const u16,
    flags: u32,
    _signature: *mut u8,
    size: *mut u32,
) -> i32 {
    access(|t| {
        t.hash(hash)?;
        if !description.is_null() || size.is_null() {
            return Err(87);
        }
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if !matches!(spec, 1 | 2) {
            return Err(0x80090003);
        }
        Err(0x80090016) // NTE_BAD_KEYSET for a verification-only context
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptDestroyHash(hash: usize) -> i32 {
    remove(hash, |o| matches!(o, Object::Hash(_)))
}

// Legacy CALG_RC4 PLAINTEXTKEYBLOB interop only. Keep the stream position
// across partial operations and restore the initial state on the final block.
struct Session {
    blob: [u8; 28],
    len: usize,
    exportable: bool,
    s: [u8; 256],
    i: u8,
    j: u8,
}
impl Session {
    fn reset(&mut self) {
        self.i = 0;
        self.j = 0;
        for (i, x) in self.s.iter_mut().enumerate() {
            *x = i as u8
        }
        let mut j = 0u8;
        for i in 0..256 {
            j = j
                .wrapping_add(self.s[i])
                .wrapping_add(self.blob[12 + i % (self.len - 12)]);
            self.s.swap(i, j as usize);
        }
    }
    fn transform(&mut self, b: &mut [u8]) {
        for x in b {
            self.i = self.i.wrapping_add(1);
            let i = self.i as usize;
            self.j = self.j.wrapping_add(self.s[i]);
            let j = self.j as usize;
            self.s.swap(i, j);
            *x ^= self.s[self.s[i].wrapping_add(self.s[j]) as usize];
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        for b in self.blob.iter_mut().chain(&mut self.s) {
            unsafe { ptr::write_volatile(b, 0) }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptImportKey(
    provider: usize,
    bytes: *const u8,
    len: u32,
    public: usize,
    flags: u32,
    out: *mut usize,
) -> i32 {
    access(|t| {
        t.provider(provider)?;
        if out.is_null() || bytes.is_null() {
            return Err(87);
        }
        if flags & !1 != 0 {
            return Err(BAD_FLAGS);
        }
        if public != 0 || !(17..=28).contains(&len) {
            return Err(0x80090005);
        }
        let b = unsafe { slice::from_raw_parts(bytes, len as usize) };
        if b[..8] != [8, 2, 0, 0, 1, 0x68, 0, 0] {
            return Err(BAD_ALG);
        }
        if b[8..12] != (len - 12).to_le_bytes() {
            return Err(0x80090005);
        }
        let mut k = alloc::boxed::Box::new(Session {
            blob: [0; 28],
            len: b.len(),
            exportable: flags == 1,
            s: [0; 256],
            i: 0,
            j: 0,
        });
        k.blob[..b.len()].copy_from_slice(b);
        k.reset();
        unsafe { *out = t.add(Object::Key(k))? }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptExportKey(
    key: usize,
    export: usize,
    kind: u32,
    flags: u32,
    data: *mut u8,
    len: *mut u32,
) -> i32 {
    access(|t| {
        let Object::Key(k) = t.get(key)? else {
            return Err(87);
        };
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if export != 0 || kind != 8 {
            return Err(BAD_TYPE);
        }
        if !k.exportable {
            return Err(0x8009000b);
        }
        unsafe { copy(data, len, &k.blob[..k.len]) }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptDecrypt(
    key: usize,
    hash: usize,
    last: i32,
    flags: u32,
    data: *mut u8,
    len: *mut u32,
) -> i32 {
    access(|t| {
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if data.is_null() || len.is_null() || unsafe { *len } as usize > isize::MAX as usize {
            return Err(87);
        }
        if hash != 0 && t.hash(hash)?.result.is_some() {
            return Err(BAD_STATE);
        }
        let Object::Key(k) = t.get(key)? else {
            return Err(87);
        };
        let bytes = unsafe { slice::from_raw_parts_mut(data, *len as usize) };
        k.transform(bytes);
        if last != 0 {
            k.reset()
        }
        if hash != 0 {
            t.hash(hash)?.update(bytes)
        }
        Ok(())
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptDestroyKey(key: usize) -> i32 {
    remove(key, |o| matches!(o, Object::Key(_)))
}

unsafe fn append(s: &mut Vec<u16>, text: *const u16) -> Result<(), u32> {
    if text.is_null() {
        return Err(87);
    }
    for i in 0..=deados_abi::DEBUG_STRING_UNITS {
        let unit = unsafe { *text.add(i) };
        if unit == 0 {
            return Ok(());
        }
        if s.len() >= deados_abi::DEBUG_STRING_UNITS {
            return Err(1503);
        }
        s.push(unit);
    }
    Err(87)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterEventSourceW(
    server: *const u16,
    name: *const u16,
) -> *mut c_void {
    let mut id = 0;
    access(|t| {
        if !server.is_null() {
            return Err(50);
        }
        let mut source = Vec::new();
        unsafe {
            append(&mut source, name)?;
        }
        if source.is_empty() {
            return Err(87);
        }
        id = t.add(Object::Source(source))?;
        Ok(())
    });
    id as *mut c_void
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeregisterEventSource(source: *mut c_void) -> i32 {
    remove(source as usize, |o| matches!(o, Object::Source(_)))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReportEventW(
    source: *mut c_void,
    kind: u16,
    category: u16,
    id: u32,
    sid: *mut c_void,
    count: u16,
    size: u32,
    strings: *const *const u16,
    _data: *mut c_void,
) -> i32 {
    access(|t| {
        let Object::Source(name) = t.get(source as usize)? else {
            return Err(6);
        };
        if !sid.is_null() || size != 0 {
            return Err(50);
        }
        if count != 0 && strings.is_null() {
            return Err(87);
        }
        let mut line = name.clone();
        line.extend(alloc::format!(" type={kind} category={category} event={id}").encode_utf16());
        for i in 0..count as usize {
            if line.len() >= deados_abi::DEBUG_STRING_UNITS {
                return Err(1503);
            }
            line.push(32);
            unsafe { append(&mut line, *strings.add(i))? }
        }
        if line.len() > deados_abi::DEBUG_STRING_UNITS {
            return Err(1503);
        }
        let status = unsafe {
            crate::ntdll::invoke(
                deados_abi::DEBUG_STRING_SERVICE,
                line.as_ptr() as u64,
                line.len() as u64,
                2,
                0,
                0,
                0,
            )
        };
        if status < 0 {
            return Err(crate::files::status_error(status));
        }
        Ok(())
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptEncrypt(
    key: usize,
    hash: usize,
    last: i32,
    flags: u32,
    data: *mut u8,
    len: *mut u32,
    capacity: u32,
) -> i32 {
    access(|t| {
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if len.is_null() {
            return Err(87);
        }
        let n = unsafe { *len } as usize;
        if n > isize::MAX as usize {
            return Err(87);
        }
        if hash != 0 && t.hash(hash)?.result.is_some() {
            return Err(BAD_STATE);
        }
        if !matches!(t.get(key)?, Object::Key(_)) {
            return Err(87);
        }
        // RC4 has no padding. A size query must not advance the stream or hash.
        if data.is_null() {
            return Ok(());
        }
        if n > capacity as usize {
            return Err(234);
        }
        let bytes = unsafe { slice::from_raw_parts_mut(data, n) };
        if hash != 0 {
            t.hash(hash)?.update(bytes)
        }
        let Object::Key(k) = t.get(key)? else {
            return Err(87);
        };
        k.transform(bytes);
        if last != 0 {
            k.reset()
        }
        Ok(())
    })
}

// Use the same plaintext session-key representation and RNG as CryptImportKey
// and CryptGenRandom. The temporary blob is wiped even on failure.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptGenKey(
    provider: usize,
    algorithm: u32,
    flags: u32,
    out: *mut usize,
) -> i32 {
    if out.is_null() {
        return failure(87);
    }
    if algorithm != 0x6801 {
        return failure(BAD_ALG);
    }
    if flags & 0xfffe != 0 {
        return failure(BAD_FLAGS);
    }
    let bits = match flags >> 16 {
        0 => 128,
        b if (40..=128).contains(&b) && b % 8 == 0 => b,
        _ => return failure(BAD_FLAGS),
    };
    let mut blob = [0u8; 28];
    blob[..8].copy_from_slice(&[8, 2, 0, 0, 1, 0x68, 0, 0]);
    blob[8..12].copy_from_slice(&(bits / 8).to_le_bytes());
    let status = unsafe {
        if CryptGenRandom(provider, bits / 8, blob.as_mut_ptr().add(12)) == 0 {
            0
        } else {
            CryptImportKey(provider, blob.as_ptr(), 12 + bits / 8, 0, flags & 1, out)
        }
    };
    for b in &mut blob {
        unsafe { ptr::write_volatile(b, 0) }
    }
    status
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptGetKeyParam(
    key: usize,
    param: u32,
    data: *mut u8,
    len: *mut u32,
    flags: u32,
) -> i32 {
    access(|t| {
        let Object::Key(k) = t.get(key)? else {
            return Err(87);
        };
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        let value = match param {
            7 => 0x6801u32,
            8 => 0,
            9 => (k.len as u32 - 12) * 8,
            _ => return Err(BAD_TYPE),
        };
        unsafe { copy(data, len, &value.to_le_bytes()) }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptSetKeyParam(
    key: usize,
    _param: u32,
    data: *const u8,
    flags: u32,
) -> i32 {
    access(|t| {
        let Object::Key(_) = t.get(key)? else {
            return Err(87);
        };
        if flags != 0 {
            return Err(BAD_FLAGS);
        }
        if data.is_null() {
            return Err(87);
        }
        Err(BAD_TYPE)
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterEventSourceA(
    server: *const u8,
    name: *const u8,
) -> *mut c_void {
    unsafe {
        if !server.is_null() {
            crate::SetLastError(50);
            return core::ptr::null_mut();
        }
        let name = match crate::ansi::wide(name) {
            Ok(v) => v,
            Err(e) => {
                crate::SetLastError(e);
                return core::ptr::null_mut();
            }
        };
        RegisterEventSourceW(core::ptr::null(), crate::ansi::optional(&name))
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReportEventA(
    source: *mut c_void,
    kind: u16,
    category: u16,
    id: u32,
    sid: *mut c_void,
    count: u16,
    size: u32,
    strings: *const *const u8,
    data: *mut c_void,
) -> i32 {
    unsafe {
        if count != 0 && strings.is_null() {
            crate::SetLastError(87);
            return 0;
        }
        if !sid.is_null() || size != 0 {
            crate::SetLastError(50);
            return 0;
        }
        let mut wide = Vec::new();
        let mut pointers = Vec::new();
        let mut units = 0;
        for i in 0..count as usize {
            let s = match crate::ansi::wide(strings.add(i).read()) {
                Ok(v) => v,
                Err(e) => {
                    crate::SetLastError(e);
                    return 0;
                }
            };
            units += s.len().max(1);
            if units > deados_abi::DEBUG_STRING_UNITS {
                crate::SetLastError(1503);
                return 0;
            }
            if wide.try_reserve(1).is_err() || pointers.try_reserve(1).is_err() {
                crate::SetLastError(8);
                return 0;
            }
            pointers.push(crate::ansi::optional(&s));
            wide.push(s);
        }
        ReportEventW(
            source,
            kind,
            category,
            id,
            sid,
            count,
            size,
            pointers.as_ptr(),
            data,
        )
    }
}
