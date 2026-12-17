//! System font fallback for the installed outline catalog.
use super::*;

const FALLBACK: Guid = guid(0xefa008f9_f7a1_48bf_b05c_f224713cc0ff);
const SUBSTITUTION: Guid = guid(0x14885cc9_bab0_4f90_b6ed_5c366a2cd03d);
static NONE: [Method; 3] = [
    Method(query as *const ()),
    Method(add as *const ()),
    Method(release as *const ()),
];
table!(METHODS, 4, map);

pub(in crate::dwrite) unsafe extern "system" fn substitution(
    _: This,
    method: u32,
    _: *const u16,
    _: i32,
    out: Out,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    // NONE has no locale-dependent conversion or per-user state.
    if method != 2 {
        return if method > 4 { INVALID } else { UNSUPPORTED };
    }
    unsafe { create(out, &NONE, SUBSTITUTION, ()) }
}

pub(in crate::dwrite) unsafe extern "system" fn system(factory: This, out: Out) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    let mut catalog = ptr::null_mut();
    let hr = unsafe { collection(factory, &mut catalog, 0) };
    let owner = match custom::Ref::returned(hr, catalog) {
        Ok(v) => v,
        Err(e) => return e,
    };
    unsafe { create(out, &METHODS, FALLBACK, owner) }
}

unsafe fn choose(
    catalog: This,
    index: usize,
    weight: u32,
    style: u32,
    stretch: u32,
    text: &[u16],
    mapped: *mut u32,
    out: Out,
) -> Result<bool, i32> {
    let mut group = ptr::null_mut();
    let mut font = ptr::null_mut();
    let hr = unsafe { family(catalog, index as u32, &mut group) };
    let group = custom::Ref::returned(hr, group)?;
    let hr = unsafe { matching::<true>(group.ptr(), weight, stretch, style, &mut font) };
    let font = custom::Ref::returned(hr, font)?;
    let face = unsafe { value::<Font>(font.ptr()) }.face();
    let mut len = 0;
    for scalar in char::decode_utf16(text.iter().copied()) {
        let Ok(ch) = scalar else {
            break;
        };
        if face.glyph_index(ch as u32) == 0 {
            break;
        }
        len += ch.len_utf16() as u32;
    }
    if len == 0 {
        return Ok(false);
    }
    unsafe {
        mapped.write(len);
        font.copy_to(out);
    }
    Ok(true)
}

unsafe extern "system" fn map(
    this: This,
    source: This,
    position: u32,
    length: u32,
    base: This,
    family_name: *const u16,
    weight: u32,
    style: u32,
    stretch: u32,
    mapped: *mut u32,
    out: Out,
    scale: *mut f32,
) -> i32 {
    if mapped.is_null() || out.is_null() || scale.is_null() {
        return POINTER;
    }
    unsafe {
        mapped.write(0);
        out.write(ptr::null_mut());
        scale.write(1.0);
    }
    if source.is_null() || position.checked_add(length).is_none() {
        return INVALID;
    }
    if length == 0 {
        return 0;
    }
    let mut units = ptr::null();
    let mut available = 0;
    // The text source belongs to the caller. Only its public COM prefix
    // and IDWriteTextAnalysisSource::GetTextAtPosition are available.
    let get: unsafe extern "system" fn(This, u32, *mut *const u16, *mut u32) -> i32 =
        unsafe { core::mem::transmute(*(*source.cast::<*const *const ()>()).add(3)) };
    let hr = unsafe { get(source, position, &mut units, &mut available) };
    if hr < 0 {
        return hr;
    }
    let n = available.min(length) as usize;
    if n == 0 || units.is_null() || n > isize::MAX as usize / 2 {
        return INVALID;
    }
    let text = unsafe { core::slice::from_raw_parts(units, n) };
    let system = unsafe { value::<custom::Ref>(this) }.ptr();
    let base = if base.is_null() { system } else { base };
    if !family_name.is_null() {
        if !is_collection(unsafe { *base.cast::<*const Method>() }) {
            return UNSUPPORTED;
        }
        let (mut index, mut exists) = (0, 0);
        let hr = unsafe { find(base, family_name, &mut index, &mut exists) };
        if hr < 0 {
            return hr;
        }
        if exists != 0 {
            match unsafe {
                choose(
                    base,
                    index as usize,
                    weight,
                    style,
                    stretch,
                    text,
                    mapped,
                    out,
                )
            } {
                Ok(true) => return 0,
                Err(e) => return e,
                Ok(false) => {}
            }
        }
    }
    let count = unsafe { value::<Catalog>(system) }.len;
    for index in 0..count {
        match unsafe { choose(system, index, weight, style, stretch, text, mapped, out) } {
            Ok(true) => return 0,
            Err(e) => return e,
            Ok(false) => {}
        }
    }
    // A missing glyph consumes a single scalar, including a surrogate pair.
    let skip = char::decode_utf16(text.iter().copied())
        .next()
        .and_then(Result::ok)
        .map_or(1, char::len_utf16);
    unsafe { mapped.write(skip as u32) };
    0
}
