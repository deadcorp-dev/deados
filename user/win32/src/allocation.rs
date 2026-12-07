//! Application allocator policy over this provider's real heap.
// The aligned allocation/header subset is conservatively attributed as an
// adaptation of Rust's Windows System allocator, under its MIT option:
// rust-lang/rust 254b59607d4417e9dffbc307138ae5c86280fe4c,
// library/std/src/sys/alloc/windows.rs.
// Copyright (c) The Rust Project Contributors. See licenses/rust-allocator.
// Changes: direct Heap imports, checked total size, pointer header and
// modulo alignment; only allocate/free. This later comparison/attribution
// does not establish the exact historical input chain.
use crate::{GetProcessHeap, HeapAlloc, HeapFree};
use core::alloc::{GlobalAlloc, Layout};
struct ProcessHeap;
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if layout.align() <= 16 {
                return HeapAlloc(GetProcessHeap(), 0, layout.size()).cast();
            }
            let Some(bytes) = layout.size().checked_add(layout.align()) else {
                return core::ptr::null_mut();
            };
            let base: *mut u8 = HeapAlloc(GetProcessHeap(), 0, bytes).cast();
            if base.is_null() {
                return base;
            }
            let aligned = base.add(layout.align() - base.addr() % layout.align());
            aligned.cast::<*mut u8>().sub(1).write(base);
            aligned
        }
    }
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        unsafe {
            let base = if layout.align() <= 16 {
                memory
            } else {
                memory.cast::<*mut u8>().sub(1).read()
            };
            HeapFree(GetProcessHeap(), 0, base.cast());
        }
    }
}
#[global_allocator]
static HEAP: ProcessHeap = ProcessHeap;
