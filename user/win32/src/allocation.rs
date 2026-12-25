//! Application allocator policy over this provider's real heap.
// The aligned allocation/header subset is conservatively attributed as an
// adaptation of Rust's Windows System allocator, under its MIT option:
// rust-lang/rust 254b59607d4417e9dffbc307138ae5c86280fe4c,
// library/std/src/sys/alloc/windows.rs.
// Copyright (c) The Rust Project Contributors. See licenses/rust-allocator.
// Changes: direct Heap imports, checked total size, pointer header and
// modulo alignment; only allocate/free. This later comparison/attribution
// does not establish the exact historical input chain.
use crate::{GetProcessHeap, HeapAlloc, HeapFree, HeapReAlloc};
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
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if layout.align() <= 16 {
                // HEAP_ZERO_MEMORY skips zeroing freshly committed OS pages.
                return HeapAlloc(GetProcessHeap(), 8, layout.size()).cast();
            }
            let ptr = self.alloc(layout);
            if !ptr.is_null() {
                core::ptr::write_bytes(ptr, 0, layout.size());
            }
            ptr
        }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        unsafe {
            if layout.align() <= 16 {
                return HeapReAlloc(GetProcessHeap(), 0, ptr.cast(), new_size).cast();
            }
            let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
                return core::ptr::null_mut();
            };
            let new_ptr = self.alloc(new_layout);
            if !new_ptr.is_null() {
                core::ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
            new_ptr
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
