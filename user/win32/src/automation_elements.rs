//! OLE Automation values for the single-bound arrays owned by this provider.
use super::*;

const BAD_INDEX: i32 = 0x8002000bu32 as i32;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SysStringByteLen(text: *const u16) -> u32 {
    if text.is_null() {
        0
    } else {
        unsafe { text.cast::<u32>().sub(1).read_unaligned() }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SysAllocStringByteLen(text: *const u8, bytes: u32) -> *mut u16 {
    // A binary BSTR can have an odd byte count. Preserve both the byte
    // terminator and a complete aligned UTF-16 terminator after the data.
    let Some(units) = bytes.checked_add(1).map(|n| n / 2) else {
        return ptr::null_mut();
    };
    unsafe {
        let p = SysAllocStringLen(ptr::null(), units);
        if !p.is_null() {
            if !text.is_null() {
                ptr::copy_nonoverlapping(text, p.cast(), bytes as usize);
            }
            p.cast::<u32>().sub(1).write(bytes);
        }
        p
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VarBstrCmp(
    a: *const u16,
    b: *const u16,
    locale: u32,
    flags: u32,
) -> i32 {
    unsafe {
        let x = SysStringLen(a);
        let y = SysStringLen(b);
        if x == 0 || y == 0 {
            return 1 + x.cmp(&y) as i32;
        }
        match crate::CompareStringW(locale, flags, a, x as i32, b, y as i32) {
            0 => INVALID,
            c => c - 1,
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VariantCopy(dst: *mut Variant, src: *const Variant) -> i32 {
    if dst.is_null() || src.is_null() {
        return INVALID;
    }
    if ptr::eq(dst, src) {
        return 0;
    }
    unsafe {
        // Acquire the source first, since clearing the previous value
        // can release a reference or invalidate a nested source.
        let mut new = match clone_value(src, 0) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let status = VariantClear(dst);
        if status != 0 {
            VariantClear(&mut new);
            return status;
        }
        dst.write(new);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayGetDim(a: *mut SafeArray) -> u32 {
    u32::from(unsafe { inspect(a) }.is_ok())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayGetVartype(a: *mut SafeArray, vt: *mut u16) -> i32 {
    if vt.is_null() {
        return INVALID;
    }
    match unsafe { inspect(a) } {
        Err(e) => e,
        Ok(kind) => {
            unsafe { vt.write(kind) };
            0
        }
    }
}
unsafe fn bound(a: *mut SafeArray, dim: u32, out: *mut i32, upper: bool) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    if let Err(e) = unsafe { inspect(a) } {
        return e;
    }
    if dim != 1 {
        return BAD_INDEX;
    }
    unsafe {
        let b = &(*a).bounds[0];
        let value = if upper {
            b.lower.wrapping_add(b.count as i32).wrapping_sub(1)
        } else {
            b.lower
        };
        out.write(value);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayGetLBound(a: *mut SafeArray, d: u32, out: *mut i32) -> i32 {
    unsafe { bound(a, d, out, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayGetUBound(a: *mut SafeArray, d: u32, out: *mut i32) -> i32 {
    unsafe { bound(a, d, out, true) }
}
unsafe fn element(
    a: *mut SafeArray,
    index: *const i32,
    p: *mut c_void,
    put: bool,
) -> Result<(), i32> {
    if index.is_null() {
        return Err(INVALID);
    }
    unsafe {
        let kind = inspect(a)?;
        if p.is_null() && !(put && kind == BSTR) {
            return Err(INVALID);
        }
        let b = &(*a).bounds[0];
        let n = i64::from(index.read()) - i64::from(b.lower);
        if n < 0 || n >= i64::from(b.count) {
            return Err(BAD_INDEX);
        }
        let size = (*a).element_size as usize;
        let slot = (*a).data.byte_add(n as usize * size);
        let mut data = ptr::null_mut();
        let hr = SafeArrayAccessData(a, &mut data);
        if hr != 0 {
            return Err(hr);
        }
        // COM callbacks during a value copy may attempt to destroy
        // the array. Keep a lock until the replacement is complete.
        let result = (|| {
            match kind {
                BSTR => {
                    let item = slot.cast::<*mut u16>();
                    if put {
                        let new = copy_string(p.cast())?;
                        SysFreeString(item.replace(new));
                    } else {
                        p.cast::<*mut u16>().write(copy_string(item.read())?);
                    }
                }
                VARIANT => {
                    if put {
                        let hr = VariantCopy(slot.cast(), p.cast());
                        if hr != 0 {
                            return Err(hr);
                        }
                    } else {
                        p.cast::<Variant>().write(clone_value(slot.cast(), 0)?);
                    }
                }
                _ => {
                    let (src, dst) = if put { (p, slot) } else { (slot, p) };
                    ptr::copy(src.cast::<u8>(), dst.cast::<u8>(), size);
                }
            }
            Ok(())
        })();
        SafeArrayUnaccessData(a);
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayGetElement(
    a: *mut SafeArray,
    index: *const i32,
    out: *mut c_void,
) -> i32 {
    unsafe { element(a, index, out, false) }.err().unwrap_or(0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SafeArrayPutElement(
    a: *mut SafeArray,
    index: *const i32,
    value: *mut c_void,
) -> i32 {
    unsafe { element(a, index, value, true) }.err().unwrap_or(0)
}
