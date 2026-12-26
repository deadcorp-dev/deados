//! Test-only DLL for riscv64_program.rs. Its exports are listed in
//! scripts/verify_riscv.py.
#![no_std]
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

unsafe extern "C" {
    fn NtYieldExecution() -> i32;
}

static NAMES: [&str; 3] = ["zero", "one", "two"];
static CALLS: AtomicU64 = AtomicU64::new(100);
static EMPTY: AtomicU64 = AtomicU64::new(0);

/// More arguments than registers for them
#[unsafe(no_mangle)]
pub extern "C" fn Weigh(
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    e: u64,
    f: u64,
    g: u64,
    h: u64,
    i: u64,
    j: u64,
) -> u64 {
    [a, b, c, d, e, f, g, h, i, j]
        .into_iter()
        .zip(1..)
        .map(|(value, weight)| value * weight)
        .sum()
}

/// Floating-point arguments use other registers.
#[unsafe(no_mangle)]
pub extern "C" fn Mix(scale: f64, count: u32, offset: f32) -> f64 {
    scale * f64::from(count) + f64::from(offset)
}

/// SAFETY: the callback accepts the value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Apply(callback: extern "C" fn(u64) -> u64, value: u64) -> u64 {
    callback(callback(value))
}

/// The table holds addresses that change when the DLL moves.
/// SAFETY: `length` may be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Name(index: usize, length: *mut usize) -> *const u8 {
    let name = NAMES[core::hint::black_box(index)];
    // SAFETY: as the caller promises.
    unsafe { length.write(name.len()) };
    name.as_ptr()
}

/// Data and zeroed data can be written. The import works from here too.
#[unsafe(no_mangle)]
pub extern "C" fn Count() -> u64 {
    // SAFETY: a service without arguments.
    let status = unsafe { NtYieldExecution() };
    CALLS.fetch_add(1, Relaxed) + EMPTY.fetch_add(1, Relaxed) + status as u64
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
