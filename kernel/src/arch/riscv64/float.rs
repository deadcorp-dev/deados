//! Floating-point and vector registers. The kernel does not use them, so they
//! keep what the last user thread left until another one needs them.
use super::{
    hart,
    trap::{Action, Frame, attempt},
};
use crate::arch::physical::window;
use core::{
    arch::{asm, global_asm},
    mem::offset_of,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::*},
};
use deados_kernel::memory::{self, Frame as Page, PAGE_BYTES, PhysicalMemory};

/// Bytes in the longest vector register that a thread's page has room for
const LONGEST: usize = 64;

/// A thread's registers while they are not in a hart
#[repr(C)]
struct Registers {
    floats: [u64; 32],
    fcsr: usize,
    vstart: usize,
    vcsr: usize,
    vl: usize,
    vtype: usize,
    /// One after the other, without gaps if they are shorter than the longest
    vectors: Vectors,
}
#[repr(C, align(64))]
struct Vectors([u8; 32 * LONGEST]);
const _: () = assert!(size_of::<Registers>() <= PAGE_BYTES as usize);

global_asm!(
    include_str!("float.S"),
    fcsr = const offset_of!(Registers, fcsr),
    vstart = const offset_of!(Registers, vstart),
    vcsr = const offset_of!(Registers, vcsr),
    vl = const offset_of!(Registers, vl),
    vtype = const offset_of!(Registers, vtype),
    vectors = const offset_of!(Registers, vectors),
);

unsafe extern "C" {
    fn float_probe(unused: usize) -> usize;
    fn vector_probe(unused: usize) -> usize;
    fn float_save(registers: *mut Registers);
    fn float_load(registers: *const Registers);
    fn vector_save(registers: *mut Registers);
    fn vector_load(registers: *const Registers);
}

/// One of the two fields in `sstatus` that turn on optional registers. A
/// processor without the registers keeps the field at zero.
#[derive(Clone, Copy)]
struct Field(u32);
const FLOATS: Field = Field(13);
const VECTORS: Field = Field(9);

// States of a field
const OFF: usize = 0;
/// Nothing in them needs to be kept.
const INITIAL: usize = 1;
/// The same as in the thread's page
const CLEAN: usize = 2;
const DIRTY: usize = 3;

impl Field {
    fn get(self, status: usize) -> usize {
        status >> self.0 & 3
    }

    fn set(self, status: &mut usize, state: usize) {
        *status = *status & !(3 << self.0) | state << self.0;
    }
}

/// Let the kernel access the registers, or not.
fn access(allowed: bool) {
    let fields = 3usize << FLOATS.0 | 3 << VECTORS.0;
    // SAFETY: compiled kernel code never touches these registers.
    unsafe {
        if allowed {
            asm!("csrs sstatus, {}", in(reg) fields, options(nostack));
        } else {
            asm!("csrc sstatus, {}", in(reg) fields, options(nostack));
        }
    }
}

const UNKNOWN: usize = usize::MAX;
static HAS_FLOATS: AtomicBool = AtomicBool::new(true);
/// Bytes in a vector register, or zero if programs cannot use them.
static VECTOR_BYTES: AtomicUsize = AtomicUsize::new(UNKNOWN);

/// Find out what every hart has. Threads can move, so only that counts.
pub(super) fn detect() -> (bool, usize) {
    hart::everywhere(|| {
        let has = |probe: Action| {
            access(true);
            // SAFETY: the probes change nothing that anything uses.
            let result = unsafe { attempt(probe, 0) };
            access(false);
            result.ok()
        };
        HAS_FLOATS.fetch_and(has(float_probe).is_some(), Relaxed);
        let bytes = has(vector_probe)
            .filter(|&bytes| bytes.is_power_of_two() && (16..=LONGEST).contains(&bytes))
            .unwrap_or(0);
        if let Err(other) = VECTOR_BYTES.compare_exchange(UNKNOWN, bytes, Relaxed, Relaxed)
            && other != bytes
        {
            VECTOR_BYTES.store(0, Relaxed);
        }
    });
    (HAS_FLOATS.load(Relaxed), vector_bytes())
}

pub(super) fn vector_bytes() -> usize {
    VECTOR_BYTES.load(Relaxed)
}

/// The vector registers do not survive a system call, which saves the time to
/// store them.
pub(super) fn system_call(frame: &mut Frame) {
    if VECTORS.get(frame.status) != OFF {
        VECTORS.set(&mut frame.status, INITIAL);
    }
}

/// The registers of one thread. Its frame says which of them it uses.
pub(super) struct State {
    page: Page,
    /// Where they were last loaded: a hart's slot and one, or zero.
    hart: usize,
}

impl State {
    /// Registers that all contain zero
    pub fn new(memory: &mut PhysicalMemory<'_>) -> Result<Self, memory::Error> {
        let page = memory.allocate()?;
        // SAFETY: the page is new, and the window covers it.
        unsafe { window::<Registers>(page.address()).write_bytes(0, 1) };
        Ok(Self { page, hart: 0 })
    }

    /// Give back the memory of a thread that has ended.
    pub fn release(self, memory: &mut PhysicalMemory<'_>) {
        memory.release(self.page).expect("page for registers");
    }

    fn registers(&self) -> *mut Registers {
        window(self.page.address())
    }

    /// Whether this hart still has these registers. If not, it will.
    fn load_here(&mut self) -> bool {
        let hart = hart::current();
        let page = self.page.address();
        let kept = hart.registers.swap(page, Relaxed) == page && self.hart == hart.slot + 1;
        self.hart = hart.slot + 1;
        !kept
    }

    /// The running thread has met an illegal instruction. If the reason is
    /// that it has not used some registers before, turn them on.
    pub fn enable(&mut self, frame: &mut Frame) -> bool {
        // Vector instructions can need both, one after the other.
        let floats = FLOATS.get(frame.status) == OFF && HAS_FLOATS.load(Relaxed);
        if !floats && (VECTORS.get(frame.status) != OFF || vector_bytes() == 0) {
            return false;
        }
        self.load_here();
        access(true);
        // SAFETY: the page still has zeros for registers that were off.
        unsafe {
            if floats {
                float_load(self.registers());
                FLOATS.set(&mut frame.status, CLEAN);
            } else {
                vector_load(self.registers());
                VECTORS.set(&mut frame.status, INITIAL);
            }
        }
        true
    }

    /// The thread leaves this hart. Afterwards, any hart can restore it.
    pub fn save(&self, frame: &mut Frame) {
        access(true);
        // SAFETY: this hart has the thread's registers, or it uses none.
        unsafe {
            if FLOATS.get(frame.status) == DIRTY {
                float_save(self.registers());
                FLOATS.set(&mut frame.status, CLEAN);
            }
            if VECTORS.get(frame.status) == DIRTY {
                vector_save(self.registers());
                VECTORS.set(&mut frame.status, CLEAN);
            }
        }
    }

    /// The thread is about to run on this hart.
    pub fn restore(&mut self, frame: &Frame) {
        let (floats, vectors) = (FLOATS.get(frame.status), VECTORS.get(frame.status));
        if (floats, vectors) == (OFF, OFF) || !self.load_here() {
            return;
        }
        access(true);
        // SAFETY: `save` has stored them. Vector registers without a value
        // get an old one of this thread, never another thread's.
        unsafe {
            if floats != OFF {
                float_load(self.registers());
            }
            if vectors != OFF {
                vector_load(self.registers());
            }
        }
    }
}
