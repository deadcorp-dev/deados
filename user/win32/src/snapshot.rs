//! Toolhelp process snapshots are retained kernel objects, closed by CloseHandle.
mod legacy;
use crate::{Handle, SetLastError, abi};
use deados_bindings::{ProcessEntry, ntdll::ObjectAttributes};

pub(crate) fn call(op: u64, a: u64, b: u64, c: u64) -> Result<u32, u32> {
    let value = unsafe { crate::arch::service(abi::PROCESS_SNAPSHOT_SERVICE, &[op, a, b, c]) };
    if value >> 32 != 0 {
        Err((value >> 32) as u32)
    } else {
        Ok(value as u32)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle {
    match call(0, u64::from(flags), u64::from(pid), 0) {
        Ok(handle) => handle as Handle,
        Err(error) => {
            unsafe { SetLastError(error) };
            usize::MAX
        }
    }
}

unsafe fn enumerate(snapshot: Handle, entry: *mut ProcessEntry, op: u64) -> i32 {
    if entry.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if unsafe { (*entry).size } < core::mem::size_of::<ProcessEntry>() as u32 {
        unsafe { SetLastError(24) };
        return 0;
    }
    let mut data = abi::ProcessSnapshotEntry {
        pid: 0,
        parent: 0,
        threads: 0,
        priority: 0,
        image: [0; 260],
    };
    match call(op, snapshot as u64, (&raw mut data) as u64, 0) {
        Ok(_) => {
            unsafe {
                entry.write(ProcessEntry {
                    size: core::mem::size_of::<ProcessEntry>() as u32,
                    usage: 0,
                    pid: data.pid,
                    heap: 0,
                    module_id: 0,
                    threads: data.threads,
                    parent_pid: data.parent,
                    base_priority: data.priority,
                    flags: 0,
                    image: data.image,
                });
            }
            1
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32 {
    unsafe { enumerate(snapshot, entry, 1) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32 {
    unsafe { enumerate(snapshot, entry, 2) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle {
    unsafe { open_client(NtOpenProcess, access, inherit, [pid as usize, 0]) }
}

/// CLIENT_ID: UniqueProcess, then UniqueThread.
type ClientId = [usize; 2];
type ClientOpen =
    unsafe extern "system" fn(*mut Handle, u32, *const ObjectAttributes, *const ClientId) -> i32;
crate::ntdll::native! { 0x26;
pub unsafe extern "system" fn NtOpenProcess(
    process: *mut Handle,
    access: u32,
    attributes: *const ObjectAttributes,
    client: *const ClientId,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            process as u64,
            access as u64,
            attributes as u64,
            client as u64,
            0,
            0,
        )
    }
}
}
crate::ntdll::native! { 0x139;
pub unsafe extern "system" fn NtOpenThread(
    thread: *mut Handle,
    access: u32,
    attributes: *const ObjectAttributes,
    client: *const ClientId,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            thread as u64,
            access as u64,
            attributes as u64,
            client as u64,
            0,
            0,
        )
    }
}
}

pub(crate) unsafe fn open_client(
    open: ClientOpen,
    access: u32,
    inherit: i32,
    client: ClientId,
) -> Handle {
    const OBJ_INHERIT: u32 = 2;
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: core::ptr::null_mut(),
        object_name: core::ptr::null(),
        attributes: if inherit != 0 { OBJ_INHERIT } else { 0 },
        security_descriptor: core::ptr::null(),
        security_quality_of_service: core::ptr::null(),
    };
    let mut handle = 0;
    let status = unsafe { open(&mut handle, access, &attributes, &client) };
    if status < 0 {
        unsafe { SetLastError(crate::files::status_error(status)) };
        return 0;
    }
    handle
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemTimes(
    idle: *mut deados_bindings::FileTime,
    kernel: *mut deados_bindings::FileTime,
    user: *mut deados_bindings::FileTime,
) -> i32 {
    let mut times = [0u64; 3];
    let result = unsafe { crate::arch::service(abi::SYSTEM_TIMES_SERVICE, &[times.as_mut_ptr() as u64]) };
    if result != 1 {
        unsafe { SetLastError(998) };
        return 0;
    }
    for (pointer, time) in [idle, kernel, user].into_iter().zip(times) {
        if !pointer.is_null() {
            unsafe {
                pointer.write(deados_bindings::FileTime {
                    low: time as u32,
                    high: (time >> 32) as u32,
                });
            }
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GlobalMemoryStatus(output: *mut deados_bindings::LegacyMemoryStatus) {
    use deados_bindings::{LegacyMemoryStatus, MemoryStatus};
    if output.is_null() {
        unsafe { SetLastError(87) };
        return;
    }
    // Unlike MEMORYSTATUSEX, the caller need not initialize dwLength.
    let mut status: MemoryStatus = unsafe { core::mem::zeroed() };
    status.size = core::mem::size_of::<MemoryStatus>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return;
    }
    let count = |bytes| usize::try_from(bytes).unwrap_or(usize::MAX);
    unsafe {
        output.write(LegacyMemoryStatus {
            size: core::mem::size_of::<LegacyMemoryStatus>() as u32,
            load: status.load,
            total_physical: count(status.total_physical),
            available_physical: count(status.available_physical),
            total_pagefile: count(status.total_pagefile),
            available_pagefile: count(status.available_pagefile),
            total_virtual: count(status.total_virtual),
            available_virtual: count(status.available_virtual),
        });
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GlobalMemoryStatusEx(
    output: *mut deados_bindings::MemoryStatus,
) -> i32 {
    use deados_bindings::MemoryStatus;
    if output.is_null() || unsafe { (*output).size } != core::mem::size_of::<MemoryStatus>() as u32
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut data = [0u64; 6];
    let result = unsafe { crate::arch::service(abi::MEMORY_STATUS_SERVICE, &[data.as_mut_ptr() as u64]) };
    if result != 1 || data[0] == 0 {
        unsafe { SetLastError(31) };
        return 0;
    }
    unsafe {
        output.write(MemoryStatus {
            size: core::mem::size_of::<MemoryStatus>() as u32,
            load: ((data[0].saturating_sub(data[1])) * 100 / data[0]) as u32,
            total_physical: data[0],
            available_physical: data[1],
            total_pagefile: data[2],
            available_pagefile: data[3],
            total_virtual: data[4],
            available_virtual: data[5],
            available_extended_virtual: 0,
        });
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessTimes(
    process: Handle,
    created: *mut deados_bindings::FileTime,
    exited: *mut deados_bindings::FileTime,
    kernel: *mut deados_bindings::FileTime,
    user: *mut deados_bindings::FileTime,
) -> i32 {
    let mut times = [0u64; 4];
    if [created, exited, kernel, user].iter().any(|p| p.is_null()) {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    if let Err(error) = call(4, process as u64, times.as_mut_ptr() as u64, 0) {
        unsafe {
            SetLastError(error);
        }
        return 0;
    }
    for (pointer, time) in [created, exited, kernel, user].into_iter().zip(times) {
        unsafe {
            pointer.write(deados_bindings::FileTime {
                low: time as u32,
                high: (time >> 32) as u32,
            });
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetProcessMemoryInfo(
    process: Handle,
    output: *mut deados_bindings::ProcessMemory,
    size: u32,
) -> i32 {
    use deados_bindings::ProcessMemory;
    // Only PROCESS_MEMORY_COUNTERS is implemented; EX/EX2 have extra output fields.
    if size > core::mem::size_of::<ProcessMemory>() as u32 {
        unsafe {
            SetLastError(50);
        }
        return 0;
    }
    if output.is_null() || size < core::mem::size_of::<ProcessMemory>() as u32 {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    let mut data = [0u64; 9];
    if let Err(error) = call(5, process as u64, data.as_mut_ptr() as u64, 0) {
        unsafe {
            SetLastError(error);
        }
        return 0;
    }
    unsafe {
        output.write(ProcessMemory {
            size: core::mem::size_of::<ProcessMemory>() as u32,
            page_faults: data[0] as u32,
            peak_working_set: data[1] as usize,
            working_set: data[2] as usize,
            peak_paged_pool: data[3] as usize,
            paged_pool: data[4] as usize,
            peak_nonpaged_pool: data[5] as usize,
            nonpaged_pool: data[6] as usize,
            pagefile: data[7] as usize,
            peak_pagefile: data[8] as usize,
        });
    }
    1
}

fn trim_working_set(process: Handle, query_required: bool) -> i32 {
    let status = unsafe {
        crate::arch::service(
            abi::WORKING_SET_SERVICE,
            &[crate::arch::signed(process), u64::from(query_required)],
        )
    };
    if status != 0 {
        unsafe {
            SetLastError(crate::files::status_error(status as i32));
        }
        0
    } else {
        1
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32EmptyWorkingSet(process: Handle) -> i32 {
    trim_working_set(process, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetProcessWorkingSetSize(
    process: Handle,
    min: usize,
    max: usize,
) -> i32 {
    if min == usize::MAX && max == usize::MAX {
        return trim_working_set(process, false);
    }
    unsafe {
        SetLastError(if min == usize::MAX || max == usize::MAX {
            87
        } else {
            50
        });
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn K32GetPerformanceInfo(
    output: *mut deados_bindings::PerformanceInformation,
    size: u32,
) -> i32 {
    use deados_bindings::PerformanceInformation;
    if output.is_null() || size < core::mem::size_of::<PerformanceInformation>() as u32 {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    let mut data = [0u64; 13];
    let result = unsafe { crate::arch::service(abi::PERFORMANCE_INFO_SERVICE, &[data.as_mut_ptr() as u64]) };
    if result != 1 {
        unsafe {
            SetLastError(998);
        }
        return 0;
    }
    unsafe {
        output.write(PerformanceInformation {
            size: core::mem::size_of::<PerformanceInformation>() as u32,
            commit_total: data[0] as usize,
            commit_limit: data[1] as usize,
            commit_peak: data[2] as usize,
            physical_total: data[3] as usize,
            physical_available: data[4] as usize,
            system_cache: data[5] as usize,
            kernel_total: data[6] as usize,
            kernel_paged: data[7] as usize,
            kernel_nonpaged: data[8] as usize,
            page_size: data[9] as usize,
            handle_count: data[10] as u32,
            process_count: data[11] as u32,
            thread_count: data[12] as u32,
        });
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessMemoryInfo(
    process: Handle,
    output: *mut deados_bindings::ProcessMemory,
    size: u32,
) -> i32 {
    unsafe { K32GetProcessMemoryInfo(process, output, size) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessIoCounters(process: Handle, output: *mut [u64; 6]) -> i32 {
    if output.is_null() {
        unsafe { crate::SetLastError(87) };
        return 0;
    }
    // ProcessIoCounters. Leave the caller's counters intact when accounting
    // isn't provided by the kernel.
    let status = unsafe {
        crate::ntdll::NtQueryInformationProcess(
            process,
            2,
            output.cast(),
            48,
            core::ptr::null_mut(),
        )
    };
    if status < 0 {
        unsafe { crate::SetLastError(crate::files::status_error(status)) };
        return 0;
    }
    1
}

#[repr(C)]
pub struct ThreadEntry {
    size: u32,
    usage: u32,
    tid: u32,
    pid: u32,
    priority: i32,
    delta: i32,
    flags: u32,
}
const _: () = {
    assert!(size_of::<ThreadEntry>() == 28);
    assert!(core::mem::offset_of!(ThreadEntry, priority) == 16);
};
unsafe fn enumerate_thread(snapshot: Handle, out: *mut ThreadEntry, op: u64) -> i32 {
    let mut entry = abi::ThreadSnapshotEntry {
        tid: 0,
        pid: 0,
        priority: 0,
    };
    let size = size_of::<ThreadEntry>() as u32;
    let error = if out.is_null() {
        87
    } else if unsafe { (*out).size } < size {
        24
    } else {
        match call(op, snapshot as u64, (&raw mut entry) as u64, 0) {
            Ok(_) => {
                unsafe {
                    out.write(ThreadEntry {
                        size,
                        usage: 0,
                        tid: entry.tid,
                        pid: entry.pid,
                        priority: entry.priority,
                        delta: 0,
                        flags: 0,
                    })
                };
                return 1;
            }
            Err(e) => e,
        }
    };
    unsafe { SetLastError(error) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Thread32First(snapshot: Handle, out: *mut ThreadEntry) -> i32 {
    unsafe { enumerate_thread(snapshot, out, 48) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Thread32Next(snapshot: Handle, out: *mut ThreadEntry) -> i32 {
    unsafe { enumerate_thread(snapshot, out, 49) }
}
