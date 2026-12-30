//! Session station and desktop management. Names, references and access
//! grants reside in the kernel. No alternate desktop can receive input.
use crate::{Handle, SetLastError, snapshot::call, wide};
use core::{ffi::c_void, mem::size_of_val, ptr};
use deados_abi::{DEFAULT_DESKTOP, INTERACTIVE_STATION, UserObjectInfo};
use deados_bindings::SecurityAttributes;

fn empty() -> UserObjectInfo {
    UserObjectInfo {
        name: [0; 128],
        dacl: [0; 512],
        access: 0,
        flags: 0,
    }
}
fn result(value: Result<u32, u32>) -> Handle {
    match value {
        Ok(h) => h as Handle,
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessWindowStation() -> Handle {
    result(call(25, 0, 0, 0))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadDesktop(tid: u32) -> Handle {
    call(32, u64::from(tid), 0, 0).unwrap_or_default() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetProcessWindowStation(h: Handle) -> i32 {
    result(call(28, h as u64, 0, 0)) as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseWindowStation(h: Handle) -> i32 {
    result(call(29, h as u64, 0, 0)) as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseDesktop(h: Handle) -> i32 {
    result(call(30, h as u64, 0, 0)) as i32
}

unsafe fn create(
    op: u64,
    name: *const u16,
    flags: u32,
    access: u32,
    sa: *const SecurityAttributes,
) -> Result<u32, u32> {
    let mut request = empty();
    request.flags = flags;
    request.access = access;
    if !name.is_null() {
        let text = unsafe { crate::process::units(name, 128) }.ok_or(123u32)?;
        request.name[..text.len()].copy_from_slice(text);
    }
    if !sa.is_null() {
        let attrs = unsafe { sa.read_unaligned() };
        if attrs.length as usize != size_of::<SecurityAttributes>() {
            return Err(87);
        }
        if attrs.inherit != 0 {
            return Err(50);
        }
        let sd = attrs.descriptor.cast::<u8>();
        if !sd.is_null() {
            let control = unsafe { sd.add(2).cast::<u16>().read_unaligned() };
            if unsafe { sd.read() } != 1 {
                return Err(1305);
            }
            if control & !0x8014 != 0 {
                return Err(50);
            }
            let mut field = 0;
            let mut defaulted = 0;
            let mut present = 0;
            unsafe {
                use crate::access::query::{
                    GetSecurityDescriptorGroup, GetSecurityDescriptorOwner,
                    GetSecurityDescriptorSacl,
                };
                if GetSecurityDescriptorOwner(sd, &mut field, &mut defaulted) == 0
                    || field != 0
                    || GetSecurityDescriptorGroup(sd, &mut field, &mut defaulted) == 0
                    || field != 0
                    || GetSecurityDescriptorSacl(sd, &mut present, &mut field, &mut defaulted) == 0
                    || field != 0
                {
                    return Err(50);
                }
                if crate::access::GetSecurityDescriptorDacl(
                    sd,
                    &mut present,
                    &mut field,
                    &mut defaulted,
                ) == 0
                {
                    return Err(1338);
                }
                if present != 0 && field != 0 {
                    capture_acl(field as *const u8, &mut request.dacl)?;
                } else if op == 27 {
                    return Err(50);
                }
            }
        }
    }
    call(op, 0, (&raw const request) as u64, 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateWindowStationW(
    name: *const u16,
    flags: u32,
    access: u32,
    sa: *const SecurityAttributes,
) -> Handle {
    result(unsafe { create(26, name, flags, access, sa) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDesktopW(
    name: *const u16,
    device: *const u16,
    mode: *const c_void,
    flags: u32,
    access: u32,
    sa: *const SecurityAttributes,
) -> Handle {
    if !device.is_null() || !mode.is_null() {
        return result(Err(87));
    }
    result(unsafe { create(27, name, flags, access, sa) })
}

const SYSTEM: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
fn query(h: Handle) -> Result<UserObjectInfo, u32> {
    let mut value = empty();
    let desktop = h == DEFAULT_DESKTOP as Handle;
    if !desktop && h != INTERACTIVE_STATION as Handle {
        call(31, h as u64, (&raw mut value) as u64, 0)?;
        return Ok(value);
    }
    value.flags = u32::from(desktop);
    value.name[..8].copy_from_slice(&if desktop {
        wide::<8>("Default\0")
    } else {
        wide::<8>("WinSta0\0")
    });
    value.access = if desktop { 0xf01ff } else { 0xf037f };
    // The session starts with one LocalSystem principal.
    value.dacl[..12].copy_from_slice(&[2, 0, 28, 0, 1, 0, 0, 0, 0, 0, 20, 0]);
    value.dacl[12..16].copy_from_slice(&value.access.to_le_bytes());
    value.dacl[16..28].copy_from_slice(&SYSTEM);
    Ok(value)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserObjectInformationW(
    h: Handle,
    index: i32,
    data: *mut c_void,
    size: u32,
    needed: *mut u32,
) -> i32 {
    let obj = match query(h) {
        Ok(v) => v,
        Err(e) => return result(Err(e)) as i32,
    };
    let flags = [0u32, 0, u32::from(h == INTERACTIVE_STATION as Handle)];
    let station = wide::<14>("WindowStation\0");
    let desktop = wide::<8>("Desktop\0");
    let n = obj.name.iter().position(|&x| x == 0).unwrap() + 1;
    let (src, bytes): (*const u8, usize) = match index {
        1 => (flags.as_ptr().cast(), size_of_val(&flags)),
        2 => (obj.name.as_ptr().cast(), n * 2),
        3 if obj.flags == 1 => (desktop.as_ptr().cast(), size_of_val(&desktop)),
        3 => (station.as_ptr().cast(), size_of_val(&station)),
        _ => return result(Err(87)) as i32,
    };
    unsafe {
        if !needed.is_null() {
            needed.write(bytes as u32);
        }
        if size < bytes as u32 || data.is_null() {
            return result(Err(122)) as i32;
        }
        ptr::copy_nonoverlapping(src, data.cast(), bytes);
    }
    1
}

unsafe fn capture_acl(acl: *const u8, bytes: &mut [u8; 512]) -> Result<(), u32> {
    let len = unsafe { acl.add(2).cast::<u16>().read_unaligned() } as usize;
    if !(8..=bytes.len()).contains(&len) {
        return Err(1336);
    }
    unsafe { ptr::copy_nonoverlapping(acl, bytes.as_mut_ptr(), len) };
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetSecurityInfo(
    h: Handle,
    kind: u32,
    info: u32,
    _owner: *mut u8,
    _group: *mut u8,
    dacl: *const u8,
    sacl: *mut u8,
) -> u32 {
    if kind == 7 && info == 16 {
        if sacl.is_null() || unsafe { crate::access::query::IsValidAcl(sacl) } == 0 {
            return 1336;
        }
        let mut ace = ptr::null();
        unsafe {
            if sacl.add(4).cast::<u16>().read_unaligned() != 1
                || crate::access::query::GetAce(sacl, 0, &mut ace) == 0
            {
                return 50;
            }
            if ace.cast::<u32>().read_unaligned() != 0x00140011
                || ace.add(8).cast::<[u8; 8]>().read_unaligned() != [1, 1, 0, 0, 0, 0, 0, 16]
            {
                return 50;
            }
            let label = [
                ace.add(4).cast::<u32>().read_unaligned(),
                ace.add(16).cast::<u32>().read_unaligned(),
            ];
            return call(43, h as u64, label.as_ptr() as u64, 0)
                .err()
                .unwrap_or(0);
        }
    }
    // Only private window objects retain mutable security descriptors.
    if kind != 7 || info != 4 {
        return 50;
    }
    let mut bytes = [0u8; 512];
    if !dacl.is_null() {
        if let Err(e) = unsafe { capture_acl(dacl, &mut bytes) } {
            return e;
        }
    }
    call(34, h as u64, (&raw const bytes) as u64, 0)
        .err()
        .unwrap_or(0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    info: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    dacl: *mut *mut u8,
    sacl: *mut *mut u8,
    descriptor: *mut *mut u8,
) -> u32 {
    if name.is_null() || descriptor.is_null() {
        return 87;
    }
    if kind != 1 || info & !5 != 0 {
        return 50;
    }
    unsafe {
        // READ_CONTROL, full sharing, OPEN_EXISTING, allow directory opens.
        let h = crate::files::CreateFileW(name, 0x20000, 7, ptr::null(), 3, 0x02000000, 0);
        if h == usize::MAX {
            return crate::GetLastError();
        }
        let status = GetSecurityInfo(h, kind, info, owner, group, dacl, sacl, descriptor);
        crate::CloseHandle(h);
        status
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSecurityInfo(
    h: Handle,
    kind: u32,
    info: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    dacl: *mut *mut u8,
    sacl: *mut *mut u8,
    descriptor: *mut *mut u8,
) -> u32 {
    if descriptor.is_null() {
        return 87;
    }
    let mut bytes = [0u8; SD_CAPACITY];
    let mut end = 0;
    let status = descriptor_bytes(h, kind, info, &mut bytes, &mut end);
    if status != 0 {
        return status;
    }
    let base = unsafe { crate::LocalAlloc(0, end) } as *mut u8;
    if base.is_null() {
        return 8;
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), base, end);
        for (out, offset) in [(owner, 4), (group, 8), (sacl, 12), (dacl, 16)] {
            if !out.is_null()
                && (bytes[offset] != 0
                    || offset == 16 && info & 4 != 0
                    || offset == 12 && info & 16 != 0)
            {
                out.write(if bytes[offset] == 0 {
                    ptr::null_mut()
                } else {
                    base.add(bytes[offset] as usize)
                });
            }
        }
        descriptor.write(base);
    }
    0
}

const SD_CAPACITY: usize = 20 + 2 * SYSTEM.len() + 512 + 28;
fn descriptor_bytes(
    h: Handle,
    kind: u32,
    info: u32,
    bytes: &mut [u8; SD_CAPACITY],
    length: &mut usize,
) -> u32 {
    let obj = match kind {
        7 if info & !0x17 == 0 => match query(h) {
            Ok(v) => v,
            Err(e) => return e,
        },
        1 if info & !5 == 0 => {
            // FileDescription enforces the same fixed policy on open.
            let file = match crate::volumes::object(h) {
                Ok(v) => v,
                Err(e) => return crate::native_support::RtlNtStatusToDosError(e),
            };
            if file.units == 0 || !file.kind.starts_with(&deados_abi::ascii_wide::<4>("File")) {
                return 6;
            }
            let mut object = empty();
            object.access = file.access;
            let acl = &deados_abi::FILE_DEFAULT_DACL;
            object.dacl[..acl.len()].copy_from_slice(acl);
            object
        }
        _ => return 50,
    };
    if obj.access & 0x20000 == 0 {
        return 5;
    }

    bytes[0] = 1;
    bytes[2] = (info & 4) as u8;
    bytes[3] = 0x80;
    let mut end = 20;
    for (flag, offset) in [(1, 4), (2, 8)] {
        if info & flag != 0 {
            bytes[offset] = end as u8;
            bytes[end..end + SYSTEM.len()].copy_from_slice(&SYSTEM);
            end += SYSTEM.len();
        }
    }
    if info & 16 != 0 {
        let mut label = [0u32; 2];
        match call(44, h as u64, label.as_mut_ptr() as u64, 0) {
            Err(e) => return e,
            Ok(0) => {}
            Ok(_) => {
                bytes[2] |= 16;
                bytes[12] = end as u8;
                for value in [
                    0x001c0002, 1, 0x00140011, label[0], 0x101, 0x10000000, label[1],
                ] {
                    bytes[end..end + 4].copy_from_slice(&value.to_le_bytes());
                    end += 4;
                }
            }
        }
    }
    let len = u16::from_le_bytes([obj.dacl[2], obj.dacl[3]]) as usize;
    if info & 4 != 0 && len != 0 {
        bytes[16] = end as u8;
        bytes[end..end + len].copy_from_slice(&obj.dacl[..len]);
        end += len;
    }

    *length = end;
    0
}
unsafe fn read_security(
    h: Handle,
    kind: u32,
    info: u32,
    out: *mut u8,
    size: u32,
    needed: *mut u32,
) -> i32 {
    let mut bytes = [0u8; SD_CAPACITY];
    let mut end = 0;
    let status = descriptor_bytes(h, kind, info, &mut bytes, &mut end);
    unsafe {
        if status != 0 {
            SetLastError(status);
            return 0;
        }
        if needed.is_null() {
            SetLastError(87);
            return 0;
        }
        needed.write(end as u32);
        if out.is_null() || size < end as u32 {
            SetLastError(122);
            return 0;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), out, end);
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileSecurityW(
    name: *const u16,
    info: u32,
    out: *mut u8,
    size: u32,
    needed: *mut u32,
) -> i32 {
    unsafe {
        if name.is_null() {
            SetLastError(87);
            return 0;
        }
        let h = crate::files::CreateFileW(name, 0x20000, 7, ptr::null(), 3, 0x02000000, 0);
        if h == Handle::MAX {
            return 0;
        }
        let ok = read_security(h, 1, info, out, size, needed);
        let error = crate::GetLastError();
        crate::CloseHandle(h);
        if ok == 0 {
            SetLastError(error)
        }
        ok
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetUserObjectSecurity(
    h: Handle,
    info: *const u32,
    out: *mut u8,
    size: u32,
    needed: *mut u32,
) -> i32 {
    unsafe {
        if info.is_null() {
            SetLastError(87);
            return 0;
        }
        read_security(h, 7, info.read(), out, size, needed)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenDesktopA(
    name: *const u8,
    _flags: u32,
    _inherit: i32,
    _access: u32,
) -> Handle {
    // The default desktop pseudo handle cannot be reopened as an owned handle.
    unsafe { SetLastError(if name.is_null() { 87 } else { 50 }) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetNamedSecurityInfoW(
    name: *mut u16,
    _kind: u32,
    _info: u32,
    _owner: *mut u8,
    _group: *mut u8,
    _dacl: *mut u8,
    _sacl: *mut u8,
) -> u32 {
    // Named files and services have no mutable security store. This
    // API returns a Win32 error directly, unlike SetFileSecurityW.
    if name.is_null() { 87 } else { 50 }
}
