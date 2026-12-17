//! AMD64 function tables are owned by the registering program. The table
//! and published entries must stay readable and unchanged until deletion.
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive};
use core::{mem::size_of, slice};
use deados_bindings::{RuntimeFunction, SrwLock};
#[derive(Clone, Copy)]
struct Table {
    address: usize,
    count: usize,
    base: u64,
    end: u64,
    capacity: usize,
    // Zero denotes a fixed registration. Opaque keys never alias a reused slot.
    key: usize,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
type Tables = [Option<Table>; 128];
static mut TABLES: Tables = [None; 128];
fn locked<T>(f: impl FnOnce(&mut Tables) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut TABLES));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlAddFunctionTable(
    ptr: *mut RuntimeFunction,
    count: u32,
    base: u64,
) -> u8 {
    if ptr.is_null() || !ptr.is_aligned() || count == 0 {
        return 0;
    }
    let count = count as usize;
    let size = count * size_of::<RuntimeFunction>();
    if ptr.addr().checked_add(size).is_none() {
        return 0;
    }
    let data = unsafe { slice::from_raw_parts(ptr.cast::<u8>(), size) };
    if deados_pe::unwind::find(data, 0).is_err() {
        return 0;
    }
    let Some(end) = base.checked_add(unsafe { (*ptr.add(count - 1)).end } as u64) else {
        return 0;
    };
    locked(|list| {
        let Some(slot) = list.iter_mut().find(|e| e.is_none()) else {
            return 0;
        };
        *slot = Some(Table {
            address: ptr.addr(),
            count,
            base,
            end,
            capacity: count,
            key: 0,
        });
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlDeleteFunctionTable(ptr: *mut RuntimeFunction) -> u8 {
    locked(|list| {
        let Some(slot) = list
            .iter_mut()
            .find(|e| e.is_some_and(|t| t.key == 0 && t.address == ptr.addr()))
        else {
            return 0;
        };
        *slot = None;
        1
    })
}
pub(super) fn find(pc: u64) -> Option<(u64, *mut RuntimeFunction)> {
    locked(|list| {
        for table in list.iter().flatten() {
            if !(table.base..table.end).contains(&pc) {
                continue;
            }
            let Ok(rva) = u32::try_from(pc - table.base) else {
                continue;
            };
            let ptr = table.address as *mut RuntimeFunction;
            let data = unsafe { slice::from_raw_parts(ptr, table.count) };
            let i = data.partition_point(|entry| entry.end <= rva);
            if data.get(i).is_some_and(|entry| entry.begin <= rva) {
                return Some((table.base, unsafe { ptr.add(i) }));
            }
        }
        None
    })
}

// Only inspect the published prefix. The caller may still be constructing
// entries between count and capacity.
unsafe fn valid_prefix(table: &Table, count: usize) -> bool {
    if count == 0 {
        return true;
    }
    let bytes = count * size_of::<RuntimeFunction>();
    // SAFETY: the registering caller supplies this initialized prefix. The
    // alignment, capacity and address extent were checked at registration.
    let data = unsafe { slice::from_raw_parts(table.address as *const u8, bytes) };
    let entries = table.address as *const RuntimeFunction;
    // SAFETY: count is nonzero and the published prefix is readable.
    let last = unsafe { (*entries.add(count - 1)).end };
    u64::from(last) <= table.end - table.base && deados_pe::unwind::find(data, 0).is_ok()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlAddGrowableFunctionTable(
    output: *mut usize,
    ptr: *mut RuntimeFunction,
    count: u32,
    capacity: u32,
    base: u64,
    end: u64,
) -> u32 {
    use core::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    const INVALID: u32 = 0xc000000d;
    const NO_MEMORY: u32 = 0xc0000017;
    if output.is_null()
        || !output.is_aligned()
        || ptr.is_null()
        || !ptr.is_aligned()
        || count > capacity
        || capacity == 0
        || base >= end
        || ptr
            .addr()
            .checked_add(capacity as usize * size_of::<RuntimeFunction>())
            .is_none()
    {
        return INVALID;
    }
    let mut table = Table {
        address: ptr.addr(),
        count: count as usize,
        capacity: capacity as usize,
        base,
        end,
        key: 0,
    };
    if !unsafe { valid_prefix(&table, table.count) } {
        return INVALID;
    }
    locked(|list| {
        let Some(slot) = list.iter_mut().find(|e| e.is_none()) else {
            return NO_MEMORY;
        };
        let Ok(key) = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        else {
            return NO_MEMORY;
        };
        table.key = key;
        *slot = Some(table);
        // SAFETY: the caller supplies a writable pointer-sized output.
        unsafe { output.write(key) };
        0
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlGrowFunctionTable(key: usize, count: u32) {
    locked(|list| {
        let Some(table) = list.iter_mut().flatten().find(|t| key != 0 && t.key == key) else {
            return;
        };
        let count = count as usize;
        if count > table.count && count <= table.capacity && unsafe { valid_prefix(table, count) } {
            table.count = count;
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlDeleteGrowableFunctionTable(key: usize) {
    locked(|list| {
        if let Some(slot) = list
            .iter_mut()
            .find(|e| e.is_some_and(|t| key != 0 && t.key == key))
        {
            *slot = None;
        }
    })
}
