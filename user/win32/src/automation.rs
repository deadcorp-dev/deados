//! Automation strings, variants, single-bound vectors and dispatch parameters.
#[path = "automation_elements.rs"]
mod elements;

use crate::{GetProcessHeap, HeapAlloc, HeapFree, HeapSize, ole};
use core::{ffi::c_void, ptr};
use deados_bindings::oleaut32::{DispParams, SafeArray, SafeArrayBound, Variant, VariantValue};

const INVALID: i32 = 0x80070057u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const BAD_TYPE: i32 = 0x80020008u32 as i32;
const LOCKED: i32 = 0x8002000du32 as i32;
const MISMATCH: i32 = 0x80020005u32 as i32;
const OVERFLOW: i32 = 0x8002000au32 as i32;
const MISSING: i32 = 0x80020004u32 as i32;
const ARRAY: u16 = 0x2000;
const BYREF: u16 = 0x4000;
const BSTR: u16 = 8;
const VARIANT: u16 = 12;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SysAllocString(text: *const u16) -> *mut u16 {
    if text.is_null() {
        return ptr::null_mut();
    }
    let mut n = 0u32;
    while unsafe { *text.add(n as usize) } != 0 {
        if n >= u32::MAX / 2 {
            return ptr::null_mut();
        }
        n += 1;
    }
    unsafe { SysAllocStringLen(text, n) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16 {
    let Some(size) = length.checked_mul(2).and_then(|b| b.checked_add(6)) else {
        return ptr::null_mut();
    };
    unsafe {
        let base = HeapAlloc(GetProcessHeap(), 8, size as usize).cast::<u32>();
        if base.is_null() {
            return ptr::null_mut();
        }
        base.write(length * 2);
        let out = base.add(1).cast::<u16>();
        if !text.is_null() {
            ptr::copy_nonoverlapping(text, out, length as usize)
        }
        out
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SysStringLen(text: *const u16) -> u32 {
    if text.is_null() {
        0
    } else {
        unsafe { text.cast::<u32>().sub(1).read_unaligned() / 2 }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SysFreeString(text: *mut u16) {
    if !text.is_null() {
        unsafe {
            HeapFree(GetProcessHeap(), 0, text.cast::<u32>().sub(1).cast());
        }
    }
}

fn element_size(kind: u16) -> Option<usize> {
    Some(match kind {
        16 | 17 => 1,
        2 | 11 | 18 => 2,
        3 | 4 | 10 | 19 | 22 | 23 => 4,
        5..=7 | 20 | 21 => 8,
        BSTR | 9 | 13 => size_of::<usize>(),
        VARIANT => size_of::<Variant>(),
        14 => 16,
        _ => return None,
    })
}
fn features(kind: u16) -> u16 {
    // FADF_FIXEDSIZE and FADF_HAVEVARTYPE. The preceding DWORD holds VT.
    0x90 | match kind {
        BSTR => 0x100,
        VARIANT => 0x800,
        _ => 0,
    }
}
const PREFIX: usize = 16;
fn allocation(size: usize, count: u32) -> Option<usize> {
    size.checked_mul(count as usize)?
        .checked_add(PREFIX + size_of::<SafeArray>())
        .filter(|&n| n <= isize::MAX as usize)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayCreateVector(
    kind: u16,
    lower: i32,
    count: u32,
) -> *mut SafeArray {
    let Some(size) = element_size(kind) else {
        return ptr::null_mut();
    };
    // Interface arrays require an IID-bearing descriptor.
    if matches!(kind, 9 | 13) {
        return ptr::null_mut();
    }
    let Some(bytes) = allocation(size, count) else {
        return ptr::null_mut();
    };
    unsafe {
        let base = HeapAlloc(GetProcessHeap(), 8, bytes).cast::<u8>();
        if base.is_null() {
            return ptr::null_mut();
        }
        let array = base.add(PREFIX).cast::<SafeArray>();
        array.cast::<u32>().sub(1).write(kind as u32);
        array.write(SafeArray {
            dimensions: 1,
            features: features(kind),
            element_size: size as u32,
            locks: 0,
            data: array.add(1).cast(),
            bounds: [SafeArrayBound { count, lower }],
        });
        array
    }
}
// Only operate on owned descriptors. Check capacity before using any caller-
// visible size, bounds or data pointer to walk element storage.
unsafe fn inspect(array: *mut SafeArray) -> Result<u16, i32> {
    if array.is_null() {
        return Err(INVALID);
    }
    unsafe {
        let base = array.cast::<u8>().wrapping_sub(PREFIX);
        let bytes = HeapSize(GetProcessHeap(), 0, base.cast());
        if bytes == usize::MAX || bytes < PREFIX + size_of::<SafeArray>() {
            return Err(INVALID);
        }
        let kind = array.cast::<u32>().sub(1).read() as u16;
        let size = element_size(kind).ok_or(BAD_TYPE)?;
        let a = &*array;
        if a.dimensions != 1 || size != a.element_size as usize {
            return Err(INVALID);
        }
        // A vector stores data inline. A resizable array owns a second
        // allocation whose address is kept outside the public descriptor.
        let storage = base.cast::<*mut c_void>().read();
        if storage.is_null() {
            if a.data != array.add(1).cast() || a.features != features(kind)
                || allocation(size, a.bounds[0].count) != Some(bytes) {
                return Err(INVALID);
            }
        } else if a.data != storage || a.features != features(kind) & !0x10
            || bytes != PREFIX + size_of::<SafeArray>()
            || size.checked_mul(a.bounds[0].count as usize).map(|n| n.max(1))
                != Some(HeapSize(GetProcessHeap(), 0, storage)) {
            return Err(INVALID);
        }
        Ok(kind)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayAccessData(
    array: *mut SafeArray,
    output: *mut *mut c_void,
) -> i32 {
    if output.is_null() {
        return INVALID;
    }
    unsafe {
        if let Err(e) = inspect(array) {
            return e;
        }
        let Some(n) = (*array).locks.checked_add(1) else {
            return 0x8000ffffu32 as i32;
        };
        (*array).locks = n;
        output.write((*array).data);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayUnaccessData(array: *mut SafeArray) -> i32 {
    unsafe {
        if let Err(e) = inspect(array) {
            return e;
        }
        if (*array).locks == 0 {
            return 0x8000ffffu32 as i32;
        }
        (*array).locks -= 1;
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VariantInit(value: *mut Variant) {
    if !value.is_null() {
        unsafe { (*value).kind = 0 }
    }
}
unsafe fn clear(value: *mut Variant, depth: u8) -> i32 {
    if value.is_null() {
        return INVALID;
    }
    unsafe {
        let kind = (*value).kind;
        let base = kind & !(BYREF | ARRAY);
        if base > 1 && element_size(base).is_none() {
            return BAD_TYPE;
        }
        if kind & BYREF == 0 {
            if kind & ARRAY != 0 {
                let status = destroy((*value).value.pointer.cast(), depth);
                if status != 0 {
                    return status;
                }
            } else if kind == BSTR {
                SysFreeString((*value).value.pointer.cast());
            } else if matches!(kind, 9 | 13) {
                let object = (*value).value.pointer;
                if !object.is_null() {
                    ole::release(object)
                }
            } else if kind == VARIANT {
                return BAD_TYPE;
            }
        }
        (*value).kind = 0;
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VariantClear(value: *mut Variant) -> i32 {
    unsafe { clear(value, 0) }
}
unsafe fn destroy(array: *mut SafeArray, depth: u8) -> i32 {
    if array.is_null() {
        return 0;
    }
    if depth >= 32 {
        return INVALID;
    }
    unsafe {
        let kind = match inspect(array) {
            Ok(k) => k,
            Err(e) => return e,
        };
        if (*array).locks != 0 {
            return LOCKED;
        }
        let count = (*array).bounds[0].count as usize;
        let data = (*array).data;
        (*array).locks = 1;
        if kind == BSTR {
            for i in 0..count {
                SysFreeString(data.cast::<*mut u16>().add(i).read())
            }
        } else if kind == VARIANT {
            for i in 0..count {
                let status = clear(data.cast::<Variant>().add(i), depth + 1);
                if status != 0 {
                    (*array).locks = 0;
                    return status;
                }
            }
        }
        if (*array).features & 0x10 == 0 {
            HeapFree(GetProcessHeap(), 0, data);
        }
        HeapFree(GetProcessHeap(), 0, array.cast::<u8>().sub(PREFIX).cast());
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayDestroy(array: *mut SafeArray) -> i32 {
    unsafe { destroy(array, 0) }
}

unsafe fn copy_string(text: *mut u16) -> Result<*mut u16, i32> {
    if text.is_null() {
        return Ok(text);
    }
    let result = unsafe { elements::SysAllocStringByteLen(text.cast(), elements::SysStringByteLen(text)) };
    if result.is_null() {
        Err(MEMORY)
    } else {
        Ok(result)
    }
}
unsafe fn clone_value(source: *const Variant, depth: u8) -> Result<Variant, i32> {
    unsafe {
        let mut value = source.read();
        if value.kind & BYREF != 0 {
            return Ok(value);
        }
        if value.kind & ARRAY != 0 {
            value.value.pointer = copy_array(value.value.pointer.cast(), depth)?.cast();
        } else {
            match value.kind {
                BSTR => value.value.pointer = copy_string(value.value.pointer.cast())?.cast(),
                9 | 13 => {
                    let object = value.value.pointer;
                    if !object.is_null() {
                        ole::add_ref(object)
                    }
                }
                0 | 1 => {}
                kind if kind != VARIANT && element_size(kind).is_some() => {}
                _ => return Err(BAD_TYPE),
            }
        }
        Ok(value)
    }
}
unsafe fn copy_array(source: *mut SafeArray, depth: u8) -> Result<*mut SafeArray, i32> {
    if source.is_null() {
        return Ok(ptr::null_mut());
    }
    if depth >= 32 {
        return Err(INVALID);
    }
    unsafe {
        let kind = inspect(source)?;
        let count = (*source).bounds[0].count;
        let copy = if (*source).features & 0x10 == 0 {
            SafeArrayCreate(kind, 1, &raw const (*source).bounds[0])
        } else {
            SafeArrayCreateVector(kind, (*source).bounds[0].lower, count)
        };
        if copy.is_null() {
            return Err(MEMORY);
        }
        let src = (*source).data;
        let dst = (*copy).data;
        let result = (|| -> Result<(), i32> {
            match kind {
                BSTR => {
                    for i in 0..count as usize {
                        let text = src.cast::<*mut u16>().add(i).read();
                        dst.cast::<*mut u16>().add(i).write(copy_string(text)?);
                    }
                }
                VARIANT => {
                    for i in 0..count as usize {
                        let value = clone_value(src.cast::<Variant>().add(i), depth + 1)?;
                        dst.cast::<Variant>().add(i).write(value);
                    }
                }
                _ => ptr::copy_nonoverlapping(
                    src.cast::<u8>(),
                    dst.cast::<u8>(),
                    count as usize * (*source).element_size as usize,
                ),
            }
            Ok(())
        })();
        if let Err(e) = result {
            SafeArrayDestroy(copy);
            return Err(e);
        }
        Ok(copy)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayCopy(
    source: *mut SafeArray,
    output: *mut *mut SafeArray,
) -> i32 {
    if output.is_null() {
        return INVALID;
    }
    unsafe {
        output.write(ptr::null_mut());
        match copy_array(source, 0) {
            Ok(array) => {
                output.write(array);
                0
            }
            Err(e) => e,
        }
    }
}
unsafe fn convert(source: *const Variant, kind: u16) -> Result<Variant, i32> {
    unsafe {
        if kind == (*source).kind || kind == VARIANT {
            return clone_value(source, 0);
        }
        let data = (&raw const (*source).value).cast::<u8>();
        let n = match (*source).kind {
            0 => 0,
            16 => data.cast::<i8>().read() as i64,
            17 => data.read() as i64,
            2 | 11 => data.cast::<i16>().read() as i64,
            18 => data.cast::<u16>().read() as i64,
            3 | 22 => data.cast::<i32>().read() as i64,
            19 | 23 => data.cast::<u32>().read() as i64,
            20 => data.cast::<i64>().read(),
            _ => return Err(MISMATCH),
        };
        let value = match kind {
            2 => VariantValue {
                int: i16::try_from(n).map_err(|_| OVERFLOW)? as i32,
            },
            3 | 22 => VariantValue {
                int: i32::try_from(n).map_err(|_| OVERFLOW)?,
            },
            5 => VariantValue { real: n as f64 },
            11 => VariantValue {
                int: if n == 0 { 0 } else { -1 },
            },
            17 => VariantValue {
                int: u8::try_from(n).map_err(|_| OVERFLOW)? as i32,
            },
            18 => VariantValue {
                int: u16::try_from(n).map_err(|_| OVERFLOW)? as i32,
            },
            19 | 23 => VariantValue {
                int: u32::try_from(n).map_err(|_| OVERFLOW)? as i32,
            },
            20 => VariantValue { long_long: n },
            k if element_size(k).is_some() => return Err(MISMATCH),
            _ => return Err(BAD_TYPE),
        };
        Ok(Variant {
            kind,
            reserved: [0; 3],
            value,
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DispGetParam(
    params: *const DispParams,
    position: u32,
    kind: u16,
    output: *mut Variant,
    error: *mut u32,
) -> i32 {
    if params.is_null() || output.is_null() {
        return INVALID;
    }
    unsafe {
        let p = &*params;
        if p.named > p.count || p.count != 0 && p.args.is_null() || p.named != 0 && p.ids.is_null()
        {
            return INVALID;
        }
        let index = if position < p.count - p.named {
            p.count - position - 1
        } else if let Some(i) =
            (0..p.named).find(|&i| p.ids.add(i as usize).read() as u32 == position)
        {
            i
        } else {
            return MISSING;
        };
        match convert(p.args.add(index as usize), kind) {
            Ok(mut value) => {
                let status = VariantClear(output);
                if status != 0 {
                    VariantClear(&mut value);
                    return status;
                }
                output.write(value);
                0
            }
            Err(e) => {
                if !error.is_null() {
                    error.write(index)
                }
                e
            }
        }
    }
}

/// Resolve the library ID through the mounted class hive. The desktop
/// installs no registered type libraries and has no typelib reader.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadRegTypeLib(
    id: *const deados_bindings::rpcrt4::Uuid,
    _major: u16,
    _minor: u16,
    _locale: u32,
    result: *mut *mut c_void,
) -> i32 {
    if result.is_null() {
        return INVALID;
    }
    unsafe {
        result.write(ptr::null_mut());
        let mut path = [0u16; 47];
        path[..8].copy_from_slice(&deados_abi::ascii_wide::<8>("TypeLib\\"));
        if ole::StringFromGUID2(id, path.as_mut_ptr().add(8), 39) != 39 {
            return INVALID;
        }
        let mut key = 0;
        match crate::advapi::RegOpenKeyExW(0x80000000, path.as_ptr(), 0, 1, &mut key) {
            0 => {
                crate::advapi::RegCloseKey(key);
                0x80029c4au32 as i32 // TYPE_E_CANTLOADLIBRARY
            }
            2 | 3 => 0x8002801du32 as i32, // TYPE_E_LIBNOTREGISTERED
            e => (0x80070000 | (e as u32 & 0xffff)) as i32,
        }
    }
}

// Automation decimal conversion uses round-to-nearest with ties to even.
// Keep the digits as decimal so the UI4 boundary does not lose precision.
fn unsigned_number(input: &[u16]) -> Result<u32, i32> {
    let mut bytes = alloc::vec::Vec::new();
    bytes.try_reserve_exact(input.len()).map_err(|_| MEMORY)?;
    for &u in input {
        bytes.push(u8::try_from(u).map_err(|_| MISMATCH)?);
    }
    let mut s = bytes.trim_ascii();
    if let Some(hex) = s
        .strip_prefix(b"&H")
        .or_else(|| s.strip_prefix(b"&h"))
        .or_else(|| s.strip_prefix(b"&O"))
        .or_else(|| s.strip_prefix(b"&o"))
    {
        let radix = if s[1].eq_ignore_ascii_case(&b'H') {
            16
        } else {
            8
        };
        let text = core::str::from_utf8(hex).map_err(|_| MISMATCH)?;
        return u32::from_str_radix(text, radix).map_err(|e| {
            if matches!(e.kind(), core::num::IntErrorKind::PosOverflow) {
                OVERFLOW
            } else {
                MISMATCH
            }
        });
    }
    let negative = s.starts_with(b"-") || s.ends_with(b"-") || s.starts_with(b"(");
    if s.starts_with(b"(") {
        s = s[1..].strip_suffix(b")").ok_or(MISMATCH)?;
    } else if matches!(s.first(), Some(b'+' | b'-')) {
        s = &s[1..];
    } else if matches!(s.last(), Some(b'+' | b'-')) {
        s = &s[..s.len() - 1];
    }
    s = s.strip_prefix(b"$").unwrap_or(s).trim_ascii();
    let mut digits = alloc::vec::Vec::new();
    digits.try_reserve_exact(s.len()).map_err(|_| MEMORY)?;
    let mut point = None;
    let mut exp = 0i32;
    for (i, &c) in s.iter().enumerate() {
        match c {
            b'0'..=b'9' => digits.push(c - b'0'),
            b',' if point.is_none() && !digits.is_empty() => {}
            b'.' if point.is_none() => point = Some(digits.len()),
            b'e' | b'E' => {
                exp = core::str::from_utf8(&s[i + 1..])
                    .map_err(|_| MISMATCH)?
                    .parse::<i32>()
                    .map_err(|_| MISMATCH)?;
                break;
            }
            _ => return Err(MISMATCH),
        }
    }
    if digits.is_empty() {
        return Err(MISMATCH);
    }
    let Some(first) = digits.iter().position(|&n| n != 0) else {
        return Ok(0);
    };
    let whole = point.unwrap_or(digits.len()) as i64 + i64::from(exp) - first as i64;
    if whole < 0 {
        return Ok(0);
    }
    if whole > 10 {
        return Err(OVERFLOW);
    }
    let tail = &digits[first..];
    let mut n = 0u64;
    for i in 0..whole as usize {
        n = n * 10 + u64::from(*tail.get(i).unwrap_or(&0));
    }
    if let Some((&v, rest)) = tail.get(whole as usize..).and_then(|d| d.split_first()) {
        if v > 5 || v == 5 && (n & 1 != 0 || rest.iter().any(|&v| v != 0)) {
            n += 1;
        }
    }
    if negative && n != 0 {
        return Err(OVERFLOW);
    }
    u32::try_from(n).map_err(|_| OVERFLOW)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VarUI4FromStr(
    input: *const u16,
    locale: u32,
    flags: u32,
    out: *mut u32,
) -> i32 {
    if out.is_null()
        || !matches!(
            locale,
            0 | 9 | 0x409 | 0x7f | 0x400 | 0x800 | 0xc00 | 0x1000
        )
        || flags & !0x80000000 != 0
    {
        return INVALID;
    }
    let Some(text) = (unsafe { crate::process::units(input, 32767) }) else {
        return MISMATCH;
    };
    match unsigned_number(text) {
        Ok(value) => {
            unsafe { out.write(value) };
            0
        }
        Err(e) => e,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SysReAllocStringLen(
    slot: *mut *mut u16,
    text: *const u16,
    length: u32,
) -> i32 {
    // The source may refer to the current BSTR. Publish only after copying.
    unsafe {
        let old = slot.read_unaligned();
        let new = SysAllocStringLen(text, length);
        if new.is_null() {
            return 0;
        }
        if text.is_null() && !old.is_null() {
            let keep = SysStringLen(old).min(length);
            ptr::copy_nonoverlapping(old, new, keep as usize);
        }
        slot.write_unaligned(new);
        SysFreeString(old);
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayCreate(
    kind: u16,
    dims: u32,
    bounds: *const SafeArrayBound,
) -> *mut SafeArray {
    if dims != 1 || bounds.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        let array = SafeArrayCreateVector(kind, (*bounds).lower, 0);
        if array.is_null() {
            return array;
        }
        let Some(bytes) = ((*array).element_size as usize)
            .checked_mul((*bounds).count as usize)
            .filter(|&n| n <= isize::MAX as usize)
        else {
            SafeArrayDestroy(array);
            return ptr::null_mut();
        };
        let data = HeapAlloc(GetProcessHeap(), 8, bytes.max(1));
        if data.is_null() {
            SafeArrayDestroy(array);
            return ptr::null_mut();
        }
        array
            .cast::<u8>()
            .sub(PREFIX)
            .cast::<*mut c_void>()
            .write(data);
        (*array).features &= !0x10;
        (*array).bounds[0].count = (*bounds).count;
        (*array).data = data;
        array
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayPtrOfIndex(
    array: *mut SafeArray,
    index: *const i32,
    out: *mut *mut c_void,
) -> i32 {
    if index.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        if let Err(e) = inspect(array) {
            return e;
        }
        let bound = &(*array).bounds[0];
        let n = i64::from(*index) - i64::from(bound.lower);
        if n < 0 || n >= i64::from(bound.count) {
            return 0x8002000bu32 as i32;
        }
        out.write(
            (*array)
                .data
                .byte_add(n as usize * (*array).element_size as usize),
        );
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayRedim(
    array: *mut SafeArray,
    bound: *const SafeArrayBound,
) -> i32 {
    if bound.is_null() {
        return INVALID;
    }
    unsafe {
        let kind = match inspect(array) {
            Ok(k) => k,
            Err(e) => return e,
        };
        if (*array).features & 0x10 != 0 {
            return INVALID;
        }
        if (*array).locks != 0 {
            return LOCKED;
        }
        let old = (*array).bounds[0].count as usize;
        let new = (*bound).count as usize;
        let lower = (*bound).lower;
        if old == new {
            (*array).bounds[0].lower = lower;
            return 0;
        }
        // Releasing nested variants can fail or reenter. Do not partially
        // destroy a tail if it cannot be resized atomically.
        if kind == VARIANT && new < old {
            return 0x80004001u32 as i32;
        }
        let stride = (*array).element_size as usize;
        let Some(bytes) = stride
            .checked_mul(new)
            .filter(|&n| n <= isize::MAX as usize)
        else {
            return MEMORY;
        };
        let data = HeapAlloc(GetProcessHeap(), 8, bytes.max(1));
        if data.is_null() {
            return MEMORY;
        }
        let prev = (*array).data;
        ptr::copy_nonoverlapping(prev.cast::<u8>(), data.cast::<u8>(), stride * old.min(new));
        if kind == BSTR {
            for i in new..old {
                SysFreeString(prev.cast::<*mut u16>().add(i).read())
            }
        }
        array
            .cast::<u8>()
            .sub(PREFIX)
            .cast::<*mut c_void>()
            .write(data);
        (*array).data = data;
        (*array).bounds[0] = SafeArrayBound {
            count: new as u32,
            lower,
        };
        HeapFree(GetProcessHeap(), 0, prev);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VariantChangeTypeEx(
    dst: *mut Variant,
    src: *const Variant,
    locale: u32,
    flags: u16,
    kind: u16,
) -> i32 {
    if dst.is_null()
        || src.is_null()
        || flags != 0
        || !matches!(locale, 0 | 0x400 | 0x800 | 0x409 | 0x7f)
    {
        return INVALID;
    }
    unsafe {
        let mut value = match convert(src, kind) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let status = VariantClear(dst);
        if status != 0 {
            VariantClear(&mut value);
            return status;
        }
        dst.write(value);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadTypeLib(path: *const u16, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) }
    if path.is_null() {
        return INVALID;
    }
    0x80029c4au32 as i32 // TYPE_E_CANTLOADLIBRARY
}
// DATE stores the magnitude of the fractional day even for negative dates.
// A Gregorian cycle preserves both the month layout and the weekday.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VariantTimeToSystemTime(
    value: f64,
    out: *mut deados_abi::SystemTime,
) -> i32 {
    if out.is_null() || !value.is_finite() || value <= -657435.0 || value >= 2958466.0 {
        return 0;
    }
    let days = value as i32;
    let seconds = ((value - days as f64).abs() * 86400.0 + 0.5) as u64;
    let epoch = deados_abi::SystemTime {
        year: 1899,
        month: 12,
        day: 30,
        ..Default::default()
    };
    let Some(base) = deados_time::encode(&epoch) else {
        return 0;
    };
    let shifted = (days + 4 * 146097) as u64;
    let ticks = base + (shifted * 86400 + seconds) * deados_time::SECOND;
    let Some(mut time) = deados_time::decode(ticks) else {
        return 0;
    };
    time.year -= 1600;
    if time.year > 9999 {
        return 0;
    }
    unsafe { out.write_unaligned(time) }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VariantChangeType(
    dst: *mut Variant,
    src: *const Variant,
    flags: u16,
    kind: u16,
) -> i32 {
    unsafe { VariantChangeTypeEx(dst, src, 0x400, flags, kind) }
}
