//! Toolhelp ANSI records and PSAPI share the same retained process snapshot.
use super::*;
use deados_bindings::ProcessEntryA;

unsafe fn ansi(snapshot: Handle, out: *mut ProcessEntryA, op: u64) -> i32 {
    unsafe {
        if out.is_null() || (*out).size < size_of::<ProcessEntryA>() as u32 {
            SetLastError(24);
            return 0;
        }
        let mut e: ProcessEntry = core::mem::zeroed();
        e.size = size_of::<ProcessEntry>() as u32;
        if enumerate(snapshot, &mut e, op) == 0 {
            return 0;
        }
        let mut image = [0; 260];
        let len = e.image.iter().position(|&v| v == 0).unwrap_or(259);
        crate::ansi::copy(&e.image[..len], image.as_mut_ptr(), 260);
        out.write(ProcessEntryA {
            size: size_of::<ProcessEntryA>() as u32,
            usage: e.usage,
            pid: e.pid,
            heap: e.heap,
            module_id: e.module_id,
            threads: e.threads,
            parent_pid: e.parent_pid,
            base_priority: e.base_priority,
            flags: e.flags,
            image,
        });
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Process32First(snapshot: Handle, out: *mut ProcessEntryA) -> i32 {
    unsafe { ansi(snapshot, out, 1) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Process32Next(snapshot: Handle, out: *mut ProcessEntryA) -> i32 {
    unsafe { ansi(snapshot, out, 2) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumProcesses(ids: *mut u32, bytes: u32, used: *mut u32) -> i32 {
    unsafe {
        if used.is_null() || (bytes >= 4 && ids.is_null()) {
            SetLastError(87);
            return 0;
        }
        let snapshot = CreateToolhelp32Snapshot(2, 0);
        if snapshot == usize::MAX {
            return 0;
        }
        let mut e: ProcessEntry = core::mem::zeroed();
        e.size = size_of::<ProcessEntry>() as u32;
        let mut n = 0;
        let mut error = 0;
        while n < bytes / 4 {
            if enumerate(snapshot, &mut e, if n == 0 { 1 } else { 2 }) == 0 {
                error = crate::GetLastError();
                break;
            }
            ids.add(n as usize).write(e.pid);
            n += 1;
        }
        crate::CloseHandle(snapshot);
        if !matches!(error, 0 | 18) {
            SetLastError(error);
            return 0;
        }
        used.write(n * 4);
        1
    }
}
