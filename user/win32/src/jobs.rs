//! Single-level jobs. Translate the native pointer-width limit structures
//! to the kernel's process-independent counters and membership list.
use crate::{Handle, SetLastError, arch, ntdll, process};
use core::{mem::offset_of, ptr};
use deados_abi::JobSnapshot;
use deados_bindings::kernel32::SecurityAttributes;
#[repr(C, align(8))]
struct Limits {
    times: [u64; 2],
    flags: u32,
    minimum: usize,
    maximum: usize,
    active: u32,
    affinity: usize,
    class: u32,
    scheduling: u32,
}
#[repr(C)]
struct Extended {
    basic: Limits,
    io: [u64; 6],
    memory: [usize; 4],
}
/// JOBOBJECT_ASSOCIATE_COMPLETION_PORT.
#[repr(C)]
struct Association {
    key: usize,
    port: Handle,
}
#[repr(C)]
struct Accounting {
    total: [u64; 2],
    period: [u64; 2],
    faults: u32,
    processes: u32,
    active: u32,
    terminated: u32,
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<Limits>() == if wide { 64 } else { 48 });
    assert!(size_of::<Extended>() == if wide { 144 } else { 112 });
    assert!(offset_of!(Limits, active) == if wide { 40 } else { 28 });
    assert!(size_of::<Accounting>() == 48);
    assert!(offset_of!(Accounting, processes) == 36);
    assert!(size_of::<JobSnapshot>() == 160);
    assert!(offset_of!(Extended, memory) == if wide { 112 } else { 96 });
};
fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}
fn service(op: u64, h: Handle, arg: u64, extra: u64) -> Option<u32> {
    let s = unsafe { ntdll::invoke(deados_abi::JOB_SERVICE, op, h as u64, arg, extra, 0, 0) };
    if s < 0 {
        fail(if s as u32 == 0xc0000044 {
            1816
        } else {
            crate::files::status_error(s)
        });
        None
    } else {
        Some(s as u32)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateJobObjectW(
    attributes: *const SecurityAttributes,
    name: *const u16,
) -> Handle {
    let mut inherit = false;
    if let Some(a) = unsafe { attributes.as_ref() } {
        if a.length as usize != size_of::<SecurityAttributes>() {
            return fail(87) as usize;
        }
        if !a.descriptor.is_null() {
            return fail(50) as usize;
        }
        inherit = a.inherit != 0
    }
    let len = if name.is_null() {
        0
    } else {
        let Some(v) = (unsafe { process::units(name, 259) }) else {
            return fail(87) as usize;
        };
        v.len()
    };
    let Some(value) = service(0, name as usize, len as u64, inherit as u64) else {
        return 0;
    };
    unsafe { SetLastError(if value & 1 != 0 { 183 } else { 0 }) };
    (value & !1) as usize
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32 {
    service(1, job, arch::signed(process), 0).is_some() as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TerminateJobObject(job: Handle, status: u32) -> i32 {
    service(4, job, status as u64, 0).is_some() as i32
}
fn size(class: u32) -> Option<usize> {
    Some(match class {
        1 => size_of::<Accounting>(),
        2 => size_of::<Limits>(),
        3 => 8 + size_of::<usize>(),
        4 => 4,
        9 => size_of::<Extended>(),
        _ => return None,
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetInformationJobObject(
    job: Handle,
    class: u32,
    data: *const u8,
    len: u32,
) -> i32 {
    if class == 4 {
        if data.is_null() {
            return fail(87);
        }
        if len != 4 {
            return fail(24);
        }
        let ui = unsafe { data.cast::<u32>().read_unaligned() };
        return service(6, job, u64::from(ui), 0).is_some() as i32;
    }
    if class == 7 {
        if len as usize != size_of::<Association>() {
            return fail(24);
        }
        if data.is_null() {
            return fail(998);
        }
        let v = unsafe { data.cast::<Association>().read_unaligned() };
        return service(9, job, v.port as u64, v.key as u64).is_some() as i32;
    }
    if !matches!(class, 2 | 9) || data.is_null() {
        return fail(87);
    }
    if size(class) != Some(len as usize) {
        return fail(24);
    }
    let flags = unsafe {
        data.add(offset_of!(Limits, flags))
            .cast::<u32>()
            .read_unaligned()
    };
    let active = if flags & 8 != 0 {
        unsafe {
            data.add(offset_of!(Limits, active))
                .cast::<u32>()
                .read_unaligned()
        }
    } else {
        0
    };
    if class == 9 {
        let cap = if flags & 0x100 != 0 {
            unsafe {
                data.add(offset_of!(Extended, memory))
                    .cast::<usize>()
                    .read_unaligned() as u64
            }
        } else {
            0
        };
        return service(5, job, u64::from(flags) | (u64::from(active) << 32), cap).is_some() as i32;
    }
    if flags & 0x500 != 0 {
        return fail(87);
    }
    service(3, job, flags as u64, active as u64).is_some() as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryInformationJobObject(
    job: Handle,
    class: u32,
    out: *mut u8,
    len: u32,
    returned: *mut u32,
) -> i32 {
    let Some(mut bytes) = size(class) else {
        return fail(87);
    };
    if out.is_null() {
        return fail(87);
    }
    if (len as usize) < bytes || (class != 3 && len as usize != bytes) {
        return fail(24);
    }
    if class == 4 {
        let Some(ui) = service(7, job, 0, 0) else {
            return 0;
        };
        unsafe {
            out.cast::<u32>().write_unaligned(ui);
            if !returned.is_null() {
                returned.write(4)
            }
        }
        return 1;
    }
    let mut v = JobSnapshot::default();
    if service(2, job, (&raw mut v) as u64, 0).is_none() {
        return 0;
    }
    unsafe {
        ptr::write_bytes(out, 0, bytes);
        match class {
            1 => out.cast::<Accounting>().write_unaligned(Accounting {
                total: v.time,
                period: v.time,
                faults: v.faults,
                processes: v.total,
                active: v.active,
                terminated: v.terminated,
            }),
            2 | 9 => {
                out.add(offset_of!(Limits, flags))
                    .cast::<u32>()
                    .write_unaligned(v.flags);
                out.add(offset_of!(Limits, active))
                    .cast::<u32>()
                    .write_unaligned(v.limit);
                if class == 9 {
                    out.add(offset_of!(Extended, memory))
                        .cast::<[usize; 4]>()
                        .write_unaligned([
                            v.process_memory.min(usize::MAX as u64) as usize,
                            0,
                            v.peak_process as usize,
                            v.peak_job.min(usize::MAX as u64) as usize,
                        ]);
                }
            }
            3 => {
                let count = ((len as usize - 8) / size_of::<usize>()).min(v.active as usize);
                out.cast::<[u32; 2]>()
                    .write_unaligned([v.active, count as u32]);
                for (i, pid) in v.pids[..count].iter().enumerate() {
                    out.add(8)
                        .cast::<usize>()
                        .add(i)
                        .write_unaligned(*pid as usize)
                }
                bytes = 8 + count * size_of::<usize>();
                if count < v.active as usize {
                    return fail(234);
                }
            }
            _ => return fail(87),
        }
        if !returned.is_null() {
            returned.write_unaligned(bytes as u32)
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsProcessInJob(
    process: Handle,
    job: Handle,
    member: *mut i32,
) -> i32 {
    if member.is_null() {
        return fail(87);
    }
    let Some(value) = service(8, job, arch::signed(process), 0) else {
        return 0;
    };
    unsafe { member.write(value as i32) }
    1
}

// The job service only has a create-or-open operation. It cannot safely
// implement a lookup without creating an object on a miss.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenJobObjectW(
    _access: u32,
    _inherit: i32,
    name: *const u16,
) -> Handle {
    fail(if name.is_null() { 87 } else { 50 }) as Handle
}
