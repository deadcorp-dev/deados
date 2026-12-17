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
            crate::arch::signed(handle),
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
    set_thread_mask(thread, mask, false)
}

pub(crate) fn set_thread_mask(thread: crate::Handle, mask: usize, group: bool) -> usize {
    let mut previous = 0u64;
    if affinity(if group { 3 } else { 2 }, thread, mask, (&raw mut previous) as usize) {
        previous as usize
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

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLargePageMinimum() -> usize {
    // The user VM owner only admits ordinary pages.
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessGroupAffinity(
    process: crate::Handle,
    count: *mut u16,
    groups: *mut u16,
) -> i32 {
    if count.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let (mut current, mut system) = (0, 0);
    if unsafe { GetProcessAffinityMask(process, &mut current, &mut system) } == 0 {
        return 0;
    }
    unsafe {
        let capacity = count.read();
        count.write(1);
        if capacity == 0 || groups.is_null() {
            SetLastError(if capacity == 0 { 122 } else { 87 });
            return 0;
        }
        groups.write(0);
    }
    1
}

// The session reports a single NUMA node containing the same active
// processors as RelationNumaNode in GetLogicalProcessorInformationEx.
#[repr(C)]
pub struct ProcessorNumber {
    group: u16,
    number: u8,
    reserved: u8,
}
#[repr(C)]
pub struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}
const _: () = {
    assert!(
        size_of::<ProcessorNumber>() == 4 && core::mem::offset_of!(ProcessorNumber, number) == 2
    );
    assert!(size_of::<GroupAffinity>() == size_of::<usize>() + 8);
    assert!(core::mem::offset_of!(GroupAffinity, group) == size_of::<usize>());
};
fn invalid_processor() -> i32 {
    unsafe { SetLastError(87) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentProcessorNumberEx(output: *mut ProcessorNumber) {
    if output.is_null() {
        invalid_processor();
        return;
    }
    unsafe {
        output.write(ProcessorNumber {
            group: 0,
            number: GetCurrentProcessorNumber() as u8,
            reserved: 0,
        });
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumaHighestNodeNumber(node: *mut u32) -> i32 {
    if node.is_null() {
        return invalid_processor();
    }
    unsafe {
        node.write(0);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumaProcessorNode(cpu: u8, node: *mut u8) -> i32 {
    if node.is_null() {
        return invalid_processor();
    }
    if u32::from(cpu) >= unsafe { GetActiveProcessorCount(0) } {
        unsafe {
            node.write(u8::MAX);
        }
        return invalid_processor();
    }
    unsafe {
        node.write(0);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumaProcessorNodeEx(
    cpu: *const ProcessorNumber,
    node: *mut u16,
) -> i32 {
    if node.is_null() || cpu.is_null() {
        return invalid_processor();
    }
    let cpu = unsafe { cpu.read() };
    if cpu.group != 0 || u32::from(cpu.number) >= unsafe { GetActiveProcessorCount(0) } {
        unsafe {
            node.write(u16::MAX);
        }
        return invalid_processor();
    }
    unsafe {
        node.write(0);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumaNodeProcessorMask(node: u8, mask: *mut u64) -> i32 {
    if node != 0 || mask.is_null() {
        return invalid_processor();
    }
    unsafe {
        mask.write((1u64 << GetActiveProcessorCount(0)) - 1);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetNumaNodeProcessorMaskEx(
    node: u16,
    out: *mut GroupAffinity,
) -> i32 {
    if node != 0 || out.is_null() {
        return invalid_processor();
    }
    unsafe {
        out.write(GroupAffinity {
            mask: (1usize << GetActiveProcessorCount(0)) - 1,
            group: 0,
            reserved: [0; 3],
        });
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPhysicallyInstalledSystemMemory(kib: *mut u64) -> i32 {
    // SMBIOS type 17 information is not exported by the boot handoff.
    // Usable memory in GlobalMemoryStatusEx cannot substitute for DIMM sizes.
    unsafe {
        SetLastError(if kib.is_null() { 87 } else { 50 });
    }
    0
}
