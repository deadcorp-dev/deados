//! Introspection uses the same serialized segment and block checks as allocation.
use super::*;
use deados_bindings::{HeapEntryDetails, HeapRegion, ProcessHeapEntry};

fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapQueryInformation(
    heap: Handle,
    class: u32,
    information: *mut c_void,
    length: usize,
    returned: *mut usize,
) -> i32 {
    if !valid(heap) {
        return fail(87);
    }
    if class != 0 {
        return fail(50);
    }
    if !returned.is_null() {
        unsafe { returned.write_unaligned(4) };
    }
    if length < 4 {
        return fail(122);
    }
    if information.is_null() {
        return fail(87);
    }
    // The ordinary process heap has no lookaside or low-fragmentation mode.
    unsafe { information.cast::<u32>().write_unaligned(0) };
    1
}

/// Walk the live catalogue without following a pointer supplied by the
/// caller. The visitor can stop at an entry or validate the complete heap.
unsafe fn visit(
    heap: &Heap,
    mut emit: impl FnMut(usize, u8, usize, usize, Option<Block>) -> bool,
) -> Option<()> {
    if heap.cookie != COOKIE {
        return corrupted();
    }
    let mut current = heap.first.load(Ordering::Relaxed);
    for index in 0..=u8::MAX {
        if current == 0 {
            return Some(());
        }
        let region = unsafe { segment(current) }?;
        if emit(current, index, region.bytes, region.first_block, None) {
            return Some(());
        }
        let first_addr = current + region.first_block;
        let end = current + region.bytes;
        let mut cursor = first_addr;
        let mut prev_size = 0;
        while cursor < end {
            if !unsafe { bitmap_test(current, region.first_block, cursor) } {
                return corrupted();
            }
            let b = unsafe { block(cursor, first_addr, end) }?;
            if b.prev_bytes() != prev_size {
                return corrupted();
            }
            if emit(cursor + HEADER, index, b.bytes - HEADER, region.first_block, Some(b)) {
                return Some(());
            }
            prev_size = b.bytes;
            cursor += b.bytes;
        }
        current = region.next;
    }
    if current == 0 { Some(()) } else { corrupted() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapValidate(heap: Handle, flags: u32, block: *const c_void) -> i32 {
    if flags & !1 != 0 {
        return 0;
    }
    let Some(guard) = Guard::lock(heap) else {
        return 0;
    };
    if block.is_null() {
        return i32::from(unsafe { visit(guard.0, |_, _, _, _, _| false) }.is_some());
    }
    i32::from(unsafe { locate_block(guard.0, block as usize) }.is_some_and(|f| f.block.busy()))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapCompact(heap: Handle, flags: u32) -> usize {
    if flags & !1 != 0 {
        return fail(87) as usize;
    }
    let Some(guard) = Guard::lock(heap) else {
        return fail(87) as usize;
    };
    // Every release already coalesces adjacent free blocks.
    let mut largest = 0;
    let result = unsafe {
        visit(guard.0, |_, _, size, _, b| {
            if b.is_some_and(|v| !v.busy()) {
                largest = largest.max(size);
            }
            false
        })
    };
    if result.is_none() {
        return fail(13) as usize;
    }
    largest
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapWalk(
    heap: Handle,
    entry: *mut deados_bindings::ProcessHeapEntry,
) -> i32 {
    if entry.is_null() {
        return fail(87);
    }
    let Some(guard) = Guard::lock(heap) else {
        return fail(87);
    };
    let previous = unsafe { (*entry).data } as usize;
    let mut next = previous == 0;
    let mut found = None;
    let result = unsafe {
        visit(guard.0, |address, index, capacity, first_off, b| {
            if next {
                found = Some((address, index, capacity, first_off, b));
                return true;
            }
            next = address == previous;
            false
        })
    };
    if result.is_none() {
        return fail(13);
    }
    let Some((address, index, capacity, first_off, b)) = found else {
        return fail(if next { 259 } else { 87 });
    };
    let mut value: ProcessHeapEntry = unsafe { core::mem::zeroed() };
    value.data = address as *mut c_void;
    value.region_index = index;
    if let Some(b) = b {
        let used = if b.busy() {
            value.flags = 4;
            b.requested
        } else {
            capacity
        };
        let Ok(n) = u32::try_from(used) else {
            return fail(534);
        };
        value.bytes = n;
        value.overhead = (b.bytes - used) as u8;
    } else {
        let Ok(n) = u32::try_from(capacity) else {
            return fail(534);
        };
        value.flags = 1;
        value.bytes = n;
        value.overhead = SEGMENT as u8;
        value.details = HeapEntryDetails {
            region: HeapRegion {
                committed: n,
                uncommitted: 0,
                first: (address + first_off + HEADER) as *mut c_void,
                last: (address + capacity) as *mut c_void,
            },
        };
    }
    unsafe { entry.write(value) };
    1
}
