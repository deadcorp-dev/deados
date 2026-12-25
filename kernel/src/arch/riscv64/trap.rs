//! Supervisor traps: the timer, deliberate faults and fatal errors.
use super::{halt, image, sbi, timer};
use core::{
    arch::global_asm,
    fmt::Write,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

global_asm!(include_str!("trap.S"));

const INTERRUPT: usize = 1 << 63;
const TIMER: usize = INTERRUPT | 5;

/// Interrupted state, as trap.S saves it.
#[repr(C)]
struct Frame {
    pc: usize,
    /// Registers x1 to x31.
    registers: [usize; 31],
    status: usize,
    padding: usize,
}
const _: () = assert!(size_of::<Frame>() == 272 && size_of::<Frame>() % 16 == 0);

impl Frame {
    fn register(&mut self, number: usize) -> &mut usize {
        &mut self.registers[number - 1]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Fault {
    pub cause: usize,
    /// The address or instruction concerned, or zero if there is none.
    pub value: usize,
    pub pc: usize,
}

/// One of trap.S's actions, or something else without Rust frames to unwind.
pub(super) type Action = unsafe extern "C" fn(usize) -> usize;

#[repr(C)]
struct Outcome {
    value: usize,
    faulted: usize,
}

unsafe extern "C" {
    fn probe(action: Action, argument: usize, stack: *mut usize) -> Outcome;
    static probe_recover: u8;
}

/// Stack of the running `probe`, or zero.
static PROBE: AtomicUsize = AtomicUsize::new(0);
static CAUSE: AtomicUsize = AtomicUsize::new(0);
static VALUE: AtomicUsize = AtomicUsize::new(0);
static PC: AtomicUsize = AtomicUsize::new(0);
static REPORTING: AtomicBool = AtomicBool::new(false);

/// Run an action and return its result, or the fault that ended it.
///
/// # Safety
/// The action is sound if it does not fault, and nothing else runs.
pub(super) unsafe fn attempt(action: Action, argument: usize) -> Result<usize, Fault> {
    // SAFETY: the handler resumes only at `probe_recover`, on this stack.
    let outcome = unsafe { probe(action, argument, PROBE.as_ptr()) };
    PROBE.store(0, Ordering::Relaxed);
    if outcome.faulted == 0 {
        return Ok(outcome.value);
    }
    Err(Fault {
        cause: CAUSE.load(Ordering::Relaxed),
        value: VALUE.load(Ordering::Relaxed),
        pc: PC.load(Ordering::Relaxed),
    })
}

fn name(cause: usize) -> &'static str {
    match cause {
        0 => "misaligned instruction",
        1 => "instruction access fault",
        2 => "illegal instruction",
        3 => "breakpoint",
        4 => "misaligned load",
        5 => "load access fault",
        6 => "misaligned store",
        7 => "store access fault",
        8 | 9 => "system call",
        12 => "instruction page fault",
        13 => "load page fault",
        15 => "store page fault",
        18 => "software check",
        19 => "hardware error",
        cause if cause & INTERRUPT != 0 => "unexpected interrupt",
        _ => "unknown trap",
    }
}

#[unsafe(no_mangle)]
extern "C" fn riscv64_trap(frame: &mut Frame, cause: usize, value: usize) {
    if cause == TIMER {
        return timer::interrupt();
    }
    let pc = frame.pc;
    let stack = PROBE.swap(0, Ordering::Relaxed);
    if stack != 0 && cause & INTERRUPT == 0 {
        CAUSE.store(cause, Ordering::Relaxed);
        VALUE.store(value, Ordering::Relaxed);
        PC.store(pc, Ordering::Relaxed);
        frame.pc = &raw const probe_recover as usize;
        *frame.register(2) = stack;
        *frame.register(11) = 1;
        return;
    }
    // Reporting may fail in the same way as the code it reports.
    if REPORTING.swap(true, Ordering::Relaxed) {
        halt();
    }
    let guard = image::guard();
    let overflow = (guard.start..guard.end).contains(&(value as u64));
    let mut console = sbi::Console;
    let _ = writeln!(
        console,
        "deados: riscv64 stopped: {}{} cause={:#x} value={value:#x} pc={pc:#x} status={:#x}",
        name(cause),
        if overflow {
            " from a kernel stack overflow"
        } else {
            ""
        },
        cause,
        frame.status,
    );
    for (index, value) in frame.registers.iter().enumerate() {
        let end = if index % 4 == 3 || index == 30 {
            "\n"
        } else {
            ""
        };
        let _ = write!(console, " x{:<2}={value:016x}{end}", index + 1);
    }
    halt()
}
