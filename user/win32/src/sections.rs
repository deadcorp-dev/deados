//! Win32 section clients and native ABI capture. All sharing and lifetime
//! policy belongs to the stopped kernel memory/object owners.
use crate::{Handle, SetLastError, ntdll};
use core::{ffi::c_void, ptr};
use deados_abi as abi;
use deados_bindings::ntdll::{ObjectAttributes, UnicodeString};

const _: () = {
    let width = size_of::<usize>();
    assert!(size_of::<ObjectAttributes>() == 6 * width);
    assert!(core::mem::offset_of!(ObjectAttributes, object_name) == 2 * width);
    assert!(core::mem::offset_of!(ObjectAttributes, security_descriptor) == 4 * width);
    assert!(size_of::<UnicodeString>() == 2 * width);
    assert!(core::mem::offset_of!(UnicodeString, buffer) == width);
};

unsafe fn call(op: u64, a: u64, b: u64) -> i32 {
    unsafe { ntdll::invoke(abi::SECTION_SERVICE, op, a, b, 0, 0, 0) }
}
fn failed(status: i32) {
    unsafe {
        SetLastError(crate::files::status_error(status));
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtCreateSection(
    section: *mut Handle,
    desired: u32,
    attributes: *const ObjectAttributes,
    maximum_size: *const i64,
    protection: u32,
    allocation: u32,
    file: Handle,
) -> i32 {
    let request = abi::SectionCreate {
        output: section as u64,
        desired,
        protection,
        attributes: attributes as u64,
        maximum_size: maximum_size as u64,
        allocation,
        reserved: 0,
        file: file as u64,
    };
    unsafe { call(0, (&raw const request) as u64, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtOpenSection(
    section: *mut Handle,
    desired: u32,
    attributes: *const ObjectAttributes,
) -> i32 {
    let request = abi::SectionOpen {
        output: section as u64,
        attributes: attributes as u64,
        desired,
        reserved: 0,
    };
    unsafe { call(1, (&raw const request) as u64, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtMapViewOfSection(
    section: Handle,
    process: Handle,
    base: *mut *mut c_void,
    zero_bits: usize,
    commit_size: usize,
    offset: *mut i64,
    view_size: *mut usize,
    inherit: u32,
    allocation: u32,
    protection: u32,
) -> i32 {
    let request = abi::SectionMap {
        section: section as u64,
        process: crate::arch::signed(process),
        base: base as u64,
        zero_bits: zero_bits as u64,
        commit_size: commit_size as u64,
        offset: offset as u64,
        size: view_size as u64,
        inherit,
        allocation,
        protection,
        reserved: 0,
    };
    unsafe { call(2, (&raw const request) as u64, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtUnmapViewOfSection(process: Handle, base: *const c_void) -> i32 {
    unsafe { call(3, crate::arch::signed(process), base as u64) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQuerySection(
    section: Handle,
    class: u32,
    information: *mut c_void,
    length: usize,
    returned: *mut usize,
) -> i32 {
    let request = abi::SectionQuery {
        section: section as u64,
        class,
        reserved: 0,
        information: information as u64,
        length: length as u64,
        returned: returned as u64,
    };
    unsafe { call(5, (&raw const request) as u64, 0) }
}

unsafe fn named<R>(
    name: *const u16,
    open_if: bool,
    descriptor: *const c_void,
    op: impl FnOnce(*const ObjectAttributes) -> R,
) -> Result<R, u32> {
    if name.is_null() || unsafe { name.read() } == 0 {
        let attributes = ObjectAttributes {
            length: core::mem::size_of::<ObjectAttributes>() as u32,
            root_directory: ptr::null_mut(),
            object_name: ptr::null(),
            attributes: 0,
            security_descriptor: descriptor,
            security_quality_of_service: ptr::null(),
        };
        return Ok(op(if descriptor.is_null() { ptr::null() } else { &attributes }));
    }
    let mut leaf = [0u16; 260];
    let mut count = 0;
    while count < leaf.len() {
        let unit = unsafe { name.add(count).read() };
        if unit == 0 {
            break;
        }
        leaf[count] = unit;
        count += 1;
    }
    if count == leaf.len() {
        return Err(123);
    }
    let mut path = [0u16; 300];
    const LOCAL: [u16; 6] = abi::ascii_wide("Local\\");
    const GLOBAL: [u16; 7] = abi::ascii_wide("Global\\");
    const SESSION: [u16; 29] = abi::ascii_wide("\\Sessions\\1\\BaseNamedObjects\\");
    const BASE: [u16; 18] = abi::ascii_wide("\\BaseNamedObjects\\");
    let (prefix, leaf): (&[u16], &[u16]) = if let Some(name) = leaf[..count].strip_prefix(&GLOBAL) {
        (&BASE, name)
    } else {
        (
            &SESSION,
            leaf[..count].strip_prefix(&LOCAL).unwrap_or(&leaf[..count]),
        )
    };
    if leaf.is_empty() || leaf.contains(&92) {
        return Err(123);
    }
    path[..prefix.len()].copy_from_slice(prefix);
    let length = prefix.len() + leaf.len();
    path[prefix.len()..length].copy_from_slice(leaf);
    let string = UnicodeString {
        length: (length * 2) as u16,
        maximum_length: (length * 2) as u16,
        buffer: path.as_ptr(),
    };
    let attributes = ObjectAttributes {
        length: core::mem::size_of::<ObjectAttributes>() as u32,
        root_directory: ptr::null_mut(),
        object_name: &string,
        attributes: if open_if { 0x80 } else { 0 },
        security_descriptor: descriptor,
        security_quality_of_service: ptr::null(),
    };
    Ok(op(&attributes))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFileMappingW(
    file: Handle,
    security: *const c_void,
    protect: u32,
    high: u32,
    low: u32,
    name: *const u16,
) -> Handle {
    use deados_bindings::SecurityAttributes as Attributes;
    let mut descriptor = ptr::null();
    if !security.is_null() {
        let attrs = security.cast::<Attributes>();
        if unsafe { (*attrs).length } as usize != size_of::<Attributes>() {
            unsafe { SetLastError(87) };
            return 0;
        }
        if unsafe { (*attrs).inherit } != 0 {
            unsafe { SetLastError(50) };
            return 0;
        }
        descriptor = unsafe { (*attrs).descriptor };
    }
    let allocation = protect & !0xff;
    if !matches!(allocation, 0 | 0x08000000 | 0x01000000) {
        unsafe { SetLastError(50) };
        return 0;
    }
    let protection = protect & 0xff;
    let desired = match protection {
        2 | 8 => 0xf0005,
        4 => 0xf0007,
        0x10 if allocation == 0x01000000 => 0xf0009,
        0x20 | 0x80 if allocation == 0x01000000 => 0xf000d,
        0x40 if allocation == 0x01000000 => 0xf000f,
        _ => {
            unsafe { SetLastError(50) };
            return 0;
        }
    };
    let bytes = ((u64::from(high) << 32) | u64::from(low)) as i64;
    if bytes < 0 || file == usize::MAX && bytes == 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut handle = 0;
    // NULL is not the Win32 INVALID_HANDLE_VALUE pagefile sentinel.
    if file == 0 {
        unsafe { SetLastError(6) };
        return 0;
    }
    let file = if file == usize::MAX { 0 } else { file };
    let status = unsafe {
        named(name, true, descriptor, |attributes| {
            NtCreateSection(
                &mut handle,
                desired,
                attributes,
                if bytes == 0 { ptr::null() } else { &bytes },
                protection,
                if allocation == 0 {
                    0x08000000
                } else {
                    allocation
                },
                file,
            )
        })
    };
    match status {
        Ok(status) if status >= 0 => {
            unsafe { SetLastError(if status as u32 == 0x40000000 { 183 } else { 0 }) };
            handle
        }
        Ok(status) => {
            failed(status);
            0
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenFileMappingW(
    access: u32,
    inherit: i32,
    name: *const u16,
) -> Handle {
    if inherit != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    if name.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if unsafe { name.read() } == 0 {
        unsafe { SetLastError(6) };
        return 0;
    }
    let mut handle = 0;
    // FILE_MAP_EXECUTE is 0x20 in Win32, but native SECTION_MAP_EXECUTE
    // is 0x08. Keep all other requested access bits for the object check.
    let desired = if access == 1 {
        4
    } else if access & 0x20 != 0 {
        (access & !0x20) | 8
    } else {
        access
    };
    let status = unsafe {
        named(name, false, ptr::null(), |attrs| {
            NtOpenSection(&mut handle, desired, attrs)
        })
    };
    match status {
        Ok(status) if status >= 0 => handle,
        Ok(status) => {
            failed(status);
            0
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MapViewOfFileEx(
    mapping: Handle,
    access: u32,
    high: u32,
    low: u32,
    bytes: usize,
    address: *mut c_void,
) -> *mut c_void {
    let protection = match access {
        2 | 3 | 6 | 7 | 0xf001f => 4,
        4 | 5 => 2,
        1 => 8,
        0 | 0x20 => 1,
        0x24 | 0x25 => 0x20,
        0x21 => 0x80,
        0x22 | 0x23 | 0x26 | 0x27 => 0x40,
        _ => {
            unsafe { SetLastError(50) };
            return ptr::null_mut();
        }
    };
    let mut offset = ((u64::from(high) << 32) | u64::from(low)) as i64;
    let mut length = bytes;
    let mut base = address;
    let status = unsafe {
        NtMapViewOfSection(
            mapping,
            usize::MAX,
            &mut base,
            0,
            0,
            &mut offset,
            &mut length,
            2,
            0,
            protection,
        )
    };
    if status >= 0 {
        base
    } else {
        failed(status);
        ptr::null_mut()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MapViewOfFile(
    mapping: Handle,
    access: u32,
    high: u32,
    low: u32,
    bytes: usize,
) -> *mut c_void {
    unsafe { MapViewOfFileEx(mapping, access, high, low, bytes, ptr::null_mut()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnmapViewOfFile(base: *const c_void) -> i32 {
    let status = unsafe { NtUnmapViewOfSection(usize::MAX, base) };
    if status >= 0 {
        1
    } else {
        failed(status);
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlushViewOfFile(base: *const c_void, bytes: usize) -> i32 {
    let status = unsafe { call(4, base as u64, bytes as u64) };
    if status >= 0 {
        1
    } else {
        failed(status);
        0
    }
}

// Query the same PE classification used by the loader, without mapping or
// executing the image, resolving imports, or running initialization.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetBinaryTypeW(name: *const u16, output: *mut u32) -> i32 {
    if name.is_null() || output.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let file = unsafe { crate::files::open(name, 0x80000000, 7, ptr::null(), 3, 0, 0) };
    if file == Handle::MAX {
        return 0;
    }
    let mut section = 0;
    let status = unsafe {
        NtCreateSection(&mut section, 1, ptr::null(), ptr::null(), 2, 0x01000000, file)
    };
    unsafe { ntdll::NtClose(file) };
    if status < 0 {
        failed(status);
        return 0;
    }
    let mut info = core::mem::MaybeUninit::<abi::SectionImageInformation>::uninit();
    let status = unsafe {
        NtQuerySection(
            section,
            abi::SECTION_IMAGE_INFORMATION_CLASS,
            info.as_mut_ptr().cast(),
            size_of::<abi::SectionImageInformation>(),
            ptr::null_mut(),
        )
    };
    unsafe { ntdll::NtClose(section) };
    if status < 0 {
        failed(status);
        return 0;
    }
    let info = unsafe { info.assume_init() };
    let kind = match (info.machine, info.image_characteristics & 0x2002) {
        (0x8664, 2) => 6,
        (0x14c, 2) => 0,
        _ => {
            unsafe { SetLastError(193) };
            return 0;
        }
    };
    unsafe { output.write_unaligned(kind) };
    1
}
