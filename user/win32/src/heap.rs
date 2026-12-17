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

mod catalog;
use catalog::*;
#[repr(C)]
#[derive(Clone, Copy)]
struct Segment {
    bytes: usize,
    next: usize,
    cookie: usize,
    reserved: usize,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Block {
    bytes: usize,
    requested: usize,
    cookie: usize,
    busy: usize,
}
const SEGMENT: usize = size_of::<Segment>();
const HEADER: usize = size_of::<Block>();
const COOKIE: usize = 0x4845415044454144u64 as usize;
static TERMINATE_ON_CORRUPTION: AtomicBool = AtomicBool::new(false);
fn needed(bytes: usize) -> Option<usize> {
    bytes
        .max(1)
        .checked_add(15)
        .map(|n| n & !15)?
        .checked_add(HEADER)
}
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
unsafe fn segment(address: usize) -> Option<Segment> {
    let value = unsafe { (address as *const Segment).read() };
    let valid = value.cookie == COOKIE ^ address
        && value.bytes >= SEGMENT + HEADER + 16
        && value.bytes & 4095 == 0
        && address.checked_add(value.bytes).is_some();
    if valid { Some(value) } else { corrupted() }
}
unsafe fn block(address: usize, end: usize) -> Option<Block> {
    if address.checked_add(HEADER).is_none_or(|next| next > end) {
        return corrupted();
    }
    let value = unsafe { (address as *const Block).read() };
    let valid = value.cookie == COOKIE ^ address
        && value.bytes >= HEADER + 16
        && value.bytes & 15 == 0
        && value.busy <= 1
        && value.requested <= value.bytes - HEADER
        && address
            .checked_add(value.bytes)
            .is_some_and(|next| next <= end);
    if valid { Some(value) } else { corrupted() }
}
unsafe fn write_block(address: usize, bytes: usize, requested: usize, busy: bool) {
    unsafe {
        (address as *mut Block).write(Block {
            bytes,
            requested,
            cookie: COOKIE ^ address,
            busy: usize::from(busy),
        });
    }
}
unsafe fn split(address: usize, value: Block, span: usize, requested: usize) {
    let tail = value.bytes - span;
    if tail >= HEADER + 16 {
        unsafe {
            write_block(address + span, tail, 0, false);
            write_block(address, span, requested, true);
        }
    } else {
        unsafe {
            write_block(address, value.bytes, requested, true);
        }
    }
}
unsafe fn allocate(heap: &Heap, bytes: usize, zero: bool) -> *mut c_void {
    if heap.cookie != COOKIE {
        return corrupted().unwrap_or(ptr::null_mut());
    }
    let Some(span) = needed(bytes) else {
        return ptr::null_mut();
    };
    let mut current = heap.first.load(Ordering::Relaxed);
    let mut segments = 0;
    for _ in 0..256 {
        if current == 0 {
            break;
        }
        segments += 1;
        let Some(segment) = (unsafe { segment(current) }) else {
            return ptr::null_mut();
        };
        let end = current + segment.bytes;
        let mut cursor = current + SEGMENT;
        while cursor < end {
            let Some(value) = (unsafe { block(cursor, end) }) else {
                return ptr::null_mut();
            };
            if value.busy == 0 && value.bytes >= span {
                unsafe {
                    split(cursor, value, span, bytes);
                    let output = (cursor + HEADER) as *mut c_void;
                    if zero {
                        crate::memset(output, 0, bytes);
                    }
                    return output;
                }
            }
            cursor += value.bytes;
        }
        current = segment.next;
    }
    if current != 0 {
        return corrupted().unwrap_or(ptr::null_mut());
    }
    if heap.fixed.load(Ordering::Relaxed) || segments == 256 {
        return ptr::null_mut();
    }
    let Some(region_bytes) = span
        .checked_add(SEGMENT)
        .and_then(|n| n.checked_add(65535))
        .map(|n| n & !65535)
    else {
        return ptr::null_mut();
    };
    let Some((base, region_bytes)) = allocate_heap_region(region_bytes) else {
        return ptr::null_mut();
    };
    let address = base as usize;
    unsafe {
        (base as *mut Segment).write(Segment {
            bytes: region_bytes,
            next: heap.first.load(Ordering::Relaxed),
            cookie: COOKIE ^ address,
            reserved: 0,
        });
        heap.first.store(address, Ordering::Relaxed);
        write_block(address + SEGMENT, region_bytes - SEGMENT, 0, false);
        let value = block(address + SEGMENT, address + region_bytes).unwrap();
        split(address + SEGMENT, value, span, bytes);
        // Fresh committed pages are zeroed by the memory owner.
        (address + SEGMENT + HEADER) as *mut c_void
    }
}

fn allocate_heap_region(bytes: usize) -> Option<(*mut c_void, usize)> {
    let mut base = ptr::null_mut();
    let mut size = bytes;
    let status = unsafe { NtAllocateVirtualMemory(usize::MAX, &mut base, 0, &mut size, 0x3000, 4) };
    (status >= 0).then_some((base, size))
}
unsafe fn locate_block(heap: &Heap, address: usize) -> Option<(usize, usize, Block)> {
    if heap.cookie != COOKIE {
        return corrupted();
    }
    let mut current = heap.first.load(Ordering::Relaxed);
    for _ in 0..256 {
        if current == 0 {
            return None;
        }
        let segment = unsafe { segment(current) }?;
        let end = current + segment.bytes;
        if address >= current + SEGMENT + HEADER && address < end {
            let mut cursor = current + SEGMENT;
            while cursor < end {
                let value = unsafe { block(cursor, end) }?;
                if cursor + HEADER == address {
                    return Some((current, cursor, value));
                }
                cursor += value.bytes;
            }
            return None;
        }
        current = segment.next;
    }
    if current != 0 { corrupted() } else { None }
}
unsafe fn locate(heap: &Heap, address: usize) -> Option<(usize, usize, Block)> {
    let found = unsafe { locate_block(heap, address) }?;
    if found.2.busy != 0 {
        Some(found)
    } else {
        corrupted()
    }
}
unsafe fn release(heap: &Heap, address: usize) -> bool {
    let Some((segment_base, cursor, value)) = (unsafe { locate(heap, address) }) else {
        return false;
    };
    unsafe {
        write_block(cursor, value.bytes, 0, false);
        coalesce(segment_base)
    }
}
unsafe fn coalesce(segment_base: usize) -> bool {
    unsafe {
        let Some(segment) = segment(segment_base) else {
            return false;
        };
        let end = segment_base + segment.bytes;
        let mut cursor = segment_base + SEGMENT;
        while cursor < end {
            let Some(mut value) = block(cursor, end) else {
                return false;
            };
            while value.busy == 0 && cursor + value.bytes < end {
                let Some(next) = block(cursor + value.bytes, end) else {
                    return false;
                };
                if next.busy != 0 {
                    break;
                }
                value.bytes += next.bytes;
                write_block(cursor, value.bytes, 0, false);
            }
            cursor += value.bytes;
        }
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
    if !valid(heap) || flags & !(9 | GENERATE_EXCEPTIONS) != 0 {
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
    if !valid(heap) || flags & !1 != 0 {
        unsafe { SetLastError(87) };
        return 0;
    }
    if memory.is_null() {
        return 1;
    }
    let Some(guard) = Guard::lock(heap) else {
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
    if !valid(heap) || flags & !1 != 0 {
        return usize::MAX;
    }
    let Some(guard) = Guard::lock(heap) else {
        return usize::MAX;
    };
    unsafe { locate(guard.0, memory as usize) }.map_or(usize::MAX, |(_, _, value)| value.requested)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn HeapReAlloc(
    heap: Handle,
    flags: u32,
    memory: *mut c_void,
    bytes: usize,
) -> *mut c_void {
    if !valid(heap) || flags & !(0x19 | GENERATE_EXCEPTIONS) != 0 {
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
    (segment_base, cursor, original): (usize, usize, Block),
) -> *mut c_void {
    let Some(segment) = (unsafe { segment(segment_base) }) else {
        return ptr::null_mut();
    };
    let Some(span) = needed(bytes) else {
        return ptr::null_mut();
    };
    let mut available = original.bytes;
    let end = segment_base + segment.bytes;
    while available < span && cursor + available < end {
        let Some(next) = (unsafe { block(cursor + available, end) }) else {
            return ptr::null_mut();
        };
        if next.busy != 0 {
            break;
        }
        available += next.bytes;
    }
    if available >= span {
        unsafe {
            split(
                cursor,
                Block {
                    bytes: available,
                    ..original
                },
                span,
                bytes,
            );
            if bytes < original.requested && !coalesce(segment_base) {
                return ptr::null_mut();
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
    let replacement = unsafe { allocate(heap, bytes, false) };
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
