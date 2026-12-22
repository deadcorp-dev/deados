//! Windows logical processor relationships over the single admitted group.
//! Derive sharing from APIC IDs in Windows processor-number order. Limits
//! are the kernel's 16 online xAPIC CPUs and a homogeneous CPUID profile.
use crate::{SetLastError, snapshot::call};
#[cfg(target_arch = "x86")]
use core::arch::x86::{__cpuid, __cpuid_count};
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::{__cpuid, __cpuid_count};
use core::ptr;
const ALL: u32 = 0xffff;
const WORD: usize = size_of::<usize>();
const BASIC: usize = if WORD == 8 { 32 } else { 24 };
const AFFINITY: usize = WORD + 8;
const _: () = {
    assert!(32 + AFFINITY == if WORD == 8 { 48 } else { 44 });
    assert!(40 + AFFINITY == if WORD == 8 { 56 } else { 52 });
};

fn width(count: u32) -> u32 {
    u32::BITS - count.saturating_sub(1).leading_zeros()
}

fn topology(max: u32) -> (u32, u32) {
    let logical = if __cpuid(1).edx & (1 << 28) != 0 {
        (__cpuid(1).ebx >> 16) & 255
    } else {
        1
    };
    for leaf in [0x1f, 11] {
        if max < leaf {
            continue;
        }
        let (mut smt, mut package) = (0, 0);
        for i in 0..8 {
            let d = __cpuid_count(leaf, i);
            if d.ebx & 65535 == 0 {
                break;
            }
            if (d.ecx >> 8) & 255 == 1 {
                smt = d.eax & 31
            }
            package = package.max(d.eax & 31);
        }
        if package != 0 {
            return (smt, package);
        }
    }
    let cores = if max >= 4 {
        let d = __cpuid_count(4, 0);
        if d.eax & 31 != 0 {
            (d.eax >> 26) + 1
        } else {
            logical
        }
    } else {
        logical
    };
    (width(logical / cores.max(1)), width(logical))
}

fn groups(ids: &[u8], shift: u32, mut emit: impl FnMut(usize)) {
    let mut left = (1usize << ids.len()) - 1;
    while left != 0 {
        let id = u32::from(ids[left.trailing_zeros() as usize]) >> shift;
        let mut mask = 0;
        for (i, &other) in ids.iter().enumerate() {
            if u32::from(other) >> shift == id {
                mask |= 1usize << i
            }
        }
        left &= !mask;
        emit(mask)
    }
}

#[derive(Default, Clone, Copy)]
struct Cache {
    level: u8,
    ways: u8,
    line: u16,
    size: u32,
    kind: u32,
}
fn caches(max: u32, mut emit: impl FnMut(u32, Cache)) {
    let leaf = if __cpuid(0x80000000).eax >= 0x8000001d && __cpuid(0x80000001).ecx & (1 << 22) != 0
    {
        0x8000001d
    } else if max >= 4 {
        4
    } else {
        return;
    };
    for i in 0..32 {
        let d = __cpuid_count(leaf, i);
        let kind = match d.eax & 31 {
            1 => 2,
            2 => 1,
            3 => 0,
            _ => break,
        };
        let ways = (d.ebx >> 22) + 1;
        let line = (d.ebx & 4095) + 1;
        let partitions = ((d.ebx >> 12) & 1023) + 1;
        let size = (u64::from(ways) * u64::from(line) * u64::from(partitions))
            .saturating_mul(u64::from(d.ecx) + 1);
        let Ok(size) = u32::try_from(size) else {
            continue;
        };
        emit(
            width(((d.eax >> 14) & 4095) + 1),
            Cache {
                level: ((d.eax >> 5) & 7) as u8,
                ways: if d.eax & 512 != 0 {
                    255
                } else {
                    ways.min(255) as u8
                },
                line: line as u16,
                size,
                kind,
            },
        )
    }
}

fn emit_records(ids: &[u8], filter: u32, extended: bool, mut write: impl FnMut(&[u8])) {
    let max = __cpuid(0).eax;
    let (core_shift, package_shift) = topology(max);
    let all = (1usize << ids.len()) - 1;
    let mut emit = |relation: u32, mask: usize, c: Cache| {
        let mut bytes = [0u8; 80];
        let (data, len) = if extended {
            let (at, n) = match relation {
                2 => (40, 40 + AFFINITY),
                4 => (72, 72 + WORD),
                _ => (32, 32 + AFFINITY),
            };
            bytes[..4].copy_from_slice(&relation.to_le_bytes());
            bytes[4..8].copy_from_slice(&(n as u32).to_le_bytes());
            bytes[at..at + WORD].copy_from_slice(&mask.to_le_bytes());
            if relation == 4 {
                // MaximumGroupCount, ActiveGroupCount, then PROCESSOR_GROUP_INFO.
                bytes[8] = 1;
                bytes[10] = 1;
                bytes[32] = ids.len() as u8;
                bytes[33] = ids.len() as u8;
            } else {
                bytes[at - 2] = 1;
            }
            (8, n)
        } else {
            bytes[..WORD].copy_from_slice(&mask.to_le_bytes());
            bytes[WORD..WORD + 4].copy_from_slice(&relation.to_le_bytes());
            (BASIC - 16, BASIC)
        };
        if relation == 0 {
            bytes[data] = u8::from(mask.count_ones() > 1)
        }
        if relation == 2 {
            bytes[data] = c.level;
            bytes[data + 1] = c.ways;
            bytes[data + 2..data + 4].copy_from_slice(&c.line.to_le_bytes());
            bytes[data + 4..data + 8].copy_from_slice(&c.size.to_le_bytes());
            bytes[data + 8..data + 12].copy_from_slice(&c.kind.to_le_bytes());
        }
        write(&bytes[..len]);
    };
    for r in [3, 0, 2, 1, 4] {
        if filter != ALL && r != filter {
            continue;
        }
        match r {
            3 => groups(ids, package_shift, |mask| emit(3, mask, Cache::default())),
            0 => groups(ids, core_shift, |mask| emit(0, mask, Cache::default())),
            2 => caches(max, |shift, c| groups(ids, shift, |mask| emit(2, mask, c))),
            1 => emit(1, all, Cache::default()),
            4 if extended => emit(4, all, Cache::default()),
            _ => (),
        }
    }
}

fn fail(e: u32) -> i32 {
    unsafe { SetLastError(e) };
    0
}
unsafe fn query(relation: u32, extended: bool, out: *mut u8, size: *mut u32) -> i32 {
    if size.is_null() || relation > 4 && relation != ALL {
        return fail(87);
    }
    let mut ids = [0u8; 16];
    let count = match call(16, ids.as_mut_ptr() as u64, 0, 0) {
        Ok(n @ 1..=16) => n as usize,
        Ok(_) => return fail(50),
        Err(e) => return fail(e),
    };
    let ids = &ids[..count];
    let mut bytes = 0;
    emit_records(ids, relation, extended, |entry| bytes += entry.len());
    let capacity = unsafe { size.read() };
    unsafe { size.write(bytes as u32) };
    if bytes == 0 {
        return fail(50);
    }
    if out.is_null() || (capacity as usize) < bytes {
        return fail(122);
    }
    let mut offset = 0;
    emit_records(ids, relation, extended, |entry| {
        if offset + entry.len() <= bytes {
            unsafe { ptr::copy_nonoverlapping(entry.as_ptr(), out.add(offset), entry.len()) };
        }
        offset += entry.len();
    });
    if offset != bytes {
        return fail(122);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLogicalProcessorInformation(out: *mut u8, size: *mut u32) -> i32 {
    unsafe { query(ALL, false, out, size) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLogicalProcessorInformationEx(
    relation: u32,
    out: *mut u8,
    size: *mut u32,
) -> i32 {
    unsafe { query(relation, true, out, size) }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct CpuSet {
    size: u32,
    kind: u32,
    id: u32,
    group: u16,
    logical: u8,
    core: u8,
    cache: u8,
    node: u8,
    efficiency: u8,
    flags: u8,
    reserved: u32,
    tag: u64,
}
const _: () = {
    assert!(size_of::<CpuSet>() == 32);
    assert!(core::mem::offset_of!(CpuSet, logical) == 14);
    assert!(core::mem::offset_of!(CpuSet, tag) == 24);
};

fn group_indices(ids: &[u8], shift: u32) -> [u8; 16] {
    let mut out = [0; 16];
    let mut index = 0;
    groups(ids, shift, |mask| {
        for (i, dst) in out.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                *dst = index;
            }
        }
        index += 1;
    });
    out
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemCpuSetInformation(
    buffer: *mut CpuSet,
    size: u32,
    returned: *mut u32,
    process: crate::Handle,
    flags: u32,
) -> i32 {
    if returned.is_null() || flags != 0 {
        return fail(87);
    }
    if process != 0 && unsafe { crate::process_images::GetProcessId(process) } == 0 {
        return 0;
    }
    let mut ids = [0u8; 16];
    let count = match call(16, ids.as_mut_ptr() as u64, 0, 0) {
        Ok(n @ 1..=16) => n as usize,
        Ok(_) => return fail(50),
        Err(e) => return fail(e),
    };
    let bytes = (count * size_of::<CpuSet>()) as u32;
    unsafe { returned.write(bytes) };
    if size < bytes {
        return fail(122);
    }
    if buffer.is_null() {
        return fail(87);
    }
    let ids = &ids[..count];
    let max = __cpuid(0).eax;
    let (core_shift, package_shift) = topology(max);
    let mut last = (0, package_shift);
    caches(max, |shift, cache| {
        if cache.level > last.0 {
            last = (cache.level, shift);
        }
    });
    let cores = group_indices(ids, core_shift);
    let caches = group_indices(ids, last.1);
    // Single homogeneous group. CPU set IDs are stable for the boot.
    for i in 0..count {
        unsafe {
            buffer.add(i).write_unaligned(CpuSet {
                size: size_of::<CpuSet>() as u32,
                id: u32::from(ids[i]),
                logical: i as u8,
                core: cores[i],
                cache: caches[i],
                ..CpuSet::default()
            });
        }
    }
    1
}
