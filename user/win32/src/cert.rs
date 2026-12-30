//! Enumeration and duplication over local certificate stores.
//! DER decoding builds CERT_INFO views. No trust or chain validation.
mod chain;
mod conversion;
mod message;
mod fields;
mod stores;
mod signature;
mod keys;
mod oid;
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
    _extensions: fields::Extensions,
    sha1: [u8; 32],
    sha256: [u8; 32],
    refs: u32,
    deleted: bool,
    cached: Option<keys::Key>,
}
struct State {
    next: usize,
    sets: Vec<oid::Set>,
    addresses: Vec<usize>,
    stores: Vec<stores::Record>,
    entries: Vec<Box<Entry>>,
    chains: Vec<Box<chain::Owned>>,
    messages: Vec<(usize, message::Message)>,
}
static mut TABLE: State = State {
    next: 1,
    sets: Vec::new(),
    addresses: Vec::new(),
    stores: Vec::new(),
    entries: Vec::new(),
    chains: Vec::new(),
    messages: Vec::new(),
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
        if self
            .stores
            .iter()
            .any(|e| e.id == h as usize && e.handles != 0)
        {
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
        if e.refs == 0
            && (e.deleted || !self.stores.iter().any(|v| v.id == e.context.store as usize))
        {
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
        [42, 134, 72, 134, 247, 13, 1, 1, 12] => b"1.2.840.113549.1.1.12\0",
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
        || (!body.is_empty() && version != 2)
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
    let mut extensions = fields::decode(body)?;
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
        count: extensions.records.len() as u32,
        extensions: if extensions.records.is_empty() {
            ptr::null_mut()
        } else {
            extensions.records.as_mut_ptr().cast()
        },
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
        _extensions: extensions,
        refs: 0,
        deleted: false,
        cached: None,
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
        let matches = |id, label: &[u8]| {
            provider as usize == id
                || (provider as usize > 65535
                    && unsafe { core::ffi::CStr::from_ptr(provider.cast()) }
                        .to_bytes()
                        .eq_ignore_ascii_case(label))
        };
        if crypt != 0 {
            return Err(50);
        }
        if matches(10, b"System") && flags & !0x2000 == 0x10000 {
            return unsafe { s.system(param.cast()) };
        }
        let collection = matches(11, b"Collection");
        if (!collection && !matches(2, b"Memory")) || flags & !0x2000 != 0 {
            return Err(50);
        }
        if !param.is_null() {
            return Err(87);
        }
        s.open(collection, Vec::new())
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
        s.close(store, flags)?;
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
        let store = s.destination(store)?;
        if encoding & 65535 != 1 || bytes.is_null() || len == 0 || len > 1048576 {
            return Err(87);
        }
        if !matches!(disposition, 1 | 2 | 4) {
            return Err(50);
        }
        let data = unsafe { slice::from_raw_parts(bytes, len as usize) };
        if disposition != 4
            && let Some(e) = s
                .entries
                .iter_mut()
                .find(|e| !e.deleted && e.context.store == store && e.bytes == data)
        {
            if disposition == 1 {
                return Err(0x80092005);
            }
            if !out.is_null() {
                unsafe { *out = e.take()? }
            }
            return Ok(1);
        }
        s.entries.try_reserve(1).map_err(|_| 8u32)?;
        let mut entry = decode(store, data.to_vec()).ok_or(0x8009310bu32)?;
        if !out.is_null() {
            unsafe { *out = entry.take()? }
        }
        s.entries.push(entry);
        s.notify(store);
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
        let (first, start) = if prev.is_null() {
            (0, 0)
        } else {
            let i = s.index(prev)?;
            let source = s.entries[i].context.store;
            let position = s.position(store, source);
            let old_len = s.entries.len();
            s.release(prev)?;
            (position.ok_or(87u32)?, i + usize::from(s.entries.len() == old_len))
        };
        s.check(store)?;
        if flags != 0 {
            return Err(50);
        }
        // CERT_FIND_SUBJECT_CERT uses only the issuer and serial in CERT_INFO.
        let subject = if kind == 0xb0000 {
            if param.is_null() {
                return Err(87);
            }
            let p = param.cast::<CertInfo>();
            let issuer = unsafe { &(*p).issuer };
            let serial = unsafe { &(*p).serial };
            if issuer.data.is_null() || serial.data.is_null() || !(1..=21).contains(&serial.len) {
                return Err(87);
            }
            Some((issuer, unsafe { slice::from_raw_parts(serial.data, serial.len as usize) }))
        } else {
            None
        };
        let search = match kind {
            0 | 0xb0000 => None,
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
        for member in first..s.sources(store) {
            let source = s.source(store, member);
            let skip = if member == first { start } else { 0 };
            for e in s.entries.iter_mut().skip(skip) {
                if !e.deleted && e.context.store == source
                    && subject.is_none_or(|(issuer, serial)| {
                        e._serial == serial
                            && unsafe { fields::CertCompareCertificateName(1, issuer, &e._info.issuer) } != 0
                    })
                    && search.is_none_or(|(id, hash)| e.property(id) == Ok(hash))
                {
                    return e.take();
                }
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
        let entry = &s.entries[s.index(ctx)?];
        if id == 5 {
            return unsafe { keys::get(entry.cached.ok_or(MISSING)?, data, len) };
        }
        let bytes = entry.property(id)?;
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptBinaryToStringA(
    _: *const u8,
    _: u32,
    _: u32,
    _: *mut u8,
    _: *mut u32,
) -> i32 {
    unsafe { crate::SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptStringToBinaryA(
    _: *const u8,
    _: u32,
    _: u32,
    _: *mut u8,
    _: *mut u32,
    _: *mut u32,
    _: *mut u32,
) -> i32 {
    unsafe { crate::SetLastError(50) };
    0
}

// Generic object decoding and password-protected key import are outside
// the local certificate profile. Do not expose partial decoded data.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptDecodeObjectEx(
    _: u32, _: *const u8, _: *const u8, _: u32, _: u32, _: *const c_void,
    _: *mut c_void, _: *mut u32,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PFXImportCertStore(_: *const Blob, _: *const u16, _: u32) -> Store {
    unsafe { SetLastError(50) };
    ptr::null_mut()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertVerifyRevocation(
    _encoding: u32,
    _kind: u32,
    count: u32,
    contexts: *const *const c_void,
    _flags: u32,
    _params: *const c_void,
    status: *mut c_void,
) -> i32 {
    // CRYPT_E_NO_REVOCATION_DLL. Never imply that a certificate was checked.
    let error = if count == 0 || contexts.is_null() || status.is_null() {
        87
    } else {
        0x80092011
    };
    unsafe { SetLastError(error) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertDeleteCertificateFromStore(ctx: Context) -> i32 {
    access(0, |s| {
        if ctx.is_null() {
            return Ok(1);
        }
        let i = s.index(ctx)?;
        let store = s.entries[i].context.store;
        if !s.entries[i].deleted && !store.is_null() {
            s.entries[i].deleted = true;
            s.notify(store);
        }
        s.release(ctx)?;
        Ok(1)
    })
}

// Signed CTLs and asymmetric CryptoAPI imports have no provider yet.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertCreateCTLContext(
    _encoding: u32,
    _encoded: *const u8,
    _size: u32,
) -> *const c_void {
    unsafe { SetLastError(50) }
    ptr::null()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertFreeCTLContext(ctx: *const c_void) -> i32 {
    if ctx.is_null() {
        return 1;
    }
    unsafe { SetLastError(87) }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptImportPublicKeyInfo(
    _provider: usize,
    _encoding: u32,
    _info: *const c_void,
    _key: *mut usize,
) -> i32 {
    unsafe { SetLastError(0x80090008) }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptUIDlgCertMgr(_info: *const c_void) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptUIDlgViewCertificateW(
    _info: *const c_void,
    _changed: *mut i32,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptHashCertificate2(
    algorithm: *const u16,
    flags: u32,
    reserved: *mut c_void,
    data: *const u8,
    len: u32,
    output: *mut u8,
    size: *mut u32,
) -> i32 {
    if size.is_null() || !reserved.is_null() || (len != 0 && data.is_null()) {
        unsafe { SetLastError(87) };
        return 0;
    }
    if flags != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some(name) = (unsafe { crate::process::units(algorithm, 128) }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    let matches = |s: &[u8]| {
        name.len() == s.len() && name.iter().zip(s).all(|(&unit, byte)| {
            u8::try_from(unit).is_ok_and(|b| b.eq_ignore_ascii_case(byte))
        })
    };
    let (kind, needed) = if matches(b"SHA1") {
        (SHA1, 20)
    } else if matches(b"SHA256") {
        (SHA256, 32)
    } else {
        unsafe {
            size.write(0);
            SetLastError(0xc0000225);
        }
        return 0;
    };
    let short = !output.is_null() && unsafe { size.read() } < needed;
    unsafe { size.write(needed) };
    if output.is_null() {
        return 1;
    }
    if short {
        unsafe { SetLastError(234) };
        return 0;
    }
    let mut digest = Digest::new(kind);
    if len != 0 {
        digest.update(unsafe { slice::from_raw_parts(data, len as usize) });
    }
    unsafe { ptr::copy_nonoverlapping(digest.finish().as_ptr(), output, needed as usize) };
    1
}

// The local DER reader has no ASN.1 encoder or certificate issuing provider.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptEncodeObjectEx(
    _: u32, _: *const u8, _: *const c_void, _: u32, _: *const c_void,
    _: *mut c_void, _: *mut u32,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertStrToNameA(
    _: u32, _: *const u8, _: u32, _: *mut c_void, _: *mut u8, _: *mut u32,
    _: *mut *const u8,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertCreateSelfSignCertificate(
    _: usize, _: *const Blob, _: u32, _: *const c_void, _: *const Algorithm,
    _: *const c_void, _: *const c_void, _: *const c_void,
) -> Context {
    unsafe { SetLastError(50) };
    ptr::null()
}
