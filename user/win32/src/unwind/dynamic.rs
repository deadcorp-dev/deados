//! AMD64 function tables are owned by the registering program. The table
//! must remain readable and unchanged until RtlDeleteFunctionTable.
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive};
use core::{mem::size_of, slice};
use deados_bindings::{RuntimeFunction, SrwLock};
#[derive(Clone, Copy)]
struct Table {
    address: usize,
    count: usize,
    base: u64,
    end: u64,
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
        });
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlDeleteFunctionTable(ptr: *mut RuntimeFunction) -> u8 {
    locked(|list| {
        let Some(slot) = list
            .iter_mut()
            .find(|e| e.is_some_and(|t| t.address == ptr.addr()))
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
            let rva = (pc - table.base) as u32;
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
