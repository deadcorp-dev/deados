//! Process and module queries share the kernel's loader catalogue. Toolhelp
//! owns a frozen copy and PSAPI reads the live catalogue on each call.
use crate::{Handle, SetLastError, arch, snapshot::call};
use core::{
    mem::{offset_of, size_of},
    ptr,
};
use deados_abi::ModuleSnapshotEntry;

fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}

unsafe fn query(op: u64, h: Handle, dest: *mut u32) -> i32 {
    if dest.is_null() {
        return fail(87);
    }
    match call(op, arch::signed(h), 0, 0) {
        Ok(value) => {
            unsafe { dest.write(value) };
            1
        }
        Err(e) => fail(e),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessId(h: Handle) -> u32 {
    call(8, arch::signed(h), 0, 0).unwrap_or_else(|e| fail(e) as u32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessHandleCount(h: Handle, out: *mut u32) -> i32 {
    unsafe { query(9, h, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWow64Process(h: Handle, out: *mut i32) -> i32 {
    unsafe { query(10, h, out.cast()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWow64Process2(h: Handle, process: *mut u16, native: *mut u16) -> i32 {
    if process.is_null() {
        return fail(87);
    }
    let mut wow = 0;
    if unsafe { IsWow64Process(h, &mut wow) } == 0 {
        return 0;
    }
    unsafe {
        process.write(if wow != 0 { 0x14c } else { 0 });
        if !native.is_null() {
            native.write(0x8664);
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CheckRemoteDebuggerPresent(h: Handle, out: *mut i32) -> i32 {
    unsafe { query(13, h, out.cast()) }
}

#[repr(C)]
pub struct ModuleEntry<T = u16> {
    size: u32,
    id: u32,
    pid: u32,
    global: u32,
    process: u32,
    base: usize,
    bytes: u32,
    module: Handle,
    name: [T; 256],
    path: [T; 260],
}
#[repr(C)]
pub struct ModuleInfo {
    base: usize,
    bytes: u32,
    entry: usize,
}
const _: () = {
    assert!(size_of::<ModuleInfo>() == size_of::<usize>() * 3);
    assert!(offset_of!(ModuleInfo, entry) == size_of::<usize>() * 2);
    assert!(offset_of!(ModuleEntry<u8>, name) == offset_of!(ModuleEntry, name));
    assert!(offset_of!(ModuleEntry<u8>, path) == offset_of!(ModuleEntry, name) + 256);
    assert!(size_of::<ModuleEntry<u8>>() == if cfg!(target_pointer_width = "64") { 568 } else { 548 });
    assert!(
        offset_of!(ModuleEntry, name)
            == if cfg!(target_pointer_width = "64") {
                48
            } else {
                32
            }
    );
    assert!(
        size_of::<ModuleEntry>()
            == if cfg!(target_pointer_width = "64") {
                1080
            } else {
                1064
            }
    );
};
pub(crate) fn image(op: u64, h: u64, base: Handle) -> Result<ModuleSnapshotEntry, u32> {
    let mut entry = ModuleSnapshotEntry {
        pid: 0,
        base: 0,
        entry: 0,
        usage: 0,
        bytes: 0,
        path: [0; 512],
    };
    call(op, h, (&raw mut entry) as u64, base as u64)?;
    Ok(entry)
}
fn path(m: &ModuleSnapshotEntry) -> &[u16] {
    &m.path[..m.path.iter().position(|v| *v == 0).unwrap_or(m.path.len())]
}
fn wide_field(text: &[u16], field: &mut [u16]) {
    let n = text.len().min(field.len() - 1);
    field[..n].copy_from_slice(&text[..n]);
}

fn ansi_field(text: &[u16], field: &mut [u8]) {
    let capacity = field.len() - 1;
    for (byte, ch) in field[..capacity].iter_mut().zip(char::decode_utf16(text.iter().copied())) {
        *byte = ch.map_or(b'?', crate::nls::codepage::encode_scalar);
    }
}

unsafe fn enumerate<T: Copy + Default>(
    op: u64,
    h: Handle,
    out: *mut ModuleEntry<T>,
    copy: fn(&[u16], &mut [T]),
) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    let size = unsafe { (*out).size };
    // On NT build 26100 ANSI callers may supply a larger record. Reject
    // short records before advancing the shared snapshot cursor.
    if size_of::<T>() == 1 {
        if size < size_of::<ModuleEntry<u8>>() as u32 {
            return fail(if op == 6 { 87 } else { 13 });
        }
    } else if size != size_of::<ModuleEntry>() as u32 {
        return fail(24);
    }
    let m = match image(op, h as u64, 0) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let mut v = ModuleEntry {
        size,
        id: 1,
        pid: m.pid,
        // The Windows 26100 startup image reports a pinned count.
        global: m.usage as u32,
        process: m.usage as u32,
        base: m.base as usize,
        bytes: m.bytes,
        module: m.base as usize,
        name: [T::default(); 256],
        path: [T::default(); 260],
    };
    let full = path(&m);
    let name = full.rsplit(|c| *c == 92).next().unwrap_or_default();
    copy(name, &mut v.name);
    copy(full, &mut v.path);
    unsafe { out.write(v) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Module32FirstW(h: Handle, out: *mut ModuleEntry) -> i32 {
    unsafe { enumerate(6, h, out, wide_field) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Module32NextW(h: Handle, out: *mut ModuleEntry) -> i32 {
    unsafe { enumerate(7, h, out, wide_field) }
}

// TlHelp32.h uses unsuffixed names for the single-byte entry points.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Module32First(h: Handle, out: *mut ModuleEntry<u8>) -> i32 {
    unsafe { enumerate(6, h, out, ansi_field) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Module32Next(h: Handle, out: *mut ModuleEntry<u8>) -> i32 {
    unsafe { enumerate(7, h, out, ansi_field) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumProcessModules(
    h: Handle,
    out: *mut Handle,
    bytes: u32,
    required: *mut u32,
) -> i32 {
    unsafe { K32EnumProcessModules(h, out, bytes, required) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32EnumProcessModules(
    h: Handle,
    out: *mut Handle,
    bytes: u32,
    required: *mut u32,
) -> i32 {
    let capacity = bytes as usize / size_of::<Handle>();
    if required.is_null() || capacity != 0 && out.is_null() {
        return fail(998);
    }
    let mut bases = [0u64; deados_abi::PROCESS_MODULE_CAPACITY];
    let count = match call(
        11,
        arch::signed(h),
        bases.as_mut_ptr() as u64,
        bases.len() as u64,
    ) {
        Ok(n) => n as usize,
        Err(e) => return fail(e),
    };
    if count > bases.len() {
        return fail(299);
    }
    unsafe { required.write((count * size_of::<Handle>()) as u32) };
    for (i, p) in bases.iter().enumerate().take(count.min(capacity)) {
        unsafe { out.add(i).write(*p as Handle) }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetModuleInformation(
    h: Handle,
    base: Handle,
    out: *mut ModuleInfo,
    bytes: u32,
) -> i32 {
    if bytes < size_of::<ModuleInfo>() as u32 {
        return fail(122);
    }
    if out.is_null() {
        return fail(998);
    }
    let m = match image(15, arch::signed(h), base) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    unsafe {
        out.write(ModuleInfo {
            base: m.base as usize,
            bytes: m.bytes,
            entry: m.entry as usize,
        })
    };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetModuleFileNameExW(
    h: Handle,
    base: Handle,
    out: *mut u16,
    count: u32,
) -> u32 {
    unsafe { file_name(12, h, base, out, count) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetMappedFileNameW(
    h: Handle,
    address: Handle,
    out: *mut u16,
    count: u32,
) -> u32 {
    unsafe { file_name(14, h, address, out, count) }
}
unsafe fn file_name(op: u64, h: Handle, base: Handle, out: *mut u16, count: u32) -> u32 {
    if count == 0 || out.is_null() {
        return fail(87) as u32;
    }
    let m = match image(op, arch::signed(h), base) {
        Ok(v) => v,
        Err(e) => return fail(e) as u32,
    };
    unsafe { module_name_wide(path(&m), out, count) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleBaseNameW(
    h: Handle,
    base: Handle,
    out: *mut u16,
    count: u32,
) -> u32 {
    if count == 0 {
        return 0;
    }
    if out.is_null() {
        return fail(87) as u32;
    }
    let m = match image(12, arch::signed(h), base) {
        Ok(v) => v,
        Err(e) => return fail(e) as u32,
    };
    unsafe { module_name_wide(base_name(&m), out, count) }
}

fn base_name(m: &ModuleSnapshotEntry) -> &[u16] {
    path(m).rsplit(|c| *c == 92).next().unwrap_or_default()
}

unsafe fn module_name_wide(text: &[u16], out: *mut u16, count: u32) -> u32 {
    let n = text.len().min(count as usize - 1);
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), out, n);
        out.add(n).write(0)
    };
    count.min(text.len() as u32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlPcToFileHeader(pc: usize, out: *mut usize) -> usize {
    let base = crate::modules::request(deados_abi::ModuleRequest {
        operation: 11,
        name: pc as u64,
        ..Default::default()
    })
    .unwrap_or(0);
    if !out.is_null() {
        unsafe { out.write(base) }
    }
    base
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryFullProcessImageNameW(
    h: Handle,
    flags: u32,
    out: *mut u16,
    count: *mut u32,
) -> i32 {
    if flags > 1 || count.is_null() {
        return fail(87);
    }
    let info = match image(17 + u64::from(flags), arch::signed(h), 0) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let name = path(&info);
    if unsafe { count.read() } <= name.len() as u32 {
        return fail(122);
    }
    if out.is_null() {
        return fail(87);
    }
    unsafe {
        ptr::copy_nonoverlapping(name.as_ptr(), out, name.len());
        out.add(name.len()).write(0);
        count.write(name.len() as u32)
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryFullProcessImageNameA(
    h: Handle,
    flags: u32,
    out: *mut u8,
    count: *mut u32,
) -> i32 {
    if count.is_null() {
        return fail(87);
    }
    let mut name = [0u16; 513];
    let mut n = name.len() as u32;
    if unsafe { QueryFullProcessImageNameW(h, flags, name.as_mut_ptr(), &mut n) } == 0 {
        return 0;
    }
    let cap = unsafe { count.read() };
    let result = unsafe { crate::ansi::copy(&name[..n as usize], out, cap) };
    if result > cap {
        return fail(122);
    }
    if result == 0 {
        return 0;
    }
    unsafe { count.write(result) }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryProcessCycleTime(h: Handle, out: *mut u64) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    match call(19, arch::signed(h), out as u64, 0) {
        Ok(_) => 1,
        Err(e) => fail(e),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ProcessIdToSessionId(pid: u32, out: *mut u32) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    match call(20, pid as u64, 0, 0) {
        Ok(n) => {
            unsafe { out.write(n) };
            1
        }
        Err(e) => fail(e),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn WTSGetActiveConsoleSessionId() -> u32 {
    // Single console session published in KUSER_SHARED_DATA.
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32EnumProcessModulesEx(
    h: Handle,
    out: *mut Handle,
    bytes: u32,
    required: *mut u32,
    filter: u32,
) -> i32 {
    if cfg!(target_pointer_width = "64") && filter > 3 {
        return fail(87);
    }
    // WoW64 callers use EnumProcessModules semantics. Each catalogue
    // currently contains a single machine type.
    if cfg!(target_pointer_width = "64") && matches!(filter & 3, 1 | 2) {
        let mut wow = 0;
        if unsafe { IsWow64Process(h, &mut wow) } == 0 {
            return 0;
        }
        if (filter & 3 == 1) != (wow != 0) {
            let mut ignored = 0;
            if unsafe { K32EnumProcessModules(h, ptr::null_mut(), 0, &mut ignored) } == 0 {
                return 0;
            }
            if required.is_null() {
                return fail(998);
            }
            unsafe { required.write(0) };
            return 1;
        }
    }
    unsafe { K32EnumProcessModules(h, out, bytes, required) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleFileNameExW(
    process: Handle,
    base: Handle,
    out: *mut u16,
    count: u32,
) -> u32 {
    unsafe { K32GetModuleFileNameExW(process, base, out, count) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleInformation(
    h: Handle,
    base: Handle,
    out: *mut ModuleInfo,
    bytes: u32,
) -> i32 {
    unsafe { K32GetModuleInformation(h, base, out, bytes) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleFileNameExA(
    h: Handle,
    base: Handle,
    out: *mut u8,
    count: u32,
) -> u32 {
    if count == 0 || out.is_null() {
        return fail(87) as u32;
    }
    let m = match image(12, arch::signed(h), base) {
        Ok(v) => v,
        Err(e) => return fail(e) as u32,
    };
    unsafe { module_name_ansi(path(&m), out, count) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleBaseNameA(
    h: Handle,
    base: Handle,
    out: *mut u8,
    count: u32,
) -> u32 {
    if count == 0 || out.is_null() {
        return fail(87) as u32;
    }
    let m = match image(12, arch::signed(h), base) {
        Ok(v) => v,
        Err(e) => return fail(e) as u32,
    };
    unsafe { module_name_ansi(base_name(&m), out, count) }
}

unsafe fn module_name_ansi(text: &[u16], out: *mut u8, count: u32) -> u32 {
    let mut len = 0u32;
    for ch in char::decode_utf16(text.iter().copied()) {
        if len == count - 1 {
            unsafe { out.add(len as usize).write(0) };
            return count;
        }
        let byte = ch.map_or(b'?', crate::nls::codepage::encode_scalar);
        unsafe { out.add(len as usize).write(byte) };
        len += 1;
    }
    unsafe { out.add(len as usize).write(0) };
    len
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetProcessImageFileNameW(
    h: Handle,
    out: *mut u16,
    mut size: u32,
) -> u32 {
    if unsafe { QueryFullProcessImageNameW(h, 1, out, &mut size) } == 0 {
        0
    } else {
        size
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetModuleFileNameExA(
    h: Handle,
    base: Handle,
    out: *mut u8,
    count: u32,
) -> u32 {
    unsafe { GetModuleFileNameExA(h, base, out, count) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetModuleBaseNameA(
    h: Handle,
    base: Handle,
    out: *mut u8,
    count: u32,
) -> u32 {
    unsafe { GetModuleBaseNameA(h, base, out, count) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetModuleBaseNameW(
    h: Handle,
    base: Handle,
    out: *mut u16,
    count: u32,
) -> u32 {
    unsafe { GetModuleBaseNameW(h, base, out, count) }
}
