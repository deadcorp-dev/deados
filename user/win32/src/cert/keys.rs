//! Borrowed CERT_KEY_CONTEXT properties. No key is inferred from a public
//! certificate or generated in response to an acquisition request.
use super::*;
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Key {
    size: u32,
    provider: usize,
    pub(super) spec: u32,
}
const _: () = {
    assert!(size_of::<Key>() == 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(Key, spec) == 2 * size_of::<usize>());
};
pub(super) unsafe fn get(key: Key, out: *mut c_void, len: *mut u32) -> Result<i32, u32> {
    unsafe {
        let short = !out.is_null() && len.read() < key.size;
        len.write(key.size);
        if short {
            return Err(234);
        }
        if !out.is_null() {
            out.cast::<Key>().write_unaligned(key)
        }
    }
    Ok(1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CertSetCertificateContextProperty(
    ctx: Context,
    id: u32,
    flags: u32,
    data: *const c_void,
) -> i32 {
    access(0, |s| {
        if id != 5 || flags & !0xc0000001 != 0 {
            return Err(50);
        }
        let i = s.index(ctx)?;
        if data.is_null() {
            s.entries[i].cached = None;
            return Ok(1);
        }
        // The caller must explicitly retain ownership of the provider.
        if flags & 1 == 0 {
            return Err(50);
        }
        let key = unsafe { data.cast::<Key>().read_unaligned() };
        if key.size as usize != size_of::<Key>()
            || key.provider == 0
            || !matches!(key.spec, 1 | 2 | u32::MAX)
        {
            return Err(87);
        }
        s.entries[i].cached = Some(key);
        Ok(1)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptAcquireCertificatePrivateKey(
    ctx: Context,
    flags: u32,
    params: *mut c_void,
    out: *mut usize,
    spec: *mut u32,
    free: *mut i32,
) -> i32 {
    access(0, |s| {
        if out.is_null() || !params.is_null() {
            return Err(87);
        }
        if flags & !0x7004f != 0 {
            return Err(50);
        }
        let entry = &s.entries[s.index(ctx)?];
        let key = entry.cached.ok_or(0x8009200bu32)?;
        if flags & 1 == 0 {
            return Err(50);
        }
        if key.spec == u32::MAX && flags & 0x70000 == 0
            || key.spec != u32::MAX && flags & 0x40000 != 0
        {
            return Err(0x8009200b);
        }
        unsafe {
            out.write(key.provider);
            if !spec.is_null() {
                spec.write(key.spec)
            }
            if !free.is_null() {
                free.write(0)
            }
        }
        Ok(1)
    })
}
