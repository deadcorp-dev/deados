//! The supervisor timer: a deadline on the counter that all harts share.
use super::{
    sbi,
    trap::{Action, attempt},
};
use core::{
    arch::asm,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

const NEVER: u64 = u64::MAX;
/// Timer interrupt enable in `sie`.
const ENABLE: usize = 1 << 5;

unsafe extern "C" {
    fn probe_deadline(deadline: usize) -> usize;
}

/// Whether the hart has its own deadline register (Sstc). Otherwise the
/// firmware sets the timer, which costs a call each time.
static DIRECT: AtomicBool = AtomicBool::new(false);
static DEADLINE: AtomicU64 = AtomicU64::new(NEVER);
static INTERVAL: AtomicU64 = AtomicU64::new(0);
static TICKS: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU64 = AtomicU64::new(0);

pub(super) fn now() -> u64 {
    let value;
    // SAFETY: reads the counter.
    unsafe { asm!("rdtime {}", out(reg) value, options(nomem, nostack)) };
    value
}

fn arm(deadline: u64) {
    if DIRECT.load(Ordering::Relaxed) {
        // SAFETY: `detect` found that this register, stimecmp, is available.
        unsafe { asm!("csrw 0x14d, {}", in(reg) deadline, options(nomem, nostack)) };
    } else {
        sbi::set_timer(deadline).expect("firmware timer");
    }
}

/// Find out how to set the timer, and leave it off. The device tree cannot
/// tell, because the firmware must also have enabled the register.
pub(super) fn detect() -> &'static str {
    // SAFETY: only moves the deadline out of reach, or faults.
    let direct = unsafe { attempt(probe_deadline as Action, NEVER as usize) }.is_ok();
    DIRECT.store(direct, Ordering::Relaxed);
    if direct { "sstc" } else { "sbi" }
}

/// Interrupt every `interval` counts, beginning one interval from now.
/// Interrupts must be masked in `sstatus`.
pub(super) fn start(interval: u64) {
    let deadline = now() + interval;
    INTERVAL.store(interval, Ordering::Relaxed);
    TICKS.store(0, Ordering::Relaxed);
    MISSED.store(0, Ordering::Relaxed);
    DEADLINE.store(deadline, Ordering::Relaxed);
    arm(deadline);
    // SAFETY: the trap handler is installed and handles this interrupt.
    unsafe { asm!("csrs sie, {}", in(reg) ENABLE, options(nomem, nostack)) };
}

pub(super) fn stop() {
    // SAFETY: masks one interrupt source.
    unsafe { asm!("csrc sie, {}", in(reg) ENABLE, options(nomem, nostack)) };
    arm(NEVER);
}

pub(super) fn interrupt() {
    let deadline = DEADLINE.load(Ordering::Relaxed);
    let Some(late) = now().checked_sub(deadline) else {
        // The interrupt can stay pending for a moment after a new deadline.
        return;
    };
    // Skip the ticks that a stalled processor could not take in time.
    let interval = INTERVAL.load(Ordering::Relaxed);
    let missed = late / interval;
    let next = deadline + (missed + 1) * interval;
    DEADLINE.store(next, Ordering::Relaxed);
    TICKS.fetch_add(1, Ordering::Relaxed);
    MISSED.fetch_add(missed, Ordering::Relaxed);
    arm(next);
}

/// Sleep until `count` ticks have been taken. Returns how many were missed.
pub(super) fn wait(count: u64) -> u64 {
    while TICKS.load(Ordering::Relaxed) < count {
        // SAFETY: with interrupts masked, a tick that arrives after the check
        // above still ends the sleep. It is then taken in between.
        unsafe {
            asm!(
                "wfi",
                "csrsi sstatus, 2",
                "csrci sstatus, 2",
                options(nostack)
            )
        };
    }
    MISSED.load(Ordering::Relaxed)
}
