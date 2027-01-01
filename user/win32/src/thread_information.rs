//! Thread queries, including saved contexts of suspended threads.
use crate::{Handle, SetLastError, arch, ntdll};
use core::ptr;
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
fn request(op: u64, h: Handle, arg: u64, extra: u64) -> Option<u32> {
    let status = unsafe {
        ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            op,
            arch::signed(h),
            arg,
            extra,
            0,
            0,
        )
    };
    if status < 0 {
        fail(crate::files::status_error(status));
        None
    } else {
        Some(status as u32)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenThread(access: u32, inherit: i32, id: u32) -> Handle {
    use crate::snapshot::{NtOpenThread, open_client};
    unsafe { open_client(NtOpenThread, access, inherit, [0, id as usize]) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadId(thread: Handle) -> u32 {
    request(18, thread, 0, 0).unwrap_or_default()
}
#[repr(C)]
pub struct GroupAffinity {
    pub(crate) mask: usize,
    pub(crate) group: u16,
    pub(crate) reserved: [u16; 3],
}
const _: () = assert!(size_of::<GroupAffinity>() == size_of::<usize>() + 8);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadGroupAffinity(
    thread: Handle,
    group: *mut GroupAffinity,
) -> i32 {
    if group.is_null() {
        return fail(87);
    }
    let mut mask = 0u64;
    if request(19, thread, (&raw mut mask) as u64, 0).is_none() {
        return 0;
    }
    unsafe {
        group.write(GroupAffinity {
            mask: mask as usize,
            group: 0,
            reserved: [0; 3],
        })
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadTimes(
    thread: Handle,
    created: *mut u64,
    exited: *mut u64,
    kernel: *mut u64,
    user: *mut u64,
) -> i32 {
    let output = [created, exited, kernel, user];
    if output.iter().any(|v| v.is_null()) {
        return fail(87);
    }
    let mut times = [0u64; 4];
    if request(20, thread, times.as_mut_ptr() as u64, 0).is_none() {
        return 0;
    }
    for (p, value) in output.into_iter().zip(times) {
        unsafe { p.write_unaligned(value) }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadPriorityBoost(thread: Handle, disabled: *mut i32) -> i32 {
    if disabled.is_null() {
        return fail(87);
    }
    let Some(value) = request(21, thread, 0, 0) else {
        return 0;
    };
    unsafe { disabled.write(value as i32) }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadPriorityBoost(thread: Handle, disabled: i32) -> i32 {
    request(22, thread, (disabled != 0) as u64, 0).is_some() as i32
}

unsafe fn context(thread: Handle, out: *mut u8, compat: bool) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    // Copy only the requested classes. Debug registers and extended
    // processor state have no saved backing in this profile.
    let (machine, offset, allowed) = if compat {
        (0x10000, 0, 0x2f)
    } else {
        (0x100000, 48, 15)
    };
    let flags = unsafe { out.add(offset).cast::<u32>().read_unaligned() };
    if flags & !allowed != machine {
        return fail(87);
    }
    let mut data = [0u8; 1232];
    let op = if compat { 24 } else { 23 };
    if request(op, thread, data.as_mut_ptr() as u64, 0).is_none() {
        return 0;
    }
    let copy = |class: u32, begin: usize, end: usize| {
        if flags & class != 0 {
            unsafe {
                ptr::copy_nonoverlapping(data.as_ptr().add(begin), out.add(begin), end - begin)
            }
        }
    };
    if compat {
        copy(1, 180, 204);
        copy(2, 156, 180);
        copy(4, 140, 156);
        copy(8, 28, 140);
        copy(32, 204, 716);
    } else {
        copy(1, 56, 58);
        copy(1, 66, 72);
        copy(1, 152, 160);
        copy(1, 248, 256);
        copy(2, 120, 152);
        copy(2, 160, 248);
        copy(4, 58, 66);
        copy(8, 52, 56);
        copy(8, 256, 768);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadContext(thread: Handle, out: *mut u8) -> i32 {
    unsafe { context(thread, out, cfg!(target_arch = "x86")) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Wow64GetThreadContext(thread: Handle, out: *mut u8) -> i32 {
    unsafe { context(thread, out, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryThreadCycleTime(h: Handle, out: *mut u64) -> i32 {
    if out.is_null() {
        return fail(87);
    }
    request(27, h, out as u64, 0).is_some() as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadInformation(
    thread: Handle,
    class: u32,
    value: *const u32,
    size: u32,
) -> i32 {
    if class != 0 || size != 4 || value.is_null() {
        return fail(87);
    }
    request(28, thread, u64::from(unsafe { value.read_unaligned() }), 0).is_some() as i32
}

// The Windows build used as a reference returns HRESULT_FROM_NT even
// on success. Preserve the underlying status instead of mapping twice.
type Description = [u16; deados_abi::THREAD_DESCRIPTION_UNITS];
fn description(op: u64, h: Handle, name: &mut Description) -> i32 {
    let status = unsafe {
        ntdll::invoke(
            deados_abi::THREAD_SERVICE,
            op,
            arch::signed(h),
            name.as_mut_ptr() as u64,
            0,
            0,
            0,
        )
    };
    status | 0x10000000
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadDescription(h: Handle, src: *const u16) -> i32 {
    if src.is_null() {
        return 0x80070057u32 as i32;
    }
    let mut name = [0; deados_abi::THREAD_DESCRIPTION_UNITS];
    for i in 0..name.len() {
        name[i] = unsafe { src.add(i).read_unaligned() };
        if name[i] == 0 {
            return description(29, h, &mut name);
        }
    }
    0x8007007au32 as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetThreadDescription(h: Handle, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return 0x80070057u32 as i32;
    }
    unsafe { out.write(ptr::null_mut()) };
    let mut name = [0; deados_abi::THREAD_DESCRIPTION_UNITS];
    let status = description(30, h, &mut name);
    if status < 0 {
        return status;
    }
    let Some(n) = name.iter().position(|&c| c == 0) else {
        return 0x8007000du32 as i32;
    };
    let p = unsafe { crate::LocalAlloc(0, (n + 1) * 2) } as *mut u16;
    if p.is_null() {
        return 0x8007000eu32 as i32;
    }
    unsafe {
        ptr::copy_nonoverlapping(name.as_ptr(), p, n + 1);
        out.write(p);
    }
    status
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadGroupAffinity(
    thread: Handle,
    requested: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let Some(value) = (unsafe { requested.as_ref() }) else {
        return fail(87);
    };
    if value.group != 0 || value.reserved != [0; 3] {
        return fail(87);
    }
    let old = crate::processors::set_thread_mask(thread, value.mask, true);
    if old == 0 {
        return 0;
    }
    if !previous.is_null() {
        unsafe {
            previous.write(GroupAffinity {
                mask: old,
                group: 0,
                reserved: [0; 3],
            })
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessIdOfThread(thread: Handle) -> u32 {
    request(32, thread, 0, 0).unwrap_or_default()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadIdealProcessor(thread: Handle, index: u32) -> u32 {
    // The scheduler implements hard affinity only. Never pin a thread for a hint.
    if request(18, thread, 0, 0).is_some() {
        fail(if index > usize::BITS { 87 } else { 50 });
    }
    u32::MAX
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadContext(_thread: Handle, _context: *const u8) -> i32 {
    // Saved contexts are read-only.
    fail(50)
}
