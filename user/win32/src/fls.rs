//! A row holds the FLS values of one thread or suspended fiber. Rows are
//! allocated on first use, published in the running thread's TEB FlsData
//! field and reused after their owner retires. Never call client code with
//! the table locked.
mod fiber;
use crate::{
    arch::{offsets::TEB_FLS_DATA, teb_word},
    *,
};
use core::{ffi::c_void, ptr};
use deados_bindings::SrwLock;
use fiber::write_tib;
pub use fiber::*;
const SLOTS: usize = 128;
// Covers every live desktop thread, with headroom for suspended fibers.
const ROWS: usize = 1024;
// FlsFree takes values in batches and runs their callbacks unlocked.
const BATCH: usize = 64;
type Callback = unsafe extern "system" fn(*mut c_void);
#[derive(Clone, Copy)]
enum Slot {
    Free,
    Live(Option<Callback>),
    // FlsFree is running callbacks. The index is not yet reusable.
    Freeing(Option<Callback>),
}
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
    slots: [Slot; SLOTS],
    // Rows are never removed, so the first `count` entries are allocated.
    rows: [*mut Row; ROWS],
    count: usize,
}
impl State {
    fn rows(&mut self) -> impl Iterator<Item = &mut Row> + '_ {
        self.rows[..self.count]
            .iter()
            .map(|&row| unsafe { &mut *row })
    }
    fn live(&self, index: usize) -> bool {
        matches!(self.slots.get(index), Some(Slot::Live(_)))
    }
}
static mut TABLE: State = State {
    slots: [Slot::Free; SLOTS],
    rows: [ptr::null_mut(); ROWS],
    count: 0,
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

/// The row of the thread's running fiber, or null before its first use.
fn active() -> *mut Row {
    teb_word(TEB_FLS_DATA) as *mut Row
}

/// Claim a retired row for an owner, or allocate one. Returns null when the
/// heap or the table is exhausted.
fn attach(tid: u32, fiber: usize) -> *mut Row {
    let claim = |s: &mut State| {
        let row = s.rows().find(|r| r.tid == 0 && r.fiber == 0)?;
        row.tid = tid;
        row.fiber = fiber;
        Some(ptr::from_mut(row))
    };
    if let Some(row) = with_table(claim) {
        return row;
    }
    unsafe {
        let heap = GetProcessHeap();
        let row = HeapAlloc(heap, 8, size_of::<Row>()).cast::<Row>();
        if row.is_null() {
            return row;
        }
        (*row).tid = tid;
        (*row).fiber = fiber;
        let inserted = with_table(|s| {
            let free = s.rows.get_mut(s.count)?;
            *free = row;
            s.count += 1;
            Some(())
        });
        if inserted.is_none() {
            HeapFree(heap, 0, row.cast());
            return ptr::null_mut();
        }
        row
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
            if matches!(s.slots[index], Slot::Free) {
                s.slots[index] = Slot::Live(callback);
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
    let row = active();
    with_table(|s| {
        if !s.live(index) || row.is_null() {
            return None;
        }
        Some(unsafe { (*row).values[index] })
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlsSetValue(index: u32, value: *mut c_void) -> i32 {
    let index = index as usize;
    if !with_table(|s| s.live(index)) {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut row = active();
    if row.is_null() {
        row = attach(unsafe { GetCurrentThreadId() }, 0);
        if row.is_null() {
            unsafe { SetLastError(8) };
            return 0;
        }
        write_tib(TEB_FLS_DATA, row as usize);
    }
    with_table(|s| {
        if !s.live(index) {
            unsafe { SetLastError(87) };
            return 0;
        }
        unsafe { (*row).values[index] = value as usize };
        1
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlsFree(index: u32) -> i32 {
    let index = index as usize;
    let callback = with_table(|s| {
        let slot = s.slots.get_mut(index)?;
        let Slot::Live(callback) = *slot else {
            return None;
        };
        *slot = Slot::Freeing(callback);
        Some(callback)
    });
    let Some(callback) = callback else {
        unsafe { SetLastError(87) };
        return 0;
    };
    let mut start = 0;
    loop {
        let mut values = [0; BATCH];
        let more = with_table(|s| {
            for (row, dst) in s.rows().skip(start).zip(&mut values) {
                *dst = core::mem::take(&mut row.values[index]);
            }
            start += BATCH;
            start < s.count
        });
        if let Some(call) = callback {
            for value in values {
                if value != 0 {
                    unsafe { call(value as *mut c_void) };
                }
            }
        }
        if !more {
            break;
        }
    }
    with_table(|s| s.slots[index] = Slot::Free);
    1
}

pub(crate) fn detach() {
    let row = active();
    if row.is_null() {
        return;
    }
    let active = fiber::current();
    unsafe { destroy(row, true) };
    if active != 0 {
        unsafe { fiber::release_active(active) };
    }
}

/// Run the row's cleanup callbacks, then retire it. An active row is first
/// unpublished, so a later FlsSetValue on this thread attaches a new row.
unsafe fn destroy(row: *mut Row, active: bool) {
    // Clear each value before invoking user code, so a recursive free
    // cannot run the destructor twice for the same value.
    for i in 1..SLOTS {
        let call = with_table(|s| {
            let (Slot::Live(Some(callback)) | Slot::Freeing(Some(callback))) = s.slots[i] else {
                return None;
            };
            let value = core::mem::take(unsafe { &mut (*row).values[i] });
            (value != 0).then_some((callback, value))
        });
        if let Some((callback, value)) = call {
            unsafe { callback(value as *mut c_void) };
        }
    }
    if active {
        write_tib(TEB_FLS_DATA, 0);
    }
    with_table(|_| unsafe { row.write(EMPTY) });
}
