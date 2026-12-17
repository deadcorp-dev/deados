//! Local issuer search. A chain retains its certificate contexts. There is
//! no trust database, so even a valid self-signature has an untrusted root.
use super::*;
use fields::{CertCompareCertificateName as same, CertVerifyTimeValidity as validity};
#[repr(C)]
pub struct Find {
    size: u32,
    usage: *const u8,
    spec: u32,
    acquire: u32,
    count: u32,
    issuers: *const Blob,
    callback: usize,
    arg: usize,
}
#[repr(C)]
struct Element {
    size: u32,
    context: Context,
    errors: u32,
    info: u32,
    revocation: usize,
    issuance: usize,
    usage: usize,
    extended: usize,
}
#[repr(C)]
struct Simple {
    size: u32,
    errors: u32,
    info: u32,
    count: u32,
    elements: *const *const Element,
    list: usize,
    fresh: i32,
    time: u32,
}
#[repr(C)]
pub struct Chain {
    size: u32,
    errors: u32,
    info: u32,
    count: u32,
    chains: *const *const Simple,
    lower_count: u32,
    lower: usize,
    fresh: i32,
    time: u32,
    flags: u32,
    id: [u32; 4],
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<Find>() == if wide { 56 } else { 32 });
    assert!(size_of::<Element>() == if wide { 56 } else { 32 });
    assert!(size_of::<Simple>() == if wide { 40 } else { 32 });
    assert!(size_of::<Chain>() == if wide { 72 } else { 56 });
    assert!(core::mem::offset_of!(Chain, chains) == 16);
};
pub(super) struct Owned {
    public: Chain,
    one: *const Simple,
    simple: Simple,
    elements: Vec<Element>,
    links: Vec<*const Element>,
}
unsafe fn usage(info: &CertInfo, requested: *const u8) -> bool {
    if requested.is_null() {
        return true;
    }
    let Some(mut der) = (unsafe { fields::extension(info, b"2.5.29.37") }) else {
        return true;
    };
    let Some(mut list) = item(&mut der, 0x30) else {
        return false;
    };
    let key = unsafe { core::ffi::CStr::from_ptr(requested.cast()) }.to_bytes_with_nul();
    while !list.is_empty() {
        let Some(id) = item(&mut list, 6).and_then(fields::oid) else {
            return false;
        };
        if id == key || id == b"2.5.29.37.0\0" {
            return true;
        }
    }
    false
}
impl State {
    fn drop_chain(&mut self, chain: *const Chain) -> Result<Context, u32> {
        let i = self
            .chains
            .iter()
            .position(|v| ptr::eq(&v.public, chain))
            .ok_or(87u32)?;
        let owner = self.chains.swap_remove(i);
        let first = owner.elements[0].context;
        for e in &owner.elements {
            self.release(e.context)?
        }
        Ok(first)
    }
    fn chain(&mut self, store: Store, mut i: usize) -> Result<*const Chain, u32> {
        let mut elements = Vec::new();
        let mut links = Vec::new();
        let mut ids = Vec::new();
        self.chains.try_reserve(1).map_err(|_| 8u32)?;
        elements.try_reserve(16).map_err(|_| 8u32)?;
        links.try_reserve(16).map_err(|_| 8u32)?;
        ids.try_reserve(16).map_err(|_| 8u32)?;
        let mut errors = 0;
        loop {
            let e = &self.entries[i];
            let info = &*e._info;
            let root = unsafe { same(1, &info.issuer, &info.subject) } != 0;
            let parent = if root {
                Some(i)
            } else {
                self.entries
                    .iter()
                    .enumerate()
                    .find(|(j, other)| {
                        !other.deleted && !ids.contains(j)
                            && self.position(store, other.context.store).is_some()
                            && unsafe { same(1, &info.issuer, &other._info.subject) } != 0
                    })
                    .map(|(j, _)| j)
            };
            let mut status = u32::from(unsafe { validity(ptr::null(), info) } != 0);
            if let Some(p) = parent {
                if unsafe { signature::verify(&e.bytes, &self.entries[p]._info.public_key) }
                    .is_err()
                {
                    status |= 8
                }
            }
            if root {
                status |= 0x20
            } else if parent.is_none() || ids.len() == 15 {
                status |= 0x10000
            }
            errors |= status;
            if e.refs == u32::MAX {
                return Err(8);
            }
            ids.push(i);
            elements.push(Element {
                size: size_of::<Element>() as u32,
                context: &raw const e.context,
                errors: status,
                info: if root { 8 } else { 0 },
                revocation: 0,
                issuance: 0,
                usage: 0,
                extended: 0,
            });
            if root || status & 0x10000 != 0 {
                break;
            }
            i = parent.unwrap();
        }
        for i in ids {
            self.entries[i].refs += 1
        }
        links.extend(elements.iter().map(ptr::from_ref));
        let mut owned = Box::new(Owned {
            public: Chain {
                size: size_of::<Chain>() as u32,
                errors,
                info: 0,
                count: 1,
                chains: ptr::null(),
                lower_count: 0,
                lower: 0,
                fresh: 0,
                time: 0,
                flags: 0,
                id: [0; 4],
            },
            simple: Simple {
                size: size_of::<Simple>() as u32,
                errors,
                info: 0,
                count: elements.len() as u32,
                elements: ptr::null(),
                list: 0,
                fresh: 0,
                time: 0,
            },
            elements,
            links,
            one: ptr::null(),
        });
        owned.simple.elements = owned.links.as_ptr();
        owned.one = &raw const owned.simple;
        owned.public.chains = &raw const owned.one;
        let result = &raw const owned.public;
        self.chains.push(owned);
        Ok(result)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertFindChainInStore(
    store: Store,
    _encoding: u32,
    flags: u32,
    kind: u32,
    param: *const Find,
    prev: *const Chain,
) -> *const Chain {
    access(ptr::null(), |s| unsafe {
        let previous = if prev.is_null() {
            None
        } else {
            Some(s.drop_chain(prev)?)
        };
        s.check(store)?;
        if kind != 1 || flags & !0x4004 != 0 {
            return Err(50);
        }
        let p = param.as_ref().ok_or(87u32)?;
        if p.size as usize != size_of::<Find>()
            || p.callback != 0
            || p.count > 1024
            || p.count > 0 && p.issuers.is_null()
        {
            return Err(87);
        }
        let mut skip = previous;
        for m in 0..s.sources(store) {
            let h = s.source(store, m);
            for (i, e) in s.entries.iter().enumerate() {
                if e.deleted || e.context.store != h {
                    continue;
                }
                if let Some(last) = skip {
                    if ptr::eq(last, &e.context) {
                        skip = None
                    }
                    continue;
                }
                if flags & 0x4000 == 0
                    && e.cached.is_none_or(|key| p.spec != 0 && p.spec != key.spec)
                {
                    continue;
                }
                if !usage(&e._info, p.usage) {
                    continue;
                }
                if p.count != 0
                    && !(0..p.count as usize)
                        .any(|n| same(1, &e._info.issuer, p.issuers.add(n)) != 0)
                {
                    continue;
                }
                return s.chain(store, i);
            }
        }
        Err(MISSING)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertFreeCertificateChain(chain: *const Chain) {
    if !chain.is_null() {
        access((), |s| s.drop_chain(chain).map(|_| ()))
    }
}

#[repr(C)]
pub struct ChainParameters {
    bytes: u32,
    usage: UsageMatch,
}
#[repr(C)]
struct UsageMatch {
    kind: u32,
    usage: fields::Usage,
}
const _: () = {
    assert!(size_of::<ChainParameters>() == 4 * size_of::<usize>());
    assert!(core::mem::offset_of!(ChainParameters, usage) == size_of::<usize>());
};

// The default engine builds a descriptive local chain only. The existing
// builder reports every root as untrusted. Never discard an unsupported
// usage constraint or claim to have checked revocation.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertGetCertificateChain(
    engine: usize,
    ctx: Context,
    time: *const FileTime,
    store: Store,
    params: *const ChainParameters,
    flags: u32,
    reserved: *const c_void,
    out: *mut *const Chain,
) -> i32 {
    access(0, |s| unsafe {
        if params.is_null() || out.is_null() || !reserved.is_null() {
            return Err(87);
        }
        if engine != 0
            || !time.is_null()
            || flags != 0
            || (*params).bytes as usize != size_of::<ChainParameters>()
            || (*params).usage.usage.count != 0
        {
            return Err(50);
        }
        let index = s.index(ctx)?;
        let source = if store.is_null() {
            s.entries[index].context.store
        } else {
            s.check(store)?;
            store
        };
        let chain = s.chain(source, index)?;
        out.write(chain);
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertCreateCertificateChainEngine(
    _: *const c_void,
    _: *mut usize,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertFreeCertificateChainEngine(engine: usize) {
    if engine != 0 {
        unsafe { SetLastError(6) };
    }
}
