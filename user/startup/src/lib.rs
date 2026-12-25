//! Opt-in freestanding Rust process startup support.
// The ProcessHeap implementation below adapts Rust's Windows System allocator:
// rust-lang/rust 254b59607d4417e9dffbc307138ae5c86280fe4c,
// library/std/src/sys/alloc/windows.rs, under its MIT option.
// Copyright (c) The Rust Project Contributors. See licenses/rust-allocator.
// Changes: direct imported Heap API, checked allocation size, no lazy heap
// cache/reallocation path. Stack probing and process termination are DeadOS code.
#![no_std]
use core::{alloc::{GlobalAlloc, Layout}, ptr::null_mut};
use deados_bindings::{ExitProcess, GetProcessHeap, HeapAlloc, HeapFree, HeapReAlloc};

struct ProcessHeap;
#[repr(C)]
struct Header(*mut u8);

// The Windows x64 process heap aligns allocations to 16 bytes.
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            let heap = GetProcessHeap();
            if layout.align() <= 16 {
                return HeapAlloc(heap, 0, layout.size()).cast();
            }
            let Some(size) = layout.size().checked_add(layout.align()) else {
                return null_mut();
            };
            let base: *mut u8 = HeapAlloc(heap, 0, size).cast();
            if base.is_null() {
                return base;
            }
            let offset = layout.align() - (base.addr() & (layout.align() - 1));
            let aligned = base.add(offset);
            aligned.cast::<Header>().sub(1).write(Header(base));
            aligned
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe {
            if layout.align() <= 16 {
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
                return null_mut();
            };
            let new_ptr = self.alloc(new_layout);
            if !new_ptr.is_null() {
                core::ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
            new_ptr
        }
    }

    unsafe fn dealloc(&self, address: *mut u8, layout: Layout) {
        unsafe {
            let base = if layout.align() <= 16 {
                address
            } else {
                address.cast::<Header>().sub(1).read().0
            };
            HeapFree(GetProcessHeap(), 0, base.cast());
        }
    }
}

#[global_allocator]
static HEAP: ProcessHeap = ProcessHeap;

// MSVC's x64 stack probe takes the allocation size in RAX, preserves RSP
// and touches every page of the caller's pending frame in descending order.
core::arch::global_asm!(
    ".text",
    ".globl __chkstk",
    "__chkstk:",
    "lea r10, [rsp + 8]",
    "mov r11, rax",
    "2:",
    "cmp r11, 4096",
    "jbe 3f",
    "sub r10, 4096",
    "test byte ptr [r10], 0",
    "sub r11, 4096",
    "jmp 2b",
    "3:",
    "sub r10, r11",
    "test byte ptr [r10], 0",
    "ret",
);

// Some prebuilt core/alloc code carries MSVC exception metadata. Rust panics
// abort in this workspace, so an OS exception must continue its SEH search.
#[unsafe(no_mangle)]
extern "system" fn __CxxFrameHandler3(
    _: *const core::ffi::c_void,
    _: *const core::ffi::c_void,
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> i32 {
    1 // ExceptionContinueSearch
}


#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(3) }
}
