//! Read-only enumeration and duplication over local memory stores.
//! DER decoding builds CERT_INFO views. No trust or chain validation.
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive, SetLastError, digest::*};
use alloc::{boxed::Box, vec::Vec};
use core::{ffi::c_void, ptr, slice};
use deados_bindings::{FileTime, SrwLock, crypt32::*};

const MISSING: u32 = 0x80092004;
type Context = *const CertContext;
type Store = *mut c_void;

struct Entry {
    context: CertContext,
    _info: Box<CertInfo>,
    bytes: Vec<u8>,
    _serial: Vec<u8>,
    sha1: [u8; 32],
    sha256: [u8; 32],
    refs: u32,
}
struct State {
    next: usize,
    stores: Vec<usize>,
    entries: Vec<Box<Entry>>,
}
static mut TABLE: State = State {
    next: 1,
    stores: Vec::new(),
    entries: Vec::new(),
};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
fn access<T>(bad: T, f: impl FnOnce(&mut State) -> Result<T, u32>) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut TABLE));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result.unwrap_or_else(|e| {
            SetLastError(e);
            bad
        })
    }
}
impl State {
    fn check(&self, h: Store) -> Result<(), u32> {
        if self.stores.contains(&(h as usize)) {
            Ok(())
        } else {
            Err(6)
        }
    }
    fn index(&self, ctx: Context) -> Result<usize, u32> {
        self.entries
            .iter()
            .position(|e| ptr::eq(&e.context, ctx) && e.refs != 0)
            .ok_or(87)
    }
    fn release(&mut self, ctx: Context) -> Result<(), u32> {
        if ctx.is_null() {
            return Ok(());
        }
        let i = self.index(ctx)?;
        let e = &mut self.entries[i];
        e.refs -= 1;
        if e.refs == 0 && !self.stores.contains(&(e.context.store as usize)) {
            self.entries.remove(i);
        }
        Ok(())
    }
}
impl Entry {
    fn take(&mut self) -> Result<Context, u32> {
        self.refs = self.refs.checked_add(1).ok_or(8u32)?;
        Ok(&raw const self.context)
    }
    fn property(&self, id: u32) -> Result<&[u8], u32> {
        match id {
            3 => Ok(&self.sha1[..20]),
            107 => Ok(&self.sha256),
            _ => Err(MISSING),
        }
    }
}

// Definite, minimally encoded DER lengths. Every nested field is bounded by
// its parent. The returned pointers below refer to stable, owned allocations.
fn item<'a>(input: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let [t, l, rest @ ..] = *input else {
        return None;
    };
    if *t != tag {
        return None;
    }
    let (len, data) = if *l < 128 {
        (*l as usize, rest)
    } else {
        let n = (*l & 127) as usize;
        if !(1..=4).contains(&n) || *rest.first()? == 0 {
            return None;
        }
        let (prefix, data) = rest.split_at_checked(n)?;
        let len = prefix.iter().fold(0usize, |x, &v| x * 256 + v as usize);
        if len < 128 {
            return None;
        }
        (len, data)
    };
    let (value, next) = data.split_at_checked(len)?;
    *input = next;
    Some(value)
}
fn blob(bytes: &[u8]) -> Blob {
    Blob {
        len: bytes.len() as u32,
        data: if bytes.is_empty() {
            ptr::null_mut()
        } else {
            bytes.as_ptr().cast_mut()
        },
    }
}
fn name(input: &mut &[u8]) -> Option<Blob> {
    let original = *input;
    item(input, 0x30)?;
    Some(blob(&original[..original.len() - input.len()]))
}
fn algorithm(input: &mut &[u8]) -> Option<Algorithm> {
    let mut alg = item(input, 0x30)?;
    let oid: &[u8] = match item(&mut alg, 6)? {
        [42, 134, 72, 134, 247, 13, 1, 1, 1] => b"1.2.840.113549.1.1.1\0",
        [42, 134, 72, 134, 247, 13, 1, 1, 11] => b"1.2.840.113549.1.1.11\0",
        [42, 134, 72, 206, 61, 2, 1] => b"1.2.840.10045.2.1\0",
        [42, 134, 72, 206, 61, 4, 3, 2] => b"1.2.840.10045.4.3.2\0",
        _ => return None,
    };
    Some(Algorithm {
        oid: oid.as_ptr().cast_mut(),
        params: blob(alg),
    })
}
fn time(input: &mut &[u8]) -> Option<FileTime> {
    let tag = *input.first()?;
    let data = item(input, tag)?;
    let n = match (tag, data.len()) {
        (23, 13) => 2,
        (24, 15) => 4,
        _ => return None,
    };
    if data.last() != Some(&b'Z') || !data[..n + 10].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let num = |i: usize| u16::from(data[i] - 48) * 10 + u16::from(data[i + 1] - 48);
    let year = if n == 4 {
        num(0) * 100 + num(2)
    } else if num(0) >= 50 {
        1900 + num(0)
    } else {
        2000 + num(0)
    };
    let ticks = deados_time::encode(&deados_abi::SystemTime {
        year,
        month: num(n),
        day: num(n + 2),
        hour: num(n + 4),
        minute: num(n + 6),
        second: num(n + 8),
        weekday: 0,
        milliseconds: 0,
    })?;
    Some(FileTime {
        low: ticks as u32,
        high: (ticks >> 32) as u32,
    })
}
fn decode(store: Store, mut bytes: Vec<u8>) -> Option<Box<Entry>> {
    let mut input = bytes.as_slice();
    let mut cert = item(&mut input, 0x30)?;
    let mut body = item(&mut cert, 0x30)?;
    let outer_id = item(&mut cert, 0x30)?;
    let sig = item(&mut cert, 3)?;
    if !input.is_empty() || !cert.is_empty() || sig.len() < 2 || sig[0] != 0 {
        return None;
    }
    let version = if body.first() == Some(&0xa0) {
        match item(&mut body, 0xa0)? {
            [2, 1, v @ 0..=2] => u32::from(*v),
            _ => return None,
        }
    } else {
        0
    };
    let mut serial = item(&mut body, 2)?.to_vec();
    if serial.is_empty() || serial.len() > 21 {
        return None;
    }
    serial.reverse();
    // Compare the DER identifiers, including algorithm parameters.
    let mut inner = body;
    if item(&mut inner, 0x30)? != outer_id {
        return None;
    }
    let signature = algorithm(&mut body)?;
    let issuer = name(&mut body)?;
    let mut validity = item(&mut body, 0x30)?;
    let before = time(&mut validity)?;
    let after = time(&mut validity)?;
    let subject = name(&mut body)?;
    let mut spki = item(&mut body, 0x30)?;
    let algorithm = algorithm(&mut spki)?;
    let bits = item(&mut spki, 3)?;
    if !validity.is_empty()
        || !spki.is_empty()
        || bits.len() < 2
        || bits[0] != 0
        || !body.is_empty()
    {
        return None;
    }
    let key = BitBlob {
        len: (bits.len() - 1) as u32,
        data: bits[1..].as_ptr().cast_mut(),
        unused: 0,
    };
    let empty = || BitBlob {
        len: 0,
        data: ptr::null_mut(),
        unused: 0,
    };
    let mut info = Box::new(CertInfo {
        version,
        serial: blob(&serial),
        signature,
        issuer,
        before,
        after,
        subject,
        public_key: PublicKeyInfo { algorithm, key },
        issuer_id: empty(),
        subject_id: empty(),
        count: 0,
        extensions: ptr::null_mut(),
    });
    let context = CertContext {
        encoding: 1,
        encoded: bytes.as_mut_ptr(),
        len: bytes.len() as u32,
        info: &raw mut *info,
        store,
    };
    let hash = |alg| {
        let mut h = Digest::new(alg);
        h.update(&bytes);
        h.finish()
    };
    Some(Box::new(Entry {
        sha1: hash(SHA1),
        sha256: hash(SHA256),
        context,
        _info: info,
        bytes,
        _serial: serial,
        refs: 0,
    }))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertOpenStore(
    provider: *const u8,
    _encoding: u32,
    crypt: usize,
    flags: u32,
    param: *const c_void,
) -> Store {
    access(ptr::null_mut(), |s| {
        let memory = provider as usize == 2
            || (provider as usize > 65535
                && unsafe { core::ffi::CStr::from_ptr(provider.cast()) }
                    .to_bytes()
                    .eq_ignore_ascii_case(b"Memory"));
        if !memory || flags & !0x2000 != 0 || crypt != 0 {
            return Err(50);
        }
        if !param.is_null() {
            return Err(87);
        }
        s.stores.try_reserve(1).map_err(|_| 8u32)?;
        let id = s.next;
        s.next = id.checked_add(1).ok_or(8u32)?;
        s.stores.push(id);
        Ok(id as Store)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertCloseStore(store: Store, flags: u32) -> i32 {
    access(0, |s| {
        if store.is_null() {
            return Ok(1);
        }
        if flags & !3 != 0 {
            return Err(87);
        }
        s.check(store)?;
        s.stores.retain(|&id| id != store as usize);
        s.entries
            .retain(|e| e.context.store != store || (flags & 1 == 0 && e.refs != 0));
        if flags & 2 != 0 && s.entries.iter().any(|e| e.context.store == store) {
            return Err(0x8009200f);
        }
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertAddEncodedCertificateToStore(
    store: Store,
    encoding: u32,
    bytes: *const u8,
    len: u32,
    disposition: u32,
    out: *mut Context,
) -> i32 {
    access(0, |s| {
        s.check(store)?;
        if encoding & 65535 != 1 || bytes.is_null() || len == 0 || len > 1048576 {
            return Err(87);
        }
        if !matches!(disposition, 1 | 4) {
            return Err(50);
        }
        let data = unsafe { slice::from_raw_parts(bytes, len as usize) };
        if disposition == 1
            && s.entries
                .iter()
                .any(|e| e.context.store == store && e.bytes == data)
        {
            return Err(0x80092005);
        }
        s.entries.try_reserve(1).map_err(|_| 8u32)?;
        let mut entry = decode(store, data.to_vec()).ok_or(0x8009310bu32)?;
        if !out.is_null() {
            unsafe { *out = entry.take()? }
        }
        s.entries.push(entry);
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertDuplicateCertificateContext(ctx: Context) -> Context {
    access(ptr::null(), |s| {
        if ctx.is_null() {
            return Ok(ptr::null());
        }
        let i = s.index(ctx)?;
        s.entries[i].take()
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertFreeCertificateContext(ctx: Context) -> i32 {
    access(0, |s| {
        s.release(ctx)?;
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertEnumCertificatesInStore(store: Store, prev: Context) -> Context {
    unsafe { CertFindCertificateInStore(store, 1, 0, 0, ptr::null(), prev) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertFindCertificateInStore(
    store: Store,
    _encoding: u32,
    flags: u32,
    kind: u32,
    param: *const c_void,
    prev: Context,
) -> Context {
    access(ptr::null(), |s| {
        let start = if prev.is_null() {
            0
        } else {
            let i = s.index(prev)?;
            let valid = s.entries[i].context.store == store;
            s.release(prev)?;
            if !valid {
                return Err(87);
            }
            i + 1
        };
        s.check(store)?;
        if flags != 0 {
            return Err(50);
        }
        let search = match kind {
            0 => None,
            0x10000 | 0x160000 => {
                if param.is_null() {
                    return Err(87);
                }
                let b = unsafe { &*param.cast::<Blob>() };
                let (id, n) = if kind == 0x10000 { (3, 20) } else { (107, 32) };
                if b.data.is_null() || b.len != n {
                    return Err(MISSING);
                }
                Some((id, unsafe { slice::from_raw_parts(b.data, n as usize) }))
            }
            _ => return Err(50),
        };
        for e in s.entries.iter_mut().skip(start) {
            if e.context.store == store
                && search.is_none_or(|(id, hash)| e.property(id) == Ok(hash))
            {
                return e.take();
            }
        }
        Err(MISSING)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertGetCertificateContextProperty(
    ctx: Context,
    id: u32,
    data: *mut c_void,
    len: *mut u32,
) -> i32 {
    access(0, |s| {
        if len.is_null() {
            return Err(87);
        }
        let bytes = s.entries[s.index(ctx)?].property(id)?;
        unsafe {
            let short = !data.is_null() && (*len as usize) < bytes.len();
            *len = bytes.len() as u32;
            if short {
                return Err(234);
            }
            if !data.is_null() {
                ptr::copy_nonoverlapping(bytes.as_ptr(), data.cast(), bytes.len())
            }
        }
        Ok(1)
    })
}
