//! Serialized process heap over real, non-executable private VM allocations.
mod inspect;
pub(super) mod legacy;
pub use inspect::*;

use crate::{Handle, SetLastError, ntdll};
use core::{
    ffi::c_void,
    mem::size_of,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualAlloc(
    address: *mut c_void,
    count: usize,
    kind: u32,
    protection: u32,
) -> *mut c_void {
    unsafe { VirtualAllocEx(usize::MAX, address, count, kind, protection) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualAllocEx(
    process: Handle,
    address: *mut c_void,
    count: usize,
    kind: u32,
    protection: u32,
) -> *mut c_void {
    let mut base = address;
    let mut bytes = count;
    let status =
        unsafe { NtAllocateVirtualMemory(process, &mut base, 0, &mut bytes, kind, protection) };
    if status >= 0 {
        base
    } else {
        unsafe { SetLastError(crate::files::status_error(status)) };
        ptr::null_mut()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualFree(address: *mut c_void, count: usize, kind: u32) -> i32 {
    unsafe { VirtualFreeEx(usize::MAX, address, count, kind) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualFreeEx(
    process: Handle,
    address: *mut c_void,
    count: usize,
    kind: u32,
) -> i32 {
    let mut base = address;
    let mut bytes = count;
    let status = unsafe { NtFreeVirtualMemory(process, &mut base, &mut bytes, kind) };
    if status >= 0 {
        1
    } else {
        unsafe { SetLastError(crate::files::status_error(status)) };
        0
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtAllocateVirtualMemory(
    process: Handle,
    base: *mut *mut c_void,
    zero_bits: usize,
    bytes: *mut usize,
    kind: u32,
    protection: u32,
) -> i32 {
    unsafe {
        ntdll::invoke(
            0x18,
            crate::arch::signed(process),
            base as u64,
            zero_bits as u64,
            bytes as u64,
            kind as u64,
            protection as u64,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtFreeVirtualMemory(
    process: Handle,
    base: *mut *mut c_void,
    bytes: *mut usize,
    kind: u32,
) -> i32 {
    unsafe {
        ntdll::invoke(
            0x1e,
            crate::arch::signed(process),
            base as u64,
            bytes as u64,
            kind as u64,
            0,
            0,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtProtectVirtualMemory(
    process: Handle,
    base: *mut *mut c_void,
    length: *mut usize,
    protection: u32,
    old: *mut u32,
) -> i32 {
    unsafe {
        ntdll::invoke(
            deados_abi::MEMORY_PROTECT_SERVICE,
            crate::arch::signed(process),
            base as u64,
            length as u64,
            protection as u64,
            old as u64,
            0,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryVirtualMemory(
    process: Handle,
    base: *const c_void,
    class: u32,
    information: *mut c_void,
    length: usize,
    returned: *mut usize,
) -> i32 {
    unsafe {
        ntdll::invoke(
            deados_abi::MEMORY_QUERY_SERVICE,
            crate::arch::signed(process),
            base as u64,
            class as u64,
            information as u64,
            length as u64,
            returned as u64,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualProtectEx(
    process: Handle,
    address: *mut c_void,
    count: usize,
    protection: u32,
    old: *mut u32,
) -> i32 {
    let (mut base, mut length) = (address, count);
    let status =
        unsafe { NtProtectVirtualMemory(process, &mut base, &mut length, protection, old) };
    if status >= 0 {
        1
    } else {
        unsafe {
            SetLastError(crate::files::status_error(status));
        }
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualProtect(
    address: *mut c_void,
    count: usize,
    protection: u32,
    old: *mut u32,
) -> i32 {
    unsafe { VirtualProtectEx(usize::MAX, address, count, protection, old) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualQueryEx(
    process: Handle,
    address: *const c_void,
    information: *mut deados_bindings::MemoryBasicInformation,
    length: usize,
) -> usize {
    let mut returned = 0;
    let status = unsafe {
        NtQueryVirtualMemory(
            process,
            address,
            0,
            information.cast(),
            length,
            &mut returned,
        )
    };
    if status >= 0 {
        returned
    } else {
        unsafe {
            SetLastError(crate::files::status_error(status));
        }
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualQuery(
    address: *const c_void,
    information: *mut deados_bindings::MemoryBasicInformation,
    length: usize,
) -> usize {
    unsafe { VirtualQueryEx(usize::MAX, address, information, length) }
}

pub(crate) mod catalog;
use catalog::*;
#[repr(C)]
#[derive(Clone, Copy)]
struct Segment {
    bytes: usize,
    next: usize,
    cookie: usize,
    first_block: usize,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Block {
    bytes: usize,
    requested: usize,
    cookie: usize,
    /// High bits hold `prev_bytes` (multiple of 16); bit 0 holds `busy`.
    prev_and_busy: usize,
}
impl Block {
    #[inline(always)]
    fn busy(self) -> bool {
        (self.prev_and_busy & 1) != 0
    }
    #[inline(always)]
    fn prev_bytes(self) -> usize {
        self.prev_and_busy & !15
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FreeLinks {
    prev: usize,
    next: usize,
}
const SEGMENT: usize = size_of::<Segment>();
const HEADER: usize = size_of::<Block>();
const _: () = assert!(SEGMENT.is_multiple_of(16));
const _: () = assert!(HEADER.is_multiple_of(16));
const _: () = assert!(size_of::<FreeLinks>() <= 16);
const COOKIE: usize = 0x4845415044454144u64 as usize;
static TERMINATE_ON_CORRUPTION: AtomicBool = AtomicBool::new(false);

#[inline(always)]
fn needed(bytes: usize) -> Option<usize> {
    bytes
        .max(1)
        .checked_add(15)
        .map(|n| n & !15)?
        .checked_add(HEADER)
}

#[inline(always)]
fn first_block_offset(region_bytes: usize) -> usize {
    // 1 bit per 16-byte granule covering the segment (0.78% metadata overhead).
    let granules = region_bytes >> 4;
    let words = granules.div_ceil(64);
    let bitmap_bytes = words * 8;
    (SEGMENT + bitmap_bytes + 15) & !15
}

#[inline(always)]
unsafe fn bitmap_ptr(seg_base: usize) -> *mut u64 {
    (seg_base + SEGMENT) as *mut u64
}

#[inline(always)]
unsafe fn bitmap_set(seg_base: usize, first_block: usize, cursor: usize) {
    let g = (cursor - (seg_base + first_block)) >> 4;
    unsafe {
        let word = bitmap_ptr(seg_base).add(g >> 6);
        word.write(word.read() | (1u64 << (g & 63)));
    }
}

#[inline(always)]
unsafe fn bitmap_clear(seg_base: usize, first_block: usize, cursor: usize) {
    let g = (cursor - (seg_base + first_block)) >> 4;
    unsafe {
        let word = bitmap_ptr(seg_base).add(g >> 6);
        word.write(word.read() & !(1u64 << (g & 63)));
    }
}

#[inline(always)]
unsafe fn bitmap_test(seg_base: usize, first_block: usize, cursor: usize) -> bool {
    let g = (cursor - (seg_base + first_block)) >> 4;
    unsafe {
        let word = bitmap_ptr(seg_base).add(g >> 6).read();
        (word & (1u64 << (g & 63))) != 0
    }
}

/// Maps total block size `span` (multiple of 16, `>= HEADER + 16`) to bin `0..64`.
/// Bins `0..32` are exact 16-byte classes (`32..=528`).
/// Bins `32..63` are half-power-of-two classes; bin 63 holds huge blocks.
#[inline(always)]
fn size_class(span: usize) -> usize {
    let g = span >> 4;
    if g < 34 {
        return g.saturating_sub(2);
    }
    let exp = g.ilog2() as usize;
    let sub = (g >> (exp - 1)) & 1;
    (32 + (exp - 5) * 2 + sub).min(BINS - 1)
}

#[cold]
fn corrupted<T>() -> Option<T> {
    if TERMINATE_ON_CORRUPTION.load(Ordering::Acquire) {
        unsafe {
            ntdll::NtTerminateProcess(usize::MAX, 0xc0000374u32 as i32);
        }
        loop {
            core::hint::spin_loop();
        }
    }
    None
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapSetInformation(
    heap: Handle,
    class: u32,
    information: *const c_void,
    length: usize,
) -> i32 {
    if heap != 0 && !valid(heap) {
        unsafe { SetLastError(87) };
        return 0;
    }
    match class {
        1 if information.is_null() && length == 0 => {
            TERMINATE_ON_CORRUPTION.store(true, Ordering::Release);
            1
        }
        0 | 3 => {
            unsafe { SetLastError(50) };
            0
        } // LFH/optimization are not supplied by this heap.
        _ => {
            unsafe { SetLastError(87) };
            0
        }
    }
}

#[inline(always)]
unsafe fn segment(address: usize) -> Option<Segment> {
    let value = unsafe { (address as *const Segment).read() };
    let expected_first = first_block_offset(value.bytes);
    let valid = value.cookie == COOKIE ^ address
        && value.bytes >= expected_first + HEADER + 16
        && value.bytes & 4095 == 0
        && value.first_block == expected_first
        && address.checked_add(value.bytes).is_some();
    if valid { Some(value) } else { corrupted() }
}

#[inline(always)]
unsafe fn block(address: usize, first_addr: usize, end: usize) -> Option<Block> {
    if address < first_addr || address.checked_add(HEADER).is_none_or(|next| next > end) {
        return corrupted();
    }
    let value = unsafe { (address as *const Block).read() };
    let prev = value.prev_bytes();
    let valid = value.cookie == COOKIE ^ address
        && value.bytes >= HEADER + 16
        && value.bytes & 15 == 0
        && (value.prev_and_busy & 14) == 0
        && value.requested <= value.bytes - HEADER
        && (prev == 0) == (address == first_addr)
        && (prev == 0 || address.checked_sub(prev).is_some_and(|p| p >= first_addr))
        && address
            .checked_add(value.bytes)
            .is_some_and(|next| next <= end);
    if valid { Some(value) } else { corrupted() }
}

#[inline(always)]
unsafe fn write_block(
    address: usize,
    bytes: usize,
    requested: usize,
    prev_bytes: usize,
    busy: bool,
) {
    unsafe {
        (address as *mut Block).write(Block {
            bytes,
            requested,
            cookie: COOKIE ^ address,
            prev_and_busy: prev_bytes | usize::from(busy),
        });
    }
}

#[inline(always)]
unsafe fn set_next_prev(next_addr: usize, end: usize, prev_bytes: usize) -> bool {
    if next_addr >= end {
        return true;
    }
    unsafe {
        let ptr = next_addr as *mut Block;
        let b = ptr.read();
        if b.cookie != COOKIE ^ next_addr {
            corrupted::<()>();
            return false;
        }
        ptr.write(Block {
            prev_and_busy: prev_bytes | (b.prev_and_busy & 1),
            ..b
        });
    }
    true
}

#[inline(always)]
unsafe fn free_push(st: &mut HeapState, cursor: usize, bytes: usize) {
    let bin = size_class(bytes);
    let head = st.bins[bin];
    unsafe {
        let links = (cursor + HEADER) as *mut FreeLinks;
        links.write(FreeLinks {
            prev: 0,
            next: head,
        });
        if head != 0 {
            (*((head + HEADER) as *mut FreeLinks)).prev = cursor;
        } else {
            st.free_mask |= 1u64 << bin;
        }
    }
    st.bins[bin] = cursor;
}

#[inline(always)]
unsafe fn free_unlink(st: &mut HeapState, cursor: usize, bytes: usize) {
    let bin = size_class(bytes);
    unsafe {
        let links = *((cursor + HEADER) as *const FreeLinks);
        if links.prev != 0 {
            (*((links.prev + HEADER) as *mut FreeLinks)).next = links.next;
        } else {
            st.bins[bin] = links.next;
            if links.next == 0 {
                st.free_mask &= !(1u64 << bin);
            }
        }
        if links.next != 0 {
            (*((links.next + HEADER) as *mut FreeLinks)).prev = links.prev;
        }
    }
}

#[inline(always)]
unsafe fn find_segment_for(
    heap: &Heap,
    st: &mut HeapState,
    cursor: usize,
) -> Option<(usize, usize, usize)> {
    if st.last_seg_base != 0
        && cursor >= st.last_seg_base + st.last_seg_first
        && cursor < st.last_seg_end
    {
        return Some((st.last_seg_base, st.last_seg_end, st.last_seg_first));
    }
    let mut current = heap.first.load(Ordering::Relaxed);
    for _ in 0..256 {
        if current == 0 {
            return None;
        }
        let seg = unsafe { segment(current) }?;
        let end = current + seg.bytes;
        if cursor >= current + seg.first_block && cursor < end {
            st.last_seg_base = current;
            st.last_seg_end = end;
            st.last_seg_first = seg.first_block;
            return Some((current, end, seg.first_block));
        }
        current = seg.next;
    }
    if current != 0 { corrupted() } else { None }
}

unsafe fn take_free_block(st: &mut HeapState, span: usize, prefer_largest: bool) -> Option<usize> {
    if prefer_largest && st.free_mask != 0 {
        let top = 63 - st.free_mask.leading_zeros() as usize;
        let head = st.bins[top];
        let b = unsafe { (head as *const Block).read() };
        if b.bytes >= span {
            unsafe { free_unlink(st, head, b.bytes) };
            return Some(head);
        }
    }
    let bin = size_class(span);
    let mut cur = st.bins[bin];
    if bin < 32 {
        if cur != 0 {
            let b = unsafe { (cur as *const Block).read() };
            unsafe { free_unlink(st, cur, b.bytes) };
            return Some(cur);
        }
    } else {
        let limit = if bin == BINS - 1 { usize::MAX } else { 8 };
        let mut steps = 0;
        while cur != 0 && steps < limit {
            let b = unsafe { (cur as *const Block).read() };
            if b.bytes >= span {
                unsafe { free_unlink(st, cur, b.bytes) };
                return Some(cur);
            }
            cur = unsafe { (*((cur + HEADER) as *const FreeLinks)).next };
            steps += 1;
        }
    }
    let next_bin = bin + 1;
    if next_bin < BINS {
        let avail = st.free_mask & (!0u64 << next_bin);
        if avail != 0 {
            let chosen = avail.trailing_zeros() as usize;
            let head = st.bins[chosen];
            let b = unsafe { (head as *const Block).read() };
            unsafe { free_unlink(st, head, b.bytes) };
            return Some(head);
        }
    }
    None
}

unsafe fn allocate(heap: &Heap, bytes: usize, zero: bool) -> *mut c_void {
    unsafe { allocate_inner(heap, bytes, zero, false) }
}

unsafe fn allocate_inner(
    heap: &Heap,
    bytes: usize,
    zero: bool,
    prefer_largest: bool,
) -> *mut c_void {
    if heap.cookie != COOKIE {
        return corrupted().unwrap_or(ptr::null_mut());
    }
    let Some(span) = needed(bytes) else {
        return ptr::null_mut();
    };
    let st = unsafe { heap.state_mut() };
    if let Some(cursor) = unsafe { take_free_block(st, span, prefer_largest) } {
        let Some((seg_base, end, first_off)) = (unsafe { find_segment_for(heap, st, cursor) })
        else {
            return corrupted().unwrap_or(ptr::null_mut());
        };
        let first_addr = seg_base + first_off;
        let Some(value) = (unsafe { block(cursor, first_addr, end) }) else {
            return ptr::null_mut();
        };
        if value.busy() || value.bytes < span {
            return corrupted().unwrap_or(ptr::null_mut());
        }
        let tail = value.bytes - span;
        unsafe {
            if tail >= HEADER + 16 {
                let tail_addr = cursor + span;
                write_block(cursor, span, bytes, value.prev_bytes(), true);
                write_block(tail_addr, tail, 0, span, false);
                bitmap_set(seg_base, first_off, tail_addr);
                if !set_next_prev(cursor + value.bytes, end, tail) {
                    return ptr::null_mut();
                }
                free_push(st, tail_addr, tail);
            } else {
                write_block(cursor, value.bytes, bytes, value.prev_bytes(), true);
            }
            let output = (cursor + HEADER) as *mut c_void;
            if zero {
                crate::memset(output, 0, bytes);
            }
            return output;
        }
    }
    if heap.fixed.load(Ordering::Relaxed) || st.segments >= 256 {
        return ptr::null_mut();
    }
    // Gentle geometric segment sizing (64K, 64K, 128K, 128K, ..., up to 2 MiB)
    // limits VM syscall frequency while keeping peak RAM growth conservative.
    let target_min = 65536usize << (st.segments / 2).min(5);
    let Some(min_needed) = span
        .checked_add(SEGMENT + 64)
        .and_then(|n| n.checked_add(span / 127))
        .and_then(|n| n.checked_add(65535))
        .map(|n| n & !65535)
    else {
        return ptr::null_mut();
    };
    let mut region_bytes = min_needed.max(target_min);
    while region_bytes.saturating_sub(first_block_offset(region_bytes)) < span {
        let Some(next) = region_bytes.checked_add(65536) else {
            return ptr::null_mut();
        };
        region_bytes = next;
    }
    let Some((base, region_bytes)) = allocate_heap_region(region_bytes) else {
        return ptr::null_mut();
    };
    let address = base as usize;
    let first_off = first_block_offset(region_bytes);
    unsafe {
        (base as *mut Segment).write(Segment {
            bytes: region_bytes,
            next: heap.first.load(Ordering::Relaxed),
            cookie: COOKIE ^ address,
            first_block: first_off,
        });
        heap.first.store(address, Ordering::Relaxed);
        st.segments += 1;
        st.last_seg_base = address;
        st.last_seg_end = address + region_bytes;
        st.last_seg_first = first_off;
        // Fresh committed pages are zeroed by the memory owner, so the granule bitmap starts clear.
        let cursor = address + first_off;
        let total = region_bytes - first_off;
        bitmap_set(address, first_off, cursor);
        let tail = total - span;
        if tail >= HEADER + 16 {
            let tail_addr = cursor + span;
            write_block(cursor, span, bytes, 0, true);
            write_block(tail_addr, tail, 0, span, false);
            bitmap_set(address, first_off, tail_addr);
            free_push(st, tail_addr, tail);
        } else {
            write_block(cursor, total, bytes, 0, true);
        }
        (cursor + HEADER) as *mut c_void
    }
}

fn allocate_heap_region(bytes: usize) -> Option<(*mut c_void, usize)> {
    let mut base = ptr::null_mut();
    let mut size = bytes;
    let status = unsafe { NtAllocateVirtualMemory(usize::MAX, &mut base, 0, &mut size, 0x3000, 4) };
    (status >= 0).then_some((base, size))
}

#[derive(Clone, Copy)]
struct Located {
    seg_base: usize,
    seg_end: usize,
    first_off: usize,
    cursor: usize,
    block: Block,
}

unsafe fn locate_block(heap: &Heap, address: usize) -> Option<Located> {
    if heap.cookie != COOKIE {
        return corrupted();
    }
    if address & 15 != 0 || address < HEADER {
        return None;
    }
    let cursor = address - HEADER;
    let st = unsafe { heap.state_mut() };
    let (seg_base, seg_end, first_off) = unsafe { find_segment_for(heap, st, cursor) }?;
    let first_addr = seg_base + first_off;
    if cursor < first_addr || !unsafe { bitmap_test(seg_base, first_off, cursor) } {
        return None;
    }
    let value = unsafe { block(cursor, first_addr, seg_end) }?;
    Some(Located {
        seg_base,
        seg_end,
        first_off,
        cursor,
        block: value,
    })
}

unsafe fn locate(heap: &Heap, address: usize) -> Option<Located> {
    let found = unsafe { locate_block(heap, address) }?;
    if found.block.busy() {
        Some(found)
    } else {
        corrupted()
    }
}

unsafe fn release(heap: &Heap, address: usize) -> bool {
    let Some(found) = (unsafe { locate(heap, address) }) else {
        return false;
    };
    let st = unsafe { heap.state_mut() };
    let first_addr = found.seg_base + found.first_off;
    let end = found.seg_end;
    let mut cursor = found.cursor;
    let mut size = found.block.bytes;
    let mut prev_bytes = found.block.prev_bytes();

    // O(1) immediate coalescing with physical next block.
    let next_addr = cursor + size;
    if next_addr < end {
        let Some(next) = (unsafe { block(next_addr, first_addr, end) }) else {
            return false;
        };
        if !next.busy() {
            unsafe {
                free_unlink(st, next_addr, next.bytes);
                bitmap_clear(found.seg_base, found.first_off, next_addr);
            }
            size += next.bytes;
        }
    }

    // O(1) immediate coalescing with physical previous block.
    if prev_bytes != 0 {
        let prev_addr = cursor - prev_bytes;
        let Some(prev) = (unsafe { block(prev_addr, first_addr, end) }) else {
            return false;
        };
        if !prev.busy() {
            unsafe {
                free_unlink(st, prev_addr, prev.bytes);
                bitmap_clear(found.seg_base, found.first_off, cursor);
            }
            cursor = prev_addr;
            size += prev.bytes;
            prev_bytes = prev.prev_bytes();
        }
    }

    unsafe {
        write_block(cursor, size, 0, prev_bytes, false);
        if !set_next_prev(cursor + size, end, size) {
            return false;
        }
        free_push(st, cursor, size);
    }
    true
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcessHeap() -> Handle {
    let heap = handle();
    unsafe {
        crate::arch::peb()
            .add(crate::arch::offsets::PEB_PROCESS_HEAP)
            .cast::<Handle>()
            .write(heap);
    }
    heap
}
const GENERATE_EXCEPTIONS: u32 = 4;
fn allocation_result(guard: Guard, flags: u32, result: *mut c_void) -> *mut c_void {
    if result.is_null()
        && (flags & GENERATE_EXCEPTIONS != 0
            || guard.0.generate_exceptions.load(Ordering::Relaxed))
    {
        // Exception dispatch can re-enter the heap or unwind past this frame.
        drop(guard);
        unsafe { crate::RaiseException(0xc000_0017, 0, 0, ptr::null()) };
    }
    result
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapAlloc(heap: Handle, flags: u32, bytes: usize) -> *mut c_void {
    if flags & !(9 | GENERATE_EXCEPTIONS) != 0 {
        return ptr::null_mut();
    }
    let Some(guard) = Guard::lock(heap) else {
        return ptr::null_mut();
    };
    let result = unsafe { allocate(guard.0, bytes, flags & 8 != 0) };
    allocation_result(guard, flags, result)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapFree(heap: Handle, flags: u32, memory: *mut c_void) -> i32 {
    if flags & !1 != 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if memory.is_null() {
        return if valid(heap) {
            1
        } else {
            unsafe { SetLastError(87) };
            0
        };
    }
    let Some(guard) = Guard::lock(heap) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    if unsafe { release(guard.0, memory as usize) } {
        1
    } else {
        unsafe { SetLastError(87) };
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapSize(heap: Handle, flags: u32, memory: *const c_void) -> usize {
    if flags & !1 != 0 {
        return usize::MAX;
    }
    let Some(guard) = Guard::lock(heap) else {
        return usize::MAX;
    };
    unsafe { locate(guard.0, memory as usize) }.map_or(usize::MAX, |found| found.block.requested)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapReAlloc(
    heap: Handle,
    flags: u32,
    memory: *mut c_void,
    bytes: usize,
) -> *mut c_void {
    if flags & !(0x19 | GENERATE_EXCEPTIONS) != 0 {
        return ptr::null_mut();
    }
    let Some(guard) = Guard::lock(heap) else {
        return ptr::null_mut();
    };
    let Some(found) = (unsafe { locate(guard.0, memory as usize) }) else {
        return ptr::null_mut();
    };
    let result = unsafe { resize(guard.0, memory, flags, bytes, found) };
    allocation_result(guard, flags, result)
}

unsafe fn resize(
    heap: &Heap,
    memory: *mut c_void,
    flags: u32,
    bytes: usize,
    found: Located,
) -> *mut c_void {
    let Some(span) = needed(bytes) else {
        return ptr::null_mut();
    };
    let st = unsafe { heap.state_mut() };
    let first_addr = found.seg_base + found.first_off;
    let end = found.seg_end;
    let cursor = found.cursor;
    let original = found.block;

    let mut available = original.bytes;
    let next_addr = cursor + available;
    let mut absorbed_next = false;
    if available < span && next_addr < end {
        let Some(next) = (unsafe { block(next_addr, first_addr, end) }) else {
            return ptr::null_mut();
        };
        if !next.busy() && available + next.bytes >= span {
            unsafe {
                free_unlink(st, next_addr, next.bytes);
                bitmap_clear(found.seg_base, found.first_off, next_addr);
            }
            available += next.bytes;
            absorbed_next = true;
        }
    }
    if available >= span {
        let tail = available - span;
        unsafe {
            if tail >= HEADER + 16 {
                let tail_addr = cursor + span;
                write_block(cursor, span, bytes, original.prev_bytes(), true);
                let mut free_size = tail;
                if !absorbed_next {
                    let after_addr = cursor + available;
                    if after_addr < end {
                        let Some(after) = block(after_addr, first_addr, end) else {
                            return ptr::null_mut();
                        };
                        if !after.busy() {
                            free_unlink(st, after_addr, after.bytes);
                            bitmap_clear(found.seg_base, found.first_off, after_addr);
                            free_size += after.bytes;
                        }
                    }
                }
                write_block(tail_addr, free_size, 0, span, false);
                bitmap_set(found.seg_base, found.first_off, tail_addr);
                if !set_next_prev(tail_addr + free_size, end, free_size) {
                    return ptr::null_mut();
                }
                free_push(st, tail_addr, free_size);
            } else {
                write_block(cursor, available, bytes, original.prev_bytes(), true);
                if absorbed_next && !set_next_prev(cursor + available, end, available) {
                    return ptr::null_mut();
                }
            }
            if flags & 8 != 0 && bytes > original.requested {
                crate::memset(
                    (memory as *mut u8).add(original.requested).cast(),
                    0,
                    bytes - original.requested,
                );
            }
        }
        return memory;
    }
    if flags & 0x10 != 0 {
        return ptr::null_mut();
    }
    let replacement = unsafe { allocate_inner(heap, bytes, false, bytes > original.requested) };
    if !replacement.is_null() {
        unsafe {
            crate::memcpy(replacement, memory, original.requested.min(bytes));
            if flags & 8 != 0 && bytes > original.requested {
                crate::memset(
                    (replacement as *mut u8).add(original.requested).cast(),
                    0,
                    bytes - original.requested,
                );
            }
            release(heap, memory as usize);
        }
    }
    replacement
}

// Ordinary extended allocations have the same reservation ownership and
// page rounding as NtAllocateVirtualMemory. Do not silently drop placement
// constraints or accept placeholder operations.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtAllocateVirtualMemoryEx(
    process: Handle,
    base: *mut *mut c_void,
    size: *mut usize,
    kind: u32,
    protection: u32,
    parameters: *mut c_void,
    count: u32,
) -> i32 {
    if count != 0 {
        return if parameters.is_null() {
            0xc000000du32 as i32
        } else {
            0xc00000bbu32 as i32
        };
    }
    unsafe { NtAllocateVirtualMemory(process, base, 0, size, kind, protection) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualAlloc2(
    process: Handle,
    address: *mut c_void,
    size: usize,
    kind: u32,
    protection: u32,
    parameters: *mut c_void,
    count: u32,
) -> *mut c_void {
    let process = if process == 0 { usize::MAX } else { process };
    let mut base = address;
    let mut bytes = size;
    let status = unsafe {
        NtAllocateVirtualMemoryEx(
            process, &mut base, &mut bytes, kind, protection, parameters, count,
        )
    };
    if status < 0 {
        unsafe {
            SetLastError(crate::files::status_error(status));
        }
        return ptr::null_mut();
    }
    base
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn VirtualAlloc2FromApp(
    process: Handle,
    address: *mut c_void,
    size: usize,
    kind: u32,
    protection: u32,
    parameters: *mut c_void,
    count: u32,
) -> *mut c_void {
    if protection & 0xf0 != 0 {
        unsafe {
            SetLastError(87);
        }
        return ptr::null_mut();
    }
    unsafe { VirtualAlloc2(process, address, size, kind, protection, parameters, count) }
}
