//! Active rows belong to a thread. Suspended fibers retain a row with no thread.
//! Never call client code with the table locked.
mod fiber;
use crate::*;
use core::{ffi::c_void, ptr};
use deados_bindings::SrwLock;
pub use fiber::*;
const SLOTS: usize = 128;
// Cover all 56 desktop scheduler slots, with headroom for suspended fibers.
const ROWS: usize = 64;
type Callback = unsafe extern "system" fn(*mut c_void);
#[derive(Clone, Copy)]
struct Row {
    tid: u32,
    fiber: usize,
    deleting: bool,
    values: [usize; SLOTS],
}
const EMPTY: Row = Row {
    tid: 0,
    fiber: 0,
    deleting: false,
    values: [0; SLOTS],
};
struct State {
    // Some(None) denotes a live slot without a cleanup callback.
    slots: [Option<Option<Callback>>; SLOTS],
    rows: [Row; ROWS],
}
static mut TABLE: State = State {
    slots: [None; SLOTS],
    rows: [EMPTY; ROWS],
};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
fn with_table<T>(f: impl FnOnce(&mut State) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let result = f(&mut *(&raw mut TABLE));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        result
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsThreadAFiber() -> i32 {
    i32::from(fiber::current() != 0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlsAlloc(
    callback: Option<unsafe extern "system" fn(*mut c_void)>,
) -> u32 {
    with_table(|s| {
        for index in 1..SLOTS {
            if s.slots[index].is_none() {
                s.slots[index] = Some(callback);
                return index as u32;
            }
        }
        unsafe { SetLastError(8) };
        u32::MAX
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlsGetValue(index: u32) -> *mut c_void {
    let value = lookup(index);
    // On build 26100 a thread with no FLS data yet reports invalid parameter.
    unsafe { SetLastError(if value.is_some() { 0 } else { 87 }) };
    value.map_or(ptr::null_mut(), |n| n as *mut c_void)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlsGetValue2(index: u32) -> *mut c_void {
    // Preserve last error even for an invalid index (26100).
    lookup(index).map_or(ptr::null_mut(), |n| n as *mut c_void)
}

fn lookup(index: u32) -> Option<usize> {
    let index = index as usize;
    let tid = unsafe { GetCurrentThreadId() };
    with_table(|s| {
        s.slots.get(index)?.as_ref()?;
        Some(s.rows.iter().find(|r| r.tid == tid)?.values[index])
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlsSetValue(index: u32, value: *mut c_void) -> i32 {
    let index = index as usize;
    let tid = unsafe { GetCurrentThreadId() };
    with_table(|s| {
        if !matches!(s.slots.get(index), Some(Some(_))) {
            unsafe { SetLastError(87) };
            return 0;
        }
        let Some(i) = s
            .rows
            .iter()
            .position(|r| r.tid == tid)
            .or_else(|| s.rows.iter().position(|r| r.tid == 0 && r.fiber == 0))
        else {
            unsafe { SetLastError(8) };
            return 0;
        };
        s.rows[i].tid = tid;
        s.rows[i].values[index] = value as usize;
        1
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlsFree(index: u32) -> i32 {
    let index = index as usize;
    let mut values = [0; ROWS];
    let callback = with_table(|s| {
        let callback = s.slots.get_mut(index)?.take()?;
        for (row, dst) in s.rows.iter_mut().zip(&mut values) {
            *dst = core::mem::take(&mut row.values[index]);
        }
        Some(callback)
    });
    match callback {
        None => {
            unsafe { SetLastError(87) };
            return 0;
        }
        Some(Some(call)) => {
            for value in values {
                if value != 0 {
                    unsafe { call(value as *mut c_void) };
                }
            }
        }
        _ => {}
    }
    1
}

pub(crate) fn detach() {
    let tid = unsafe { GetCurrentThreadId() };
    let active = fiber::current();
    destroy(tid, active);
    if active != 0 {
        unsafe { fiber::release_active(active) };
    }
}

fn destroy(tid: u32, fiber: usize) {
    // Clear each value before invoking user code, so a recursive free
    // cannot run the destructor twice for the same value.
    for i in 1..SLOTS {
        let call = with_table(|s| {
            let callback = s.slots[i]??;
            let row = s
                .rows
                .iter_mut()
                .find(|r| r.tid == tid && r.fiber == fiber)?;
            let value = core::mem::take(&mut row.values[i]);
            (value != 0).then_some((callback, value))
        });
        if let Some((callback, value)) = call {
            unsafe { callback(value as *mut c_void) };
        }
    }
    with_table(|s| {
        if let Some(row) = s.rows.iter_mut().find(|r| r.tid == tid && r.fiber == fiber) {
            *row = EMPTY;
        }
    });
}
