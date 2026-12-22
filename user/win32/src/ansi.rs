//! ANSI entry points use the installed Windows-1252 ACP. Keep object
//! ownership, directory enumeration and environment mutation in the W APIs.
use crate::{
    Handle, SetLastError,
    nls::codepage::{decode_byte, encode_scalar},
};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr};

pub(crate) unsafe fn wide(input: *const u8) -> Result<Vec<u16>, u32> {
    let mut result = Vec::new();
    if !input.is_null() {
        for i in 0..32767 {
            let b = unsafe { input.add(i).read() };
            result.try_reserve(1).map_err(|_| 8u32)?;
            result.push(decode_byte(b));
            if b == 0 {
                return Ok(result);
            }
        }
        return Err(206);
    }
    Ok(result)
}

pub(crate) fn optional(s: &[u16]) -> *const u16 {
    if s.is_empty() {
        ptr::null()
    } else {
        s.as_ptr()
    }
}

macro_rules! convert {
    ($ptr:expr,$fail:expr) => {
        match unsafe { wide($ptr) } {
            Ok(v) => v,
            Err(error) => {
                unsafe { SetLastError(error) };
                return $fail;
            }
        }
    };
}

mod legacy;

fn encoded(s: &[u16]) -> impl Iterator<Item = u8> + '_ {
    char::decode_utf16(s.iter().copied()).map(|r| r.map_or(b'?', encode_scalar))
}

pub(crate) unsafe fn copy(s: &[u16], out: *mut u8, cap: u32) -> u32 {
    let len = encoded(s).count() as u32;
    if cap <= len {
        return len + 1;
    }
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    for (i, b) in encoded(s).chain(core::iter::once(0)).enumerate() {
        unsafe { out.add(i).write(b) }
    }
    len
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowsDirectoryA(out: *mut u8, cap: u32) -> u32 {
    unsafe { copy(crate::directories::windows_directory(), out, cap) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleHandleA(name: *const u8) -> Handle {
    let text = convert!(name, 0);
    unsafe { crate::GetModuleHandleW(optional(&text)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleHandleExA(
    flags: u32,
    name: *const u8,
    out: *mut Handle,
) -> i32 {
    // FROM_ADDRESS passes a code or data address in place of a string.
    if flags & 4 != 0 {
        return unsafe { crate::trace::GetModuleHandleExW(flags, name.cast(), out) };
    }
    let text = convert!(name, 0);
    unsafe { crate::trace::GetModuleHandleExW(flags, optional(&text), out) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFileMappingA(
    file: Handle,
    security: *const c_void,
    protect: u32,
    high: u32,
    low: u32,
    name: *const u8,
) -> Handle {
    let text = convert!(name, 0);
    unsafe { crate::CreateFileMappingW(file, security, protect, high, low, optional(&text)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteFileA(path: *const u8) -> i32 {
    let path = convert!(path, 0);
    unsafe { crate::DeleteFileW(optional(&path)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEnvironmentVariableA(
    name: *const u8,
    out: *mut u8,
    cap: u32,
) -> u32 {
    let name = convert!(name, 0);
    // Matches the maximum environment block admitted by the process provider.
    let mut value = [0u16; 4096];
    let len = unsafe {
        crate::GetEnvironmentVariableW(optional(&name), value.as_mut_ptr(), value.len() as u32)
    };
    if len == 0 {
        if cap != 0 && !out.is_null() {
            unsafe { out.write(0) };
        }
        return 0;
    }
    if len as usize >= value.len() {
        return len;
    }
    unsafe { copy(&value[..len as usize], out, cap) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExpandEnvironmentStringsA(
    source: *const u8,
    out: *mut u8,
    cap: u32,
) -> u32 {
    let text = convert!(source, 0);
    let needed = unsafe { crate::ExpandEnvironmentStringsW(optional(&text), ptr::null_mut(), 0) };
    if needed == 0 {
        return 0;
    }
    // On Windows 26100 with ACP 1252 the ANSI query and short-buffer
    // paths require one byte beyond the terminated expansion.
    if cap <= needed {
        if cap != 0 && !out.is_null() {
            unsafe { out.write(0) };
        }
        return needed + 1;
    }
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut expanded = Vec::new();
    if expanded.try_reserve_exact(needed as usize).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    expanded.resize(needed as usize, 0);
    let actual = unsafe {
        crate::ExpandEnvironmentStringsW(text.as_ptr(), expanded.as_mut_ptr(), needed)
    };
    if actual == 0 {
        return 0;
    }
    if actual > needed {
        unsafe { SetLastError(122) };
        return 0;
    }
    // Each UTF-16 unit, including each surrogate and the final NUL,
    // produces one byte in this profile.
    for (i, &unit) in expanded[..actual as usize].iter().enumerate() {
        let byte = char::from_u32(u32::from(unit)).map_or(b'?', encode_scalar);
        unsafe { out.add(i).write(byte) };
    }
    actual
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetEnvironmentVariableA(name: *const u8, value: *const u8) -> i32 {
    let name = convert!(name, 0);
    let value = convert!(value, 0);
    unsafe { crate::SetEnvironmentVariableW(optional(&name), optional(&value)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTempPathA(cap: u32, out: *mut u8) -> u32 {
    let mut path = [0u16; 261];
    let len = unsafe { crate::GetTempPathW(path.len() as u32, path.as_mut_ptr()) };
    if len == 0 || len as usize >= path.len() {
        return len;
    }
    unsafe { copy(&path[..len as usize], out, cap) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTempFileNameA(
    dir: *const u8,
    prefix: *const u8,
    id: u32,
    out: *mut u8,
) -> u32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let dir = convert!(dir, 0);
    let prefix = convert!(prefix, 0);
    let mut path = [0u16; 260];
    let value = unsafe {
        crate::GetTempFileNameW(optional(&dir), optional(&prefix), id, path.as_mut_ptr())
    };
    if value != 0 {
        unsafe {
            copy(
                &path[..path.iter().position(|&x| x == 0).unwrap_or(259)],
                out,
                260,
            )
        };
    }
    value
}

#[repr(C)]
pub struct FindDataA {
    attributes: u32,
    creation: crate::FileTime,
    access: crate::FileTime,
    write: crate::FileTime,
    size_high: u32,
    size_low: u32,
    reserved0: u32,
    reserved1: u32,
    name: [u8; 260],
    alternate: [u8; 14],
}
const _: () = {
    assert!(size_of::<FindDataA>() == 320);
    assert!(core::mem::offset_of!(FindDataA, name) == 44);
    assert!(core::mem::offset_of!(FindDataA, alternate) == 304);
};

fn filename<const N: usize>(wide: &[u16; N]) -> [u8; N] {
    let mut bytes = [0; N];
    for (out, byte) in bytes.iter_mut().zip(encoded(wide)) {
        *out = byte;
    }
    bytes
}
impl From<crate::FindDataW> for FindDataA {
    fn from(w: crate::FindDataW) -> Self {
        Self {
            attributes: w.attributes,
            creation: w.creation,
            access: w.access,
            write: w.write,
            size_high: w.size_high,
            size_low: w.size_low,
            reserved0: w.reserved0,
            reserved1: w.reserved1,
            name: filename(&w.name),
            alternate: filename(&w.alternate),
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstFileExA(
    pattern: *const u8,
    level: u32,
    data: *mut c_void,
    search: u32,
    filter: *const c_void,
    flags: u32,
) -> Handle {
    if data.is_null() {
        unsafe { SetLastError(87) };
        return usize::MAX;
    }
    let pattern = convert!(pattern, usize::MAX);
    let mut record = crate::FindDataW::default();
    let h = unsafe {
        crate::FindFirstFileExW(
            optional(&pattern),
            level,
            (&raw mut record).cast(),
            search,
            filter,
            flags,
        )
    };
    if h != usize::MAX {
        unsafe { data.cast::<FindDataA>().write_unaligned(record.into()) };
    }
    h
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindNextFileA(search: Handle, out: *mut FindDataA) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut record = crate::FindDataW::default();
    let ok = unsafe { crate::FindNextFileW(search, &mut record) };
    if ok != 0 {
        unsafe { out.write_unaligned(record.into()) };
    }
    ok
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenFileMappingA(
    access: u32,
    inherit: i32,
    name: *const u8,
) -> Handle {
    let name = convert!(name, 0);
    unsafe { crate::OpenFileMappingW(access, inherit, optional(&name)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFullPathNameA(
    name: *const u8,
    capacity: u32,
    output: *mut u8,
    part: *mut *mut u8,
) -> u32 {
    let text = convert!(name, 0);
    let mut buffer = [0u16; crate::full_path::PATH_LIMIT];
    let mut file = ptr::null_mut();
    unsafe {
        let n = crate::GetFullPathNameW(
            optional(&text),
            buffer.len() as u32,
            buffer.as_mut_ptr(),
            &mut file,
        ) as usize;
        if n == 0 {
            return 0;
        }
        if n >= buffer.len() {
            SetLastError(206);
            return 0;
        }
        let count = copy(&buffer[..n], output, capacity);
        if count != 0 && count < capacity && !part.is_null() {
            part.write(if file.is_null() {
                ptr::null_mut()
            } else {
                let offset = file.offset_from(buffer.as_ptr()) as usize;
                output.add(encoded(&buffer[..offset]).count())
            });
        }
        count
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegOpenKeyExA(
    root: Handle,
    name: *const u8,
    options: u32,
    access: u32,
    result: *mut Handle,
) -> i32 {
    match unsafe { wide(name) } {
        Ok(name) => unsafe { crate::RegOpenKeyExW(root, optional(&name), options, access, result) },
        Err(e) => e as i32,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegEnumKeyExA(
    key: Handle,
    index: u32,
    name: *mut u8,
    count: *mut u32,
    reserved: *mut u32,
    class: *mut u8,
    class_size: *mut u32,
    last_write: *mut u64,
) -> i32 {
    if name.is_null() || count.is_null() || !reserved.is_null() {
        return 87;
    }
    if !class.is_null() || !class_size.is_null() || !last_write.is_null() {
        return 50;
    }
    let mut buffer = [0u16; 513];
    unsafe {
        let status = crate::RegEnumKeyW(key, index, buffer.as_mut_ptr(), buffer.len() as u32);
        if status != 0 {
            return status;
        }
        let n = buffer.iter().position(|&u| u == 0).unwrap();
        let capacity = count.read();
        let length = copy(&buffer[..n], name, capacity);
        if length >= capacity {
            return 234;
        }
        count.write(length);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegQueryValueExA(
    key: Handle,
    name: *const u8,
    reserved: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> i32 {
    if !reserved.is_null() || !data.is_null() && size.is_null() {
        return 87;
    }
    let name = match unsafe { wide(name) } {
        Ok(name) => name,
        Err(e) => return e as i32,
    };
    // Capture once, including embedded NULs. A missing terminator in the
    // stored value is not part of the ANSI byte count either.
    let mut buffer = [0u16; deados_abi::registry::MAX_DATA / 2];
    let mut bytes = core::mem::size_of_val(&buffer) as u32;
    let mut ty = 0;
    unsafe {
        let status = crate::RegQueryValueExW(
            key,
            optional(&name),
            ptr::null_mut(),
            &mut ty,
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        );
        if status != 0 {
            return status;
        }
        copy_registry_value(&buffer, bytes, ty, kind, data, size)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterClassExA(class: *const crate::WindowClass) -> u16 {
    if class.is_null()
        || unsafe { class.cast::<u32>().read() } as usize != size_of::<crate::WindowClass>()
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut value = unsafe { class.read() };
    if value.class_name as usize <= 65535 {
        unsafe { SetLastError(87) };
        return 0;
    }
    let name = convert!(value.class_name.cast(), 0);
    value.class_name = name.as_ptr();
    unsafe { crate::register_class_ex(&value, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateWindowExA(
    ex: u32,
    class: *const u8,
    title: *const u8,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: Handle,
    menu: Handle,
    instance: Handle,
    param: *const c_void,
) -> Handle {
    let name;
    let class = if class as usize <= 65535 {
        class.cast()
    } else {
        name = convert!(class, 0);
        name.as_ptr()
    };
    let caption = convert!(title, 0);
    unsafe {
        crate::CreateWindowExW(
            ex,
            class,
            optional(&caption),
            style,
            x,
            y,
            w,
            h,
            parent,
            menu,
            instance,
            param,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SystemParametersInfoA(
    action: u32,
    param: u32,
    data: *mut c_void,
    flags: u32,
) -> i32 {
    if action == 0x29 {
        return unsafe { crate::forms::ansi_nonclient(param, data) };
    }
    if !matches!(action, 3 | 0x68 | 0x70 | 0x4a | 0x200a | 0x30) {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { crate::forms::SystemParametersInfoW(action, param, data, flags) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileVersionInfoSizeA(path: *const u8, handle: *mut u32) -> u32 {
    let path = convert!(path, 0);
    unsafe { crate::file_version::GetFileVersionInfoSizeW(optional(&path), handle) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileVersionInfoA(
    path: *const u8,
    handle: u32,
    cap: u32,
    out: *mut c_void,
) -> i32 {
    let path = convert!(path, 0);
    unsafe { crate::file_version::GetFileVersionInfoW(optional(&path), handle, cap, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VerQueryValueA(
    block: *const c_void,
    key: *const u8,
    value: *mut *mut c_void,
    len: *mut u32,
) -> i32 {
    let key = convert!(key, 0);
    // Fixed information and translation tables are binary in both encodings.
    if key != [92, 0]
        && !key
            .iter()
            .map(|&u| u as u8)
            .map(|u| u.to_ascii_lowercase())
            .eq(b"\\varfileinfo\\translation\0".iter().copied())
    {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { crate::file_version::VerQueryValueW(block, optional(&key), value, len) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveDirectoryA(path: *const u8) -> i32 {
    let path = convert!(path, 0);
    unsafe { crate::RemoveDirectoryW(optional(&path)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyFileA(source: *const u8, target: *const u8, exclusive: i32) -> i32 {
    let source = convert!(source, 0);
    let target = convert!(target, 0);
    unsafe { crate::files::CopyFileW(optional(&source), optional(&target), exclusive) }
}

unsafe fn copy_registry_value(
    buffer: &[u16],
    bytes: u32,
    ty: u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> i32 {
    unsafe {
        let string = matches!(ty, 1 | 2 | 7);
        if string && bytes & 1 != 0 {
            return 13;
        }
        let units = &buffer[..bytes as usize / 2];
        let length = if string {
            encoded(units).count() as u32
        } else {
            bytes
        };
        if !kind.is_null() {
            kind.write(ty);
        }
        let capacity = if data.is_null() { 0 } else { size.read() };
        if !size.is_null() {
            size.write(length);
        }
        if !data.is_null() {
            if capacity < length {
                return 234;
            }
            if string {
                for (offset, byte) in encoded(units).enumerate() {
                    data.add(offset).write(byte);
                }
            } else {
                ptr::copy_nonoverlapping(buffer.as_ptr().cast(), data, length as usize);
            }
        }
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegEnumValueA(
    key: Handle,
    index: u32,
    name: *mut u8,
    count: *mut u32,
    reserved: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> i32 {
    if name.is_null() || count.is_null() || !reserved.is_null() || !data.is_null() && size.is_null()
    {
        return 87;
    }
    let mut label = [0u16; 513];
    let mut len = label.len() as u32;
    let mut buffer = [0u16; deados_abi::registry::MAX_DATA / 2];
    let mut bytes = core::mem::size_of_val(&buffer) as u32;
    let mut ty = 0;
    unsafe {
        let status = crate::advapi::RegEnumValueW(
            key,
            index,
            label.as_mut_ptr(),
            &mut len,
            reserved,
            &mut ty,
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        );
        if status != 0 {
            return status;
        }
        let text = &label[..len as usize];
        let cap = count.read();
        if encoded(text).count() >= cap as usize {
            return 234;
        }
        count.write(copy(text, name, cap));
        copy_registry_value(&buffer, bytes, ty, kind, data, size)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateNamedPipeA(
    name: *const u8,
    flags: u32,
    mode: u32,
    max: u32,
    out: u32,
    input: u32,
    timeout: u32,
    security: *const deados_bindings::SecurityAttributes,
) -> Handle {
    let name = convert!(name, usize::MAX);
    unsafe {
        crate::channels::CreateNamedPipeW(
            optional(&name),
            flags,
            mode,
            max,
            out,
            input,
            timeout,
            security,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReplaceFileA(
    dest: *const u8,
    source: *const u8,
    backup: *const u8,
    flags: u32,
    exclude: *const c_void,
    reserved: *const c_void,
) -> i32 {
    let dest = convert!(dest, 0);
    let source = convert!(source, 0);
    let backup = convert!(backup, 0);
    unsafe {
        crate::files::ReplaceFileW(
            optional(&dest),
            optional(&source),
            optional(&backup),
            flags,
            exclude,
            reserved,
        )
    }
}
