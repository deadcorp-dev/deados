//! The kernel publishes the admitted processor population through its
//! read-only KUSER_SHARED_DATA mapping. DeadOS currently has one group.
use crate::SetLastError;

const SHARED_DATA: usize = 0x7ffe0000;
const ACTIVE_PROCESSOR_COUNT: usize = 0x3c0;
const ACTIVE_GROUP_COUNT: usize = 0x3c4;
const ALL_PROCESSOR_GROUPS: u16 = 0xffff;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetActiveProcessorGroupCount() -> u16 {
    // SAFETY: every desktop process has this documented read-only OS page.
    unsafe { ((SHARED_DATA + ACTIVE_GROUP_COUNT) as *const u8).read_volatile() as u16 }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetActiveProcessorCount(group_number: u16) -> u32 {
    // The initial platform has one group (maximum 16 admitted processors).
    if group_number != 0 && group_number != ALL_PROCESSOR_GROUPS {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { ((SHARED_DATA + ACTIVE_PROCESSOR_COUNT) as *const u32).read_volatile() }
}

/// Snapshot of the CPU that executed this call, including an AP. The
/// query needs no executive owner or remote user buffer.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentProcessorNumber() -> u32 {
    unsafe { crate::ntdll::invoke(deados_abi::CURRENT_PROCESSOR_SERVICE, 0, 0, 0, 0, 0, 0) as u32 }
}

fn affinity(op: u64, handle: crate::Handle, a: usize, b: usize) -> bool {
    let status = unsafe {
        crate::ntdll::invoke(
            deados_abi::AFFINITY_SERVICE,
            op,
            handle as u64,
            a as u64,
            b as u64,
            0,
            0,
        )
    };
    if status != 0 {
        unsafe { SetLastError(crate::files::status_error(status)) };
    }
    status == 0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessAffinityMask(
    process: crate::Handle,
    process_mask: *mut usize,
    system_mask: *mut usize,
) -> i32 {
    i32::from(affinity(
        0,
        process,
        process_mask as usize,
        system_mask as usize,
    ))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetProcessAffinityMask(process: crate::Handle, mask: usize) -> i32 {
    i32::from(affinity(1, process, mask, 0))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadAffinityMask(thread: crate::Handle, mask: usize) -> usize {
    let mut previous = 0usize;
    if affinity(2, thread, mask, (&raw mut previous) as usize) {
        previous
    } else {
        0
    }
}
