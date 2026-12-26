//! Traps: interrupts, user code, deliberate faults and fatal errors.
use super::{hart, park, sbi, timer};
use core::{
    arch::{asm, global_asm},
    fmt::Write,
    sync::atomic::{AtomicUsize, Ordering},
};

global_asm!(include_str!("trap.S"));

const INTERRUPT: usize = 1 << 63;
pub(super) const SOFTWARE: usize = INTERRUPT | 1;
pub(super) const TIMER: usize = INTERRUPT | 5;
pub(super) const ILLEGAL: usize = 2;
pub(super) const BREAKPOINT: usize = 3;
pub(super) const SYSTEM_CALL: usize = 8;
pub(super) const FETCH: usize = 12;
pub(super) const LOAD: usize = 13;
pub(super) const STORE: usize = 15;
/// The trap came from the kernel.
const SPP: usize = 1 << 8;

/// Interrupted state, as trap.S saves it.
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct Frame {
    pub pc: usize,
    /// Registers x1 to x31.
    registers: [usize; 31],
    /// `sstatus`
    pub status: usize,
    padding: usize,
}
const _: () = assert!(size_of::<Frame>() == 272 && size_of::<Frame>() % 16 == 0);

impl Frame {
    /// A user thread that starts with zero in every register. Floating-point
    /// and vector registers are off until float.rs turns them on.
    pub fn user(pc: usize) -> Self {
        /// Interrupts are on in user mode.
        const SPIE: usize = 1 << 5;
        /// Kernel origin and interrupts, access to user pages, and the three
        /// states of optional registers.
        const CLEAR: usize = SPP | 1 << 1 | 1 << 18 | 3 << 9 | 3 << 13 | 3 << 15;
        let status: usize;
        // SAFETY: only reads a register.
        unsafe { asm!("csrr {}, sstatus", out(reg) status, options(nomem, nostack)) };
        Self {
            pc,
            registers: [0; 31],
            status: status & !CLEAR | SPIE,
            padding: 0,
        }
    }

    /// One of x1 to x31.
    pub fn register(&mut self, number: usize) -> &mut usize {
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
    fn trap_entry();
    fn user_run(frame: &Frame);
    fn user_leave() -> !;
}

/// A hart's running `attempt`, and the fault that ended it.
pub(super) struct Probe {
    /// Stack to continue on, or zero.
    stack: AtomicUsize,
    cause: AtomicUsize,
    value: AtomicUsize,
    pc: AtomicUsize,
}

impl Probe {
    pub const fn new() -> Self {
        Self {
            stack: AtomicUsize::new(0),
            cause: AtomicUsize::new(0),
            value: AtomicUsize::new(0),
            pc: AtomicUsize::new(0),
        }
    }
}

/// Handle this hart's traps here.
///
/// # Safety
/// `tp` and `sscratch` are set up as trap.S needs them.
pub(super) unsafe fn install() {
    // SAFETY: the entry is aligned, and the caller has prepared the rest.
    unsafe { asm!("csrw stvec, {}", in(reg) trap_entry as *const u8, options(nostack)) };
}

/// Handles a trap from user code. It gets the cause and the value that belongs
/// to it. The frame is what continues afterwards.
pub(super) type Handler = fn(&mut Frame, usize, usize);

/// Run user code until its trap handler calls `leave`.
///
/// # Safety
/// The user address space that the frame belongs to is active.
pub(super) unsafe fn run(frame: &Frame, handler: Handler) {
    let hart = hart::current();
    hart.handler.store(handler as usize, Ordering::Relaxed);
    // SAFETY: user code cannot reach the kernel's memory.
    unsafe { user_run(frame) }
}

/// End `run`. The caller is a trap handler that holds nothing which must be
/// dropped.
pub(super) fn leave() -> ! {
    // SAFETY: only handlers call this, below a trap from user code.
    unsafe { user_leave() }
}

/// Run an action and return its result, or the fault that ended it.
///
/// # Safety
/// The action is sound if it does not fault.
pub(super) unsafe fn attempt(action: Action, argument: usize) -> Result<usize, Fault> {
    let state = &hart::current().probe;
    // SAFETY: the handler resumes only at `probe_recover`, on this stack.
    let outcome = unsafe { probe(action, argument, state.stack.as_ptr()) };
    state.stack.store(0, Ordering::Relaxed);
    if outcome.faulted == 0 {
        return Ok(outcome.value);
    }
    Err(Fault {
        cause: state.cause.load(Ordering::Relaxed),
        value: state.value.load(Ordering::Relaxed),
        pc: state.pc.load(Ordering::Relaxed),
    })
}

pub(super) fn name(cause: usize) -> &'static str {
    match cause {
        0 => "misaligned instruction",
        1 => "instruction access fault",
        ILLEGAL => "illegal instruction",
        BREAKPOINT => "breakpoint",
        4 => "misaligned load",
        5 => "load access fault",
        6 => "misaligned store",
        7 => "store access fault",
        SYSTEM_CALL | 9 => "system call",
        FETCH => "instruction page fault",
        LOAD => "load page fault",
        STORE => "store page fault",
        18 => "software check",
        19 => "hardware error",
        cause if cause & INTERRUPT != 0 => "unexpected interrupt",
        _ => "unknown trap",
    }
}

#[unsafe(no_mangle)]
extern "C" fn riscv64_trap(frame: &mut Frame, cause: usize, value: usize) {
    match cause {
        TIMER => timer::interrupt(),
        SOFTWARE => hart::interrupted(),
        _ => {}
    }
    if frame.status & SPP == 0 {
        let handler = hart::current().handler.load(Ordering::Relaxed);
        // SAFETY: `run` has stored a handler before any user code runs.
        let handler = unsafe { core::mem::transmute::<usize, Handler>(handler) };
        return handler(frame, cause, value);
    }
    if matches!(cause, TIMER | SOFTWARE) {
        return;
    }
    let pc = frame.pc;
    let hart = hart::current();
    let probe = &hart.probe;
    let stack = probe.stack.swap(0, Ordering::Relaxed);
    if stack != 0 && cause & INTERRUPT == 0 {
        probe.cause.store(cause, Ordering::Relaxed);
        probe.value.store(value, Ordering::Relaxed);
        probe.pc.store(pc, Ordering::Relaxed);
        frame.pc = &raw const probe_recover as usize;
        *frame.register(2) = stack;
        *frame.register(11) = 1;
        return;
    }
    hart::stop_others();
    let mut console = sbi::Console;
    let _ = writeln!(
        console,
        "deados: riscv64 stopped: {}{} hart={} cause={:#x} value={value:#x} pc={pc:#x} status={:#x}",
        name(cause),
        if hart.overflowed(value as u64) {
            " from a kernel stack overflow"
        } else {
            ""
        },
        hart.slot,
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
    park()
}
