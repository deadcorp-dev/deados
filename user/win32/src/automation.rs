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
        if a.dimensions != 1
            || a.data != array.add(1).cast()
            || size != a.element_size as usize
            || a.features != features(kind)
            || allocation(size, a.bounds[0].count) != Some(bytes)
        {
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
        let copy = SafeArrayCreateVector(kind, (*source).bounds[0].lower, count);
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
