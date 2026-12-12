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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsProcessorFeaturePresent(feature: u32) -> i32 {
    const PROCESSOR_FEATURES: usize = 0x274;
    if feature >= 64 {
        return 0;
    }
    let table = (SHARED_DATA + PROCESSOR_FEATURES) as *const u8;
    i32::from(unsafe { table.add(feature as usize).read_volatile() } != 0)
}

fn system_info(native: bool) -> deados_bindings::SystemInfo {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::__cpuid;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::__cpuid;

    let processors = unsafe { GetActiveProcessorCount(0) };
    // CPUID.01H display family/model include the extended fields on AMD64.
    let signature = __cpuid(1).eax;
    let family = (signature >> 8) & 15;
    let level = family
        + if family == 15 {
            (signature >> 20) & 255
        } else {
            0
        };
    let mut model = (signature >> 4) & 15;
    if matches!(family, 6 | 15) {
        model |= (signature >> 12) & 0xf0;
    }
    let amd64 = native || cfg!(target_pointer_width = "64");
    deados_bindings::SystemInfo {
        architecture: if amd64 { 9 } else { 0 },
        reserved: 0,
        page_size: 4096,
        minimum_address: 0x10000,
        maximum_address: if amd64 {
            0x7fff_fffe_ffffu64 as usize
        } else {
            0x7ffe_ffff
        },
        active_mask: (1usize << processors) - 1,
        processors,
        processor_type: if amd64 { 8664 } else { 586 },
        allocation_granularity: 65536,
        level: level as u16,
        revision: ((model << 8) | (signature & 15)) as u16,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemInfo(output: *mut deados_bindings::SystemInfo) {
    unsafe { output.write(system_info(false)) };
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNativeSystemInfo(output: *mut deados_bindings::SystemInfo) {
    unsafe { output.write(system_info(true)) };
}
