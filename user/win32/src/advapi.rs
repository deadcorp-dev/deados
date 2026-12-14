//! ADVAPI32 registry handles and ephemeral verification contexts.
use crate::{Handle, SetLastError, arch, random};
use core::{ffi::c_void, ptr};
use deados_abi::{REGISTRY_SERVICE, registry::*};

const MAXIMUM_ALLOWED: u32 = 0x02000000;
fn request(key: Handle) -> Request {
    Request {
        root: key as u32,
        access: 0,
        options: 0,
        kind: 0,
        size: 0,
        units: 0,
        name: [0; 512],
        data: [0; MAX_DATA],
    }
}
fn call(op: u64, key: Handle, r: &mut Request) -> i32 {
    if key != r.root as usize && key != r.root as i32 as isize as usize {
        return 6;
    }
    unsafe { arch::service(REGISTRY_SERVICE, &[op, ptr::from_mut(r) as usize as u64]) as i32 }
}
unsafe fn capture(r: &mut Request, name: *const u16) -> bool {
    if name.is_null() {
        return true;
    }
    for (index, c) in r.name.iter_mut().enumerate() {
        let v = unsafe { *name.add(index) };
        if v == 0 {
            r.units = index as u32;
            return true;
        }
        *c = v;
    }
    false
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegCloseKey(key: Handle) -> i32 {
    call(CLOSE, key, &mut request(key))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegCreateKeyW(
    root: Handle,
    name: *const u16,
    result: *mut Handle,
) -> i32 {
    unsafe {
        RegCreateKeyExW(
            root,
            name,
            0,
            ptr::null_mut(),
            0,
            MAXIMUM_ALLOWED,
            ptr::null(),
            result,
            ptr::null_mut(),
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegCreateKeyExW(
    root: Handle,
    name: *const u16,
    reserved: u32,
    class: *mut u16,
    options: u32,
    access: u32,
    security: *const c_void,
    result: *mut Handle,
    disposition: *mut u32,
) -> i32 {
    if reserved != 0 || result.is_null() || name.is_null() {
        return 87;
    }
    if !class.is_null() || !security.is_null() || options > 1 {
        return 50;
    }
    let mut r = request(root);
    if !unsafe { capture(&mut r, name) } {
        return 206;
    }
    r.access = access;
    r.options = options;
    let status = call(CREATE, root, &mut r);
    if status == 0 {
        unsafe {
            result.write(r.root as Handle);
            if !disposition.is_null() {
                disposition.write(r.kind)
            }
        }
    }
    status
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegOpenKeyW(
    root: Handle,
    name: *const u16,
    result: *mut Handle,
) -> i32 {
    if result.is_null() {
        return 87;
    }
    if name.is_null() || unsafe { *name } == 0 {
        if root == 0 {
            return 6;
        }
        unsafe { result.write(root) };
        return 0;
    }
    unsafe { RegOpenKeyExW(root, name, 0, MAXIMUM_ALLOWED, result) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegOpenKeyA(
    root: Handle,
    name: *const u8,
    result: *mut Handle,
) -> i32 {
    if name.is_null() {
        return unsafe { RegOpenKeyW(root, ptr::null(), result) };
    }
    let mut path = [0u16; 512];
    for (i, c) in path.iter_mut().enumerate() {
        let b = unsafe { *name.add(i) };
        if b == 0 {
            return unsafe { RegOpenKeyW(root, path.as_ptr(), result) };
        }
        if !b.is_ascii() {
            return 50;
        }
        *c = u16::from(b);
    }
    206
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegOpenKeyExW(
    root: Handle,
    name: *const u16,
    options: u32,
    access: u32,
    result: *mut Handle,
) -> i32 {
    if result.is_null() {
        return 87;
    }
    if options != 0 {
        return 50;
    }
    let mut r = request(root);
    if !unsafe { capture(&mut r, name) } {
        return 206;
    }
    if r.units == 0
        && matches!(root as u32, 0x80000000..=0x80000002)
        && root == root as u32 as i32 as isize as usize
    {
        unsafe { result.write(root) };
        return 0;
    }
    r.access = access;
    let status = call(OPEN, root, &mut r);
    if status == 0 {
        unsafe { result.write(r.root as Handle) }
    }
    status
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDeleteKeyW(root: Handle, name: *const u16) -> i32 {
    if name.is_null() {
        return 87;
    }
    let mut r = request(root);
    if !unsafe { capture(&mut r, name) } {
        return 206;
    }
    call(REMOVE_KEY, root, &mut r)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDeleteValueW(key: Handle, name: *const u16) -> i32 {
    let mut r = request(key);
    if !unsafe { capture(&mut r, name) } {
        return 206;
    }
    call(REMOVE_VALUE, key, &mut r)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegEnumKeyW(
    key: Handle,
    index: u32,
    name: *mut u16,
    capacity: u32,
) -> i32 {
    if name.is_null() {
        return 87;
    }
    let mut r = request(key);
    r.kind = index;
    let status = call(ENUM, key, &mut r);
    if status != 0 {
        return status;
    }
    if r.units >= capacity || r.units as usize > r.name.len() {
        return 234;
    }
    unsafe {
        ptr::copy_nonoverlapping(r.name.as_ptr(), name, r.units as usize);
        name.add(r.units as usize).write(0)
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegEnumValueW(
    key: Handle,
    index: u32,
    name: *mut u16,
    count: *mut u32,
    reserved: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> i32 {
    if name.is_null() || count.is_null() || !reserved.is_null() || (!data.is_null() && size.is_null()) {
        return 87;
    }
    let mut r = request(key);
    r.kind = index;
    r.options = u32::from(data.is_null());
    if !data.is_null() {
        r.size = unsafe { size.read() };
    }
    let status = call(ENUM_VALUE, key, &mut r);
    if status != 0 && status != 234 {
        return status;
    }
    unsafe {
        if !kind.is_null() {
            kind.write(r.kind);
        }
        if !size.is_null() {
            size.write(r.size);
        }
        if r.units >= count.read() || r.units as usize > r.name.len() {
            return 234;
        }
        ptr::copy_nonoverlapping(r.name.as_ptr(), name, r.units as usize);
        name.add(r.units as usize).write(0);
        count.write(r.units);
        if status == 0 && !data.is_null() {
            ptr::copy_nonoverlapping(r.data.as_ptr(), data, r.size as usize);
        }
    }
    status
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegQueryValueExW(
    key: Handle,
    name: *const u16,
    reserved: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> i32 {
    if !reserved.is_null() || !data.is_null() && size.is_null() {
        return 87;
    }
    let mut r = request(key);
    if !unsafe { capture(&mut r, name) } {
        return 206;
    }
    r.options = u32::from(data.is_null());
    if !data.is_null() {
        r.size = unsafe { size.read() }
    }
    let status = call(QUERY, key, &mut r);
    if status == 0 || status == 234 {
        unsafe {
            if !kind.is_null() {
                kind.write(r.kind)
            }
            if !size.is_null() {
                size.write(r.size)
            }
            if status == 0 && !data.is_null() {
                ptr::copy_nonoverlapping(r.data.as_ptr(), data, r.size as usize)
            }
        }
    }
    status
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegSetValueExW(
    key: Handle,
    name: *const u16,
    reserved: u32,
    kind: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    if reserved != 0 || data.is_null() && size != 0 {
        return 87;
    }
    if size as usize > MAX_DATA {
        return 234;
    }
    let mut r = request(key);
    if !unsafe { capture(&mut r, name) } {
        return 206;
    }
    r.kind = kind;
    r.size = size;
    if size != 0 {
        unsafe { ptr::copy_nonoverlapping(data, r.data.as_mut_ptr(), size as usize) }
    }
    call(SET, key, &mut r)
}

fn failure(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

mod crypto;
pub use crypto::*;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegNotifyChangeKeyValue(
    _: usize,
    _: i32,
    _: u32,
    _: usize,
    _: i32,
) -> i32 {
    // The registry has no notification queue. Do not promise delivery.
    50
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDeleteTreeW(_: Handle, _: *const u16) -> i32 {
    // The registry backend has no recursive delete operation.
    50
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegSetValueW(
    root: Handle,
    key: *const u16,
    kind: u32,
    data: *const u16,
    _: u32,
) -> i32 {
    if kind != 1 || data.is_null() {
        return 87;
    }
    let Some(text) = (unsafe { crate::process::units(data, 32768) }) else {
        return 87;
    };
    let mut target = root;
    let open = !key.is_null() && unsafe { key.read() } != 0;
    if open {
        let rc = unsafe {
            RegCreateKeyExW(
                root,
                key,
                0,
                core::ptr::null_mut(),
                0,
                2,
                core::ptr::null(),
                &mut target,
                core::ptr::null_mut(),
            )
        };
        if rc != 0 {
            return rc;
        }
    }
    let rc = unsafe {
        RegSetValueExW(
            target,
            core::ptr::null(),
            0,
            kind,
            data.cast(),
            2 * (text.len() as u32 + 1),
        )
    };
    if open {
        unsafe { RegCloseKey(target) };
    }
    rc
}
