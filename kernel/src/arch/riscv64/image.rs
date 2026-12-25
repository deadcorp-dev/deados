//! Where the kernel's image lies, and what its parts allow.
use core::sync::atomic::{AtomicU64, Ordering};
use deados_kernel::memory::Range;
use deados_paging::KernelAccess;

unsafe extern "C" {
    static __kernel_start: u8;
    static __rodata_start: u8;
    static __data_start: u8;
    static __stack_guard: u8;
    static __stack_bottom: u8;
    static __stack_top: u8;
    static emergency_top: u8;
    static __kernel_end: u8;
}

/// Distance from link addresses down to physical ones.
static OFFSET: AtomicU64 = AtomicU64::new(0);

fn start() -> u64 {
    &raw const __kernel_start as u64
}

/// Record where the boot loader placed the image.
pub(super) fn loaded_at(physical: u64) {
    OFFSET.store(start() - physical, Ordering::Relaxed);
}

/// Physical address of something in the image.
pub(super) fn physical<T>(address: *const T) -> u64 {
    address as u64 - OFFSET.load(Ordering::Relaxed)
}

pub(super) fn range() -> Range {
    Range {
        start: physical(&raw const __kernel_start),
        end: physical(&raw const __kernel_end),
    }
}

pub(super) fn constants() -> u64 {
    &raw const __rodata_start as u64
}

/// The unmapped page below the stack.
pub(super) fn guard() -> Range {
    Range {
        start: &raw const __stack_guard as u64,
        end: &raw const __stack_bottom as u64,
    }
}

/// The first hart's stack.
pub(super) fn stack() -> Range {
    Range {
        start: &raw const __stack_bottom as u64,
        end: &raw const __stack_top as u64,
    }
}

/// Top of the first hart's stack for reporting an overflow.
pub(super) fn emergency() -> u64 {
    &raw const emergency_top as u64
}

/// Virtual ranges of the image. They leave out only the guard page.
pub(super) fn sections() -> [(u64, u64, KernelAccess); 4] {
    let data = &raw const __data_start as u64;
    let end = &raw const __kernel_end as u64;
    [
        (start(), constants(), KernelAccess::Execute),
        (constants(), data, KernelAccess::Read),
        (data, guard().start, KernelAccess::ReadWrite),
        (guard().end, end, KernelAccess::ReadWrite),
    ]
}
