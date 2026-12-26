//! The supervisor timer: a deadline on the counter that all harts share.
use super::{
    hart, sbi,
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

/// One hart's timer. Only that hart uses it.
pub(super) struct Timer {
    /// Whether the hart has its own deadline register (Sstc). Otherwise the
    /// firmware sets the timer, which costs a call each time.
    direct: AtomicBool,
    deadline: AtomicU64,
    /// Zero for a single interrupt.
    interval: AtomicU64,
    ticks: AtomicU64,
    missed: AtomicU64,
}

impl Timer {
    pub const fn new() -> Self {
        Self {
            direct: AtomicBool::new(false),
            deadline: AtomicU64::new(NEVER),
            interval: AtomicU64::new(0),
            ticks: AtomicU64::new(0),
            missed: AtomicU64::new(0),
        }
    }
}

pub(super) fn now() -> u64 {
    let value;
    // SAFETY: reads the counter.
    unsafe { asm!("rdtime {}", out(reg) value, options(nomem, nostack)) };
    value
}

fn arm(deadline: u64) {
    if hart::current().timer.direct.load(Ordering::Relaxed) {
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
    let timer = &hart::current().timer;
    timer.direct.store(direct, Ordering::Relaxed);
    if direct { "sstc" } else { "sbi" }
}

/// Interrupt every `interval` counts, beginning one interval from now.
pub(super) fn start(interval: u64) {
    let timer = &hart::current().timer;
    timer.interval.store(interval, Ordering::Relaxed);
    timer.ticks.store(0, Ordering::Relaxed);
    timer.missed.store(0, Ordering::Relaxed);
    at(now() + interval);
}

/// Interrupt once, in place of `start`. It has no effect to do so again with
/// the same deadline.
pub(super) fn once(deadline: u64) {
    let timer = &hart::current().timer;
    if timer.interval.swap(0, Ordering::Relaxed) != 0
        || timer.deadline.load(Ordering::Relaxed) != deadline
    {
        at(deadline);
    }
}

fn at(deadline: u64) {
    hart::current()
        .timer
        .deadline
        .store(deadline, Ordering::Relaxed);
    arm(deadline);
    // SAFETY: the trap handler is installed and handles this interrupt.
    unsafe { asm!("csrs sie, {}", in(reg) ENABLE, options(nomem, nostack)) };
}

pub(super) fn stop() {
    // SAFETY: masks one interrupt source.
    unsafe { asm!("csrc sie, {}", in(reg) ENABLE, options(nomem, nostack)) };
    hart::current()
        .timer
        .deadline
        .store(NEVER, Ordering::Relaxed);
    arm(NEVER);
}

pub(super) fn interrupt() {
    let timer = &hart::current().timer;
    let deadline = timer.deadline.load(Ordering::Relaxed);
    let Some(late) = now().checked_sub(deadline) else {
        // An old deadline passed just when this one was set. QEMU can then keep
        // the interrupt pending until the deadline is set again.
        arm(deadline);
        return;
    };
    let interval = timer.interval.load(Ordering::Relaxed);
    let next = if interval == 0 {
        NEVER
    } else {
        // Skip the ticks that a stalled processor could not take in time.
        let missed = late / interval;
        timer.ticks.fetch_add(1, Ordering::Relaxed);
        timer.missed.fetch_add(missed, Ordering::Relaxed);
        deadline + (missed + 1) * interval
    };
    timer.deadline.store(next, Ordering::Relaxed);
    arm(next);
}

/// Sleep until `count` ticks have been taken. Returns how many were missed.
pub(super) fn wait(count: u64) -> u64 {
    let timer = &hart::current().timer;
    while timer.ticks.load(Ordering::Relaxed) < count {
        hart::sleep();
    }
    timer.missed.load(Ordering::Relaxed)
}
