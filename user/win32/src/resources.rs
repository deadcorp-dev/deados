//! Resource APIs over module-owned, checked mapped PE ranges.
//! Contracts: Microsoft PE format, FindResourceExW, LoadResource and LoadStringW.
use crate::{GetModuleHandleW, Handle, SetLastError, modules};
use core::{ffi::c_void, ptr};
use deados_pe::resources::{Error, Name, Resources, string_entry};
mod mui;
pub(crate) use mui::collect_stale;

fn error(value: Error) -> u32 {
    match value {
        Error::Malformed => 1812,
        Error::TypeNotFound => 1813,
        Error::NameNotFound => 1814,
        Error::LanguageNotFound => 1815,
    }
}
unsafe fn module(instance: Handle) -> Result<Handle, u32> {
    let value = if instance == 0 {
        unsafe { GetModuleHandleW(ptr::null()) }
    } else {
        instance
    };
    if value == 0 { Err(6) } else { Ok(value) }
}
unsafe fn name<'a>(pointer: *const u16) -> Result<Name<'a>, u32> {
    if pointer as usize <= 65535 {
        return Ok(Name::Id(pointer as u32));
    }
    let text = unsafe { crate::process::units(pointer, 32767) }.ok_or(87u32)?;
    if text.first() == Some(&35) {
        let mut id = 0u32;
        if text.len() == 1 {
            return Err(87);
        }
        for &unit in &text[1..] {
            if !(48..=57).contains(&unit) {
                return Err(87);
            }
            id = id
                .checked_mul(10)
                .and_then(|n| n.checked_add(u32::from(unit - 48)))
                .filter(|n| *n <= 65535)
                .ok_or(87u32)?;
        }
        Ok(Name::Id(id))
    } else {
        Ok(Name::Uppercase(text))
    }
}
unsafe fn tree(
    instance: Handle,
) -> Result<Resources<'static, impl Fn(u32, usize) -> Option<&'static [u8]>>, u32> {
    let directory = modules::directory(instance, 2)?.ok_or(1812u32)?;
    Resources::new(directory, move |rva, bytes| unsafe {
        modules::mapped_bytes(instance, rva, bytes)
    })
    .map_err(error)
}
unsafe fn find(
    instance: Handle,
    kind: *const u16,
    resource: *const u16,
    language: u16,
) -> Result<Handle, u32> {
    let instance = unsafe { module(instance) }?;
    let kind = unsafe { name(kind) }?;
    let resource = unsafe { name(resource) }?;
    let instance = unsafe { mui::owner(instance, kind, language) }?;
    let resources = unsafe { tree(instance) }?;
    // Native oracle: an explicit language can fall back to its primary and a
    // language-neutral resource. Only a neutral request uses the session's
    // English UI fallback and, finally, an arbitrary available language.
    let requested = [language, language & 0x3ff, 0];
    let languages: &[u16] = if language == 0 {
        &[0, 0x409, 9]
    } else {
        &requested
    };
    let found = resources
        .find(kind, resource, languages, language == 0)
        .map_err(error)?;
    Ok(instance + found.entry_rva as usize)
}
/// The data of a numbered resource in a mapped module, in the neutral
/// request's language order. Leaves the thread's last error unchanged.
pub(crate) unsafe fn bytes(instance: Handle, kind: u32, resource: u32) -> Option<&'static [u8]> {
    let resources = unsafe { tree(instance) }.ok()?;
    let found = resources
        .find(Name::Id(kind), Name::Id(resource), &[0, 0x409, 9], true)
        .ok()?;
    unsafe { modules::mapped_bytes(instance, found.data_rva, found.bytes as usize) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindResourceExW(
    instance: Handle,
    kind: *const u16,
    resource: *const u16,
    language: u16,
) -> Handle {
    match unsafe { find(instance, kind, resource, language) } {
        Ok(result) => result,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindResourceW(
    instance: Handle,
    resource: *const u16,
    kind: *const u16,
) -> Handle {
    unsafe { FindResourceExW(instance, kind, resource, 0) }
}
unsafe fn information(
    instance: Handle,
    resource: Handle,
) -> Result<(Handle, deados_pe::resources::Resource), u32> {
    let instance = unsafe { module(instance) }?;
    for owner in [Some(instance), unsafe { mui::existing(instance) }]
        .into_iter()
        .flatten()
    {
        if let Some(rva) = resource
            .checked_sub(owner)
            .and_then(|n| u32::try_from(n).ok())
        {
            if let Ok(found) = unsafe { tree(owner) }?.entry(rva) {
                return Ok((owner, found));
            }
        }
    }
    Err(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadResource(instance: Handle, resource: Handle) -> Handle {
    match unsafe { information(instance, resource) } {
        Ok((instance, found)) => {
            unsafe { modules::mapped_bytes(instance, found.data_rva, found.bytes as usize) }
                .map_or_else(
                    || {
                        unsafe { SetLastError(1812) };
                        0
                    },
                    |data| data.as_ptr() as usize,
                )
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SizeofResource(instance: Handle, resource: Handle) -> u32 {
    match unsafe { information(instance, resource) } {
        Ok((_, found)) => found.bytes,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LockResource(resource: Handle) -> *const c_void {
    resource as *const c_void
}
/// Obsolete since 32-bit Windows: resource data lives as long as its
/// module. FreeResource returns FALSE and leaves the last error unchanged.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeResource(_resource: Handle) -> i32 {
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadStringW(
    instance: Handle,
    id: u32,
    buffer: *mut u16,
    count: i32,
) -> i32 {
    if buffer.is_null() || count < 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if count > 0 {
        unsafe { buffer.write(0) };
    }
    let result = (|| -> Result<i32, u32> {
        let instance = unsafe { module(instance) }?;
        let instance = unsafe { mui::owner(instance, Name::Id(6), 0) }?;
        let resources = unsafe { tree(instance) }?;
        let block = resources
            .find(Name::Id(6), Name::Id((id >> 4) + 1), &[0, 0x409, 9], true)
            .map_err(error)?;
        let data = resources.data(block).map_err(error)?;
        let text = string_entry(data, (id & 15) as usize).map_err(error)?;
        if text.as_ptr() as usize & 1 != 0 {
            return Err(1812);
        }
        if count == 0 {
            unsafe {
                buffer
                    .cast::<*const u16>()
                    .write_unaligned(text.as_ptr().cast())
            };
            return Ok((text.len() / 2) as i32);
        }
        let copied = (text.len() / 2).min(count as usize - 1);
        for i in 0..copied {
            unsafe {
                buffer
                    .add(i)
                    .write(u16::from_le_bytes([text[i * 2], text[i * 2 + 1]]))
            };
        }
        unsafe { buffer.add(copied).write(0) };
        Ok(copied as i32)
    })();
    match result {
        Ok(count) => count,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumResourceNamesW(
    instance: Handle,
    kind: *const u16,
    callback: Option<unsafe extern "system" fn(Handle, *const u16, *mut u16, isize) -> i32>,
    parameter: isize,
) -> i32 {
    let result = (|| {
        let callback = callback.ok_or(87u32)?;
        let instance = unsafe { module(instance) }?;
        let tree = unsafe { tree(instance) }?;
        let ty = unsafe { name(kind) }?;
        let mut storage = alloc::vec::Vec::new();
        let mut stopped = 15106; // ERROR_RESOURCE_ENUM_USER_STOP
        let completed = tree.names(ty, |value| {
            let resource = match value {
                deados_pe::resources::ResourceName::Id(id) => usize::from(id) as *mut u16,
                deados_pe::resources::ResourceName::Utf16Le(bytes) => {
                    storage.clear();
                    if storage.try_reserve(bytes.len() / 2 + 1).is_err() {
                        stopped = 8;
                        return false;
                    }
                    storage.extend(bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0],p[1]])));
                    storage.push(0);
                    storage.as_mut_ptr()
                }
            };
            unsafe { callback(instance, kind, resource, parameter) != 0 }
        }).map_err(error)?;
        completed.then_some(()).ok_or(stopped)
    })();
    match result {
        Ok(()) => 1,
        Err(e) => { unsafe { SetLastError(e) }; 0 }
    }
}

fn enum_result(r: Result<bool, u32>) -> i32 {
    let e = match r {
        Ok(true) => return 1,
        Ok(false) => 15106,
        Err(e) => e,
    };
    unsafe { SetLastError(e) };
    0
}
unsafe fn resource_ansi(p: *const u8) -> Result<alloc::vec::Vec<u16>, u32> {
    if p.addr() <= 65535 {
        return Ok(alloc::vec::Vec::new());
    }
    unsafe { crate::ansi::wide(p) }
}
fn selector(p: *const u8, v: &[u16]) -> *const u16 {
    if v.is_empty() { p.cast() } else { v.as_ptr() }
}
fn narrow_name(
    value: deados_pe::resources::ResourceName<'_>,
    buffer: &mut alloc::vec::Vec<u8>,
) -> Result<*mut u8, u32> {
    use deados_pe::resources::ResourceName;
    match value {
        ResourceName::Id(id) => Ok(usize::from(id) as *mut u8),
        ResourceName::Utf16Le(bytes) => {
            buffer.clear();
            buffer.try_reserve(bytes.len() / 2 + 1).map_err(|_| 8u32)?;
            buffer.extend(
                char::decode_utf16(
                    bytes
                        .chunks_exact(2)
                        .map(|p| u16::from_le_bytes([p[0], p[1]])),
                )
                .map(|c| c.map_or(b'?', crate::nls::codepage::encode_scalar)),
            );
            buffer.push(0);
            Ok(buffer.as_mut_ptr())
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumResourceTypesA(
    h: Handle,
    callback: Option<unsafe extern "system" fn(Handle, *mut u8, isize) -> i32>,
    param: isize,
) -> i32 {
    enum_result((|| unsafe {
        let call = callback.ok_or(87u32)?;
        let h = module(h)?;
        let t = tree(h)?;
        let mut buf = alloc::vec::Vec::new();
        let mut result = Ok(false);
        if t.types(|v| match narrow_name(v, &mut buf) {
            Ok(s) => call(h, s, param) != 0,
            Err(e) => {
                result = Err(e);
                false
            }
        })
        .map_err(error)?
        {
            return Ok(true);
        }
        result
    })())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumResourceNamesA(
    h: Handle,
    kind: *const u8,
    callback: Option<unsafe extern "system" fn(Handle, *const u8, *mut u8, isize) -> i32>,
    param: isize,
) -> i32 {
    enum_result((|| unsafe {
        let call = callback.ok_or(87u32)?;
        let h = module(h)?;
        let t = tree(h)?;
        let k = resource_ansi(kind)?;
        let mut buf = alloc::vec::Vec::new();
        let mut result = Ok(false);
        if t.names(name(selector(kind, &k))?, |v| {
            match narrow_name(v, &mut buf) {
                Ok(s) => call(h, kind, s, param) != 0,
                Err(e) => {
                    result = Err(e);
                    false
                }
            }
        })
        .map_err(error)?
        {
            return Ok(true);
        }
        result
    })())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumResourceLanguagesA(
    h: Handle,
    kind: *const u8,
    id: *const u8,
    callback: Option<unsafe extern "system" fn(Handle, *const u8, *const u8, u16, isize) -> i32>,
    param: isize,
) -> i32 {
    enum_result((|| unsafe {
        let call = callback.ok_or(87u32)?;
        let h = module(h)?;
        let t = tree(h)?;
        let k = resource_ansi(kind)?;
        let n = resource_ansi(id)?;
        t.languages(name(selector(kind, &k))?, name(selector(id, &n))?, |lang| {
            call(h, kind, id, lang, param) != 0
        })
        .map_err(error)
    })())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumResourceLanguagesW(
    h: Handle,
    kind: *const u16,
    id: *const u16,
    callback: Option<unsafe extern "system" fn(Handle, *const u16, *const u16, u16, isize) -> i32>,
    param: isize,
) -> i32 {
    enum_result((|| unsafe {
        let call = callback.ok_or(87u32)?;
        let h = module(h)?;
        let t = tree(h)?;
        t.languages(name(kind)?, name(id)?, |lang| {
            call(h, kind, id, lang, param) != 0
        })
        .map_err(error)
    })())
}
