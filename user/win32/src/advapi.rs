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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegEnumKeyExW(
    key: Handle,
    index: u32,
    name: *mut u16,
    count: *mut u32,
    reserved: *mut u32,
    class: *mut u16,
    class_size: *mut u32,
    last_write: *mut u64,
) -> i32 {
    if name.is_null() || count.is_null() || !reserved.is_null() {
        return 87;
    }
    if !class.is_null() || !class_size.is_null() || !last_write.is_null() {
        return 50;
    }
    let mut r = request(key);
    r.kind = index;
    let status = call(ENUM, key, &mut r);
    if status != 0 {
        return status;
    }
    unsafe {
        if r.units >= count.read() || r.units as usize > r.name.len() {
            return 234;
        }
        ptr::copy_nonoverlapping(r.name.as_ptr(), name, r.units as usize);
        name.add(r.units as usize).write(0);
        count.write(r.units);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegGetValueW(
    key: Handle,
    subkey: *const u16,
    name: *const u16,
    flags: u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> i32 {
    if !data.is_null() && size.is_null() {
        return 87;
    }
    let capacity = if data.is_null() { 0 } else { unsafe { size.read() } };
    let finish = |status| {
        if status != 0 && flags & 0x20000000 != 0 && capacity != 0 {
            unsafe { ptr::write_bytes(data, 0, capacity as usize) };
        }
        status
    };
    let types = flags & 0xffff;
    if flags & !0x3003ffff != 0 || flags & 0x30000 == 0x30000
        || types != 0xffff && types & 4 != 0 && flags & 0x10000000 == 0 {
        return finish(87);
    }
    let mut target = key;
    let open = !subkey.is_null() && unsafe { subkey.read() } != 0;
    if open {
        if flags & 0x30000 != 0 {
            return finish(50);
        }
        let rc = unsafe { RegOpenKeyExW(key, subkey, 0, 1, &mut target) };
        if rc != 0 {
            return finish(rc);
        }
    }
    // Reserve room for missing string terminators. Never copy a partial
    // value to the caller, even during expansion or type rejection.
    let mut stored = [0u16; MAX_DATA / 2 + 2];
    let mut n = MAX_DATA as u32;
    let mut ty = 0;
    let rc = unsafe {
        RegQueryValueExW(target, name, ptr::null_mut(), &mut ty, stored.as_mut_ptr().cast(), &mut n)
    };
    if open {
        unsafe { RegCloseKey(target) };
    }
    if rc != 0 {
        return finish(rc);
    }
    let mut expanded = [0u16; 4096];
    let mut source = stored.as_ptr();
    if matches!(ty, 1 | 2 | 7) {
        if n % 2 != 0 {
            return finish(13);
        }
        let units = n as usize / 2;
        if units == 0 || stored[units - 1] != 0 {
            n += 2;
        }
        if ty == 7 && (n < 4 || stored[n as usize / 2 - 2] != 0) {
            n += 2;
        }
        if ty == 2 && flags & 0x10000000 == 0 {
            let units = unsafe {
                crate::process::ExpandEnvironmentStringsW(source, expanded.as_mut_ptr(), expanded.len() as u32)
            };
            if units == 0 {
                return finish(unsafe { crate::GetLastError() } as i32);
            }
            if units as usize > expanded.len() {
                return finish(50);
            }
            ty = 1;
            n = units * 2;
            source = expanded.as_ptr();
        }
    }
    unsafe {
        if !kind.is_null() {
            kind.write(ty);
        }
        if !size.is_null() {
            size.write(n);
        }
    }
    let mask = match ty {
        0..=4 => 1 << ty,
        7 => 32,
        11 => 64,
        _ => 0,
    };
    if types != 0 && types != 0xffff && types & mask == 0 {
        return finish(1630);
    }
    if ty == 3 && (types == 0x18 && n != 4 || types == 0x48 && n != 8) {
        return finish(1629);
    }
    if !data.is_null() {
        if n > capacity {
            return finish(234);
        }
        unsafe { ptr::copy_nonoverlapping(source.cast(), data, n as usize) };
    }
    0
}

// The local session has no credential store. No credential data is
// consumed, allocated or retained.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredReadW(_: *const u16, _: u32, _: u32, _: *mut *mut c_void) -> i32 {
    failure(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredWriteW(_: *const c_void, _: u32) -> i32 {
    failure(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredDeleteW(_: *const u16, _: u32, _: u32) -> i32 {
    failure(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredFree(memory: *mut c_void) {
    if !memory.is_null() {
        failure(87);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegQueryInfoKeyW(
    key: Handle,
    class: *mut u16,
    class_size: *mut u32,
    reserved: *mut u32,
    subkeys: *mut u32,
    max_subkey: *mut u32,
    max_class: *mut u32,
    values: *mut u32,
    max_name: *mut u32,
    max_data: *mut u32,
    security_size: *mut u32,
    last_write: *mut u64,
) -> i32 {
    if !reserved.is_null() || (!class.is_null() && class_size.is_null()) {
        return 87;
    }
    // The registry service exposes names and value lengths, but does not
    // provide security descriptor sizes, timestamps or key classes.
    if !class.is_null()
        || !class_size.is_null()
        || !max_class.is_null()
        || !security_size.is_null()
        || !last_write.is_null()
    {
        return 50;
    }
    let mut r = request(key);
    let mut children = 0;
    let mut longest = 0;
    if !subkeys.is_null() || !max_subkey.is_null() {
        loop {
            r.kind = children;
            match call(ENUM, key, &mut r) {
                0 => {}
                259 => break,
                e => return e,
            }
            children += 1;
            longest = longest.max(r.units);
        }
    }
    let mut entries = 0;
    let mut name = 0;
    let mut bytes = 0;
    if !values.is_null()
        || !max_name.is_null()
        || !max_data.is_null()
        || (subkeys.is_null() && max_subkey.is_null())
    {
        loop {
            r.kind = entries;
            r.options = 1;
            r.size = 0;
            match call(ENUM_VALUE, key, &mut r) {
                0 => {}
                259 => break,
                e => return e,
            }
            entries += 1;
            name = name.max(r.units);
            bytes = bytes.max(r.size);
        }
    }
    for (out, v) in [
        (subkeys, children),
        (max_subkey, longest),
        (values, entries),
        (max_name, name),
        (max_data, bytes),
    ] {
        if !out.is_null() {
            unsafe { out.write(v) };
        }
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegFlushKey(_key: Handle) -> i32 {
    // The registry provider does not expose a hive flush operation.
    50
}

// No persistent ACL writer or CryptoAPI key verification service.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFileSecurityW(
    _path: *const u16,
    _info: u32,
    _descriptor: *const c_void,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CryptVerifySignatureW(
    _hash: Handle,
    _signature: *const u8,
    _size: u32,
    _key: Handle,
    _description: *const u16,
    _flags: u32,
) -> i32 {
    unsafe { SetLastError(50) };
    0
}

#[repr(C)]
pub struct ValueEntry {
    name: *mut u16,
    len: u32,
    data: usize,
    kind: u32,
}
const _: () = {
    assert!(size_of::<ValueEntry>() == 4 * size_of::<usize>());
    assert!(core::mem::offset_of!(ValueEntry, data) == 2 * size_of::<usize>());
};
// A single registry service call snapshots both value and type. Reading
// several independently would violate the API's atomic snapshot contract.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegQueryMultipleValuesW(
    key: Handle,
    entries: *mut ValueEntry,
    count: u32,
    buffer: *mut u16,
    total: *mut u32,
) -> i32 {
    if entries.is_null() || count == 0 || total.is_null() {
        return 87;
    }
    if count != 1 {
        return 50;
    }
    let cap = unsafe { total.read() };
    if buffer.is_null() && cap != 0 {
        return 87;
    }
    let mut req = request(key);
    if !unsafe { capture(&mut req, (*entries).name) } {
        return 206;
    }
    req.size = req.data.len() as u32;
    let status = call(QUERY, key, &mut req);
    if status != 0 {
        return status;
    }
    unsafe {
        total.write(req.size);
        if buffer.is_null() || cap < req.size {
            return 234;
        }
        ptr::copy_nonoverlapping(req.data.as_ptr(), buffer.cast(), req.size as usize);
        (*entries).len = req.size;
        (*entries).data = buffer as usize;
        (*entries).kind = req.kind;
    }
    0
}

// Open a temporary subkey only for a nonempty relative path. Deleting a
// value must never create a missing key.
unsafe fn change_value(
    root: Handle,
    path: *const u16,
    create: bool,
    action: impl FnOnce(Handle) -> i32,
) -> i32 {
    if path.is_null() || unsafe { *path } == 0 {
        return action(root);
    }
    let mut key = 0;
    let status = unsafe {
        if create {
            RegCreateKeyExW(
                root,
                path,
                0,
                ptr::null_mut(),
                0,
                2,
                ptr::null(),
                &mut key,
                ptr::null_mut(),
            )
        } else {
            RegOpenKeyExW(root, path, 0, 2, &mut key)
        }
    };
    if status != 0 {
        return status;
    }
    let status = action(key);
    unsafe { RegCloseKey(key) };
    status
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegSetKeyValueW(
    root: Handle,
    path: *const u16,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    if data.is_null() && size != 0 {
        return 87;
    }
    unsafe {
        change_value(root, path, true, |key| {
            RegSetValueExW(key, name, 0, kind, data, size)
        })
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDeleteKeyValueW(
    root: Handle,
    path: *const u16,
    name: *const u16,
) -> i32 {
    unsafe { change_value(root, path, false, |key| RegDeleteValueW(key, name)) }
}

// Registry storage has no atomic subtree rename or transaction enlistment.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegRenameKey(_: Handle, _: *const u16, _: *const u16) -> i32 {
    50
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegCreateKeyTransactedW(
    _: Handle,
    _: *const u16,
    _: u32,
    _: *mut u16,
    _: u32,
    _: u32,
    _: *const c_void,
    _: *mut Handle,
    _: *mut u32,
    _: Handle,
    _: *const c_void,
) -> i32 {
    50
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn LsaNtStatusToWinError(status: i32) -> u32 {
    crate::native_support::RtlNtStatusToDosError(status)
}

// As for Cred*W, there is no logon service or credential store.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredReadA(_: *const u8, _: u32, _: u32, _: *mut *mut c_void) -> i32 {
    failure(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredWriteA(_: *const c_void, _: u32) -> i32 {
    failure(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CredDeleteA(_: *const u8, _: u32, _: u32) -> i32 {
    failure(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LogonUserW(
    _: *const u16,
    _: *const u16,
    _: *const u16,
    _: u32,
    _: u32,
    _: *mut Handle,
) -> i32 {
    failure(50)
}

// Private descriptor inheritance is not supported. Never substitute a
// permissive descriptor or free caller-owned memory.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePrivateObjectSecurityEx(
    _: *const c_void,
    _: *const c_void,
    _: *mut *mut c_void,
    _: *const u8,
    _: i32,
    _: u32,
    _: Handle,
    _: *const c_void,
) -> i32 {
    failure(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyPrivateObjectSecurity(_: *mut *mut c_void) -> i32 {
    failure(50)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDeleteTreeA(root: Handle, key: *const u8) -> i32 {
    match unsafe { crate::ansi::wide(key) } {
        Ok(name) => unsafe { RegDeleteTreeW(root, crate::ansi::optional(&name)) },
        Err(error) => error as i32,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegDisablePredefinedCache() -> i32 {
    // Every registry request already resolves HKEY_CURRENT_USER in the
    // kernel. The provider retains no predefined handle between calls.
    0
}
