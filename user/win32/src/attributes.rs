//! Caller-owned opaque process attribute lists. Values are borrowed until
//! deletion. Process creation must reject any policy it cannot honor.
use crate::{Handle, SetLastError};
use core::{ffi::c_void, ptr};

const MARK: usize = 0x41545452;
const PARENT: usize = 0x20000;
const HANDLES: usize = 0x20002;
const GROUP_AFFINITY: usize = 0x30003;
const MITIGATION: usize = 0x20007;
const CHILD: usize = 0x2000e;
const JOBS: usize = 0x2000d;
#[repr(C)]
#[derive(Clone, Copy)]
struct Attribute {
    key: usize,
    value: *const c_void,
    bytes: usize,
}
#[repr(C)]
pub struct List {
    valid: usize,
    capacity: usize,
    used: usize,
    #[cfg(target_pointer_width = "32")]
    reserved: [u32; 2],
}
const _: () = {
    assert!(size_of::<Attribute>() == 3 * size_of::<usize>());
    assert!(
        size_of::<List>()
            == if cfg!(target_pointer_width = "64") {
                24
            } else {
                20
            }
    );
};
fn fail(e: u32) -> i32 {
    unsafe { SetLastError(e) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeProcThreadAttributeList(
    list: *mut List,
    count: u32,
    flags: u32,
    size: *mut usize,
) -> i32 {
    if flags != 0 || count > 31 || size.is_null() {
        return fail(87);
    }
    let need = size_of::<List>() + count as usize * size_of::<Attribute>();
    let small = list.is_null() || unsafe { size.read() } < need;
    unsafe { size.write(need) }
    if small {
        return fail(122);
    }
    if !list.is_aligned() {
        return fail(87);
    }
    unsafe {
        list.write(List {
            valid: MARK,
            capacity: count as usize,
            used: 0,
            #[cfg(target_pointer_width = "32")]
            reserved: [0; 2],
        })
    }
    1
}
unsafe fn contents<'a>(list: *const List) -> Result<&'a [Attribute], u32> {
    if list.is_null() || !list.is_aligned() {
        return Err(87);
    }
    let l = unsafe { &*list };
    if l.valid != MARK || l.capacity > 31 || l.used > l.capacity {
        return Err(87);
    }
    Ok(unsafe { core::slice::from_raw_parts(list.add(1).cast(), l.used) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UpdateProcThreadAttribute(
    list: *mut List,
    flags: u32,
    key: usize,
    value: *const c_void,
    bytes: usize,
    old: *mut c_void,
    returned: *mut usize,
) -> i32 {
    if flags != 0 || value.is_null() || !old.is_null() || !returned.is_null() {
        return fail(87);
    }
    let Ok(items) = (unsafe { contents(list) }) else {
        return fail(87);
    };
    if items.len() == unsafe { (*list).capacity } {
        return fail(31);
    }
    let length = match key {
        PARENT => bytes == size_of::<Handle>(),
        GROUP_AFFINITY => bytes == size_of::<crate::thread_information::GroupAffinity>(),
        HANDLES | JOBS => bytes != 0 && bytes % size_of::<Handle>() == 0,
        MITIGATION => matches!(bytes, 4 | 8 | 16),
        CHILD => bytes == 4,
        _ => return fail(50),
    };
    if !length {
        return fail(24);
    }
    if items.iter().any(|e| e.key == key) {
        return fail(698);
    }
    unsafe {
        list.add(1)
            .cast::<Attribute>()
            .add(items.len())
            .write(Attribute { key, value, bytes });
        (*list).used += 1;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteProcThreadAttributeList(list: *mut List) {
    if unsafe { contents(list) }.is_ok() {
        unsafe {
            ptr::write_bytes(
                list.cast::<u8>(),
                0,
                size_of::<List>() + (*list).used * size_of::<Attribute>(),
            )
        }
    }
}
/// Capture the borrowed GROUP_AFFINITY before a new thread can run.
pub(crate) unsafe fn thread_mask(list: *const List) -> Result<usize, u32> {
    use crate::thread_information::GroupAffinity;
    if list.is_null() {
        return Ok(0);
    }
    let items = unsafe { contents(list) }?;
    let [item] = items else {
        return if items.is_empty() { Ok(0) } else { Err(50) };
    };
    if item.key != GROUP_AFFINITY {
        return Err(50);
    }
    if item.value.is_null() || item.bytes != size_of::<GroupAffinity>() {
        return Err(87);
    }
    let group = unsafe { item.value.cast::<GroupAffinity>().read_unaligned() };
    if group.group != 0 || group.reserved != [0; 3] || group.mask == 0 {
        return Err(87);
    }
    Ok(group.mask)
}

pub(crate) unsafe fn validate(
    list: *const List,
    options: &mut deados_abi::SpawnOptions,
) -> Result<u32, u32> {
    if list.is_null() {
        return Ok(0);
    }
    let mut child_policy = 0;
    for item in unsafe { contents(list) }? {
        if item.value.is_null() {
            return Err(87);
        }
        match item.key {
            HANDLES if item.bytes != 0 && item.bytes % size_of::<Handle>() == 0 => {
                let count = item.bytes / size_of::<Handle>();
                if count > options.handles.len() || options.handle_count != 0 {
                    return Err(50);
                }
                for index in 0..count {
                    let raw = unsafe { item.value.cast::<Handle>().add(index).read_unaligned() };
                    let value = u32::try_from(raw).map_err(|_| 6u32)?;
                    if value & 3 != 0 || (value != 0 && options.handles[..index].contains(&value)) {
                        return Err(6);
                    }
                    options.handles[index] = value;
                }
                // Do not filter null entries. On build 26100 a mixed list
                // preserves STARTF_USESTDHANDLES values but transfers no objects.
                // A zero count would instead request unrestricted inheritance.
                if options.handles[..count].iter().all(|&value| value == 0) {
                    return Err(87);
                }
                options.handle_count = count as u32;
            }
            JOBS if item.bytes == size_of::<Handle>() => {
                let raw = unsafe { item.value.cast::<Handle>().read_unaligned() };
                options.job = u32::try_from(raw).map_err(|_| 6u32)?;
                if options.job == 0 {
                    return Err(6);
                }
            }
            PARENT if item.bytes == size_of::<Handle>() => {
                let parent = unsafe { item.value.cast::<Handle>().read_unaligned() };
                let pid = unsafe { crate::process_images::GetProcessId(parent) };
                if pid == 0 {
                    return Err(6);
                }
                if pid != unsafe { crate::GetCurrentProcessId() } {
                    return Err(50);
                }
            }
            MITIGATION if matches!(item.bytes, 4 | 8 | 16) => {
                // Both ABIs enforce DEP and run without user shadow stacks.
                // Accept only requests satisfied by that fixed configuration.
                const DEP_ENABLE: u64 = 1;
                const CET_USER_SHADOW_STACKS_ALWAYS_OFF: u64 = 2 << 28;
                let first = if item.bytes == 4 {
                    u64::from(unsafe { item.value.cast::<u32>().read_unaligned() })
                } else {
                    unsafe { item.value.cast::<u64>().read_unaligned() }
                };
                let second = if item.bytes == 16 {
                    unsafe { item.value.cast::<u64>().add(1).read_unaligned() }
                } else {
                    0
                };
                if first & !DEP_ENABLE != 0
                    || !matches!(second, 0 | CET_USER_SHADOW_STACKS_ALWAYS_OFF)
                {
                    return Err(50);
                }
            }
            CHILD if item.bytes == 4 => {
                child_policy = unsafe { item.value.cast::<u32>().read_unaligned() };
                // No override or secure-process exceptions in this profile.
                if child_policy > 1 {
                    return Err(50);
                }
            }
            _ => return Err(50),
        }
    }
    Ok(child_policy)
}
