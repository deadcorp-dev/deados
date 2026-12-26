//! The processors: what each keeps for itself, starting them, and
//! interrupting one from another.
use super::{image, paging, sbi, timer, trap};
use core::{
    arch::asm,
    mem::offset_of,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*, fence},
};
use deados_kernel::memory::{Error, PAGE_BYTES, PhysicalMemory, Range};

/// The BPI-F3 has eight.
pub(super) const MAX_HARTS: usize = 16;
const STACK: u64 = 1 << 20;
const EMERGENCY: u64 = 16 << 10;
/// Trap handlers get at least this much of the stack.
const RESERVE: u64 = 8192;
/// Software interrupt, in `sie` and `sip`.
const SOFTWARE: usize = 1 << 1;

/// In the kernel, `tp` points to the running hart's record.
#[repr(C, align(64))]
pub(super) struct Hart {
    // trap.S uses these, up to `resume`.
    scratch: [AtomicUsize; 2],
    /// The stack that traps from the kernel may use, less the reserve.
    lowest: AtomicUsize,
    room: AtomicUsize,
    /// Top of a stack for reporting that the other one has overflowed.
    emergency: AtomicUsize,
    /// Kernel stack pointer while user code runs.
    resume: AtomicUsize,
    pub slot: usize,
    /// The firmware's number for this hart.
    id: AtomicUsize,
    /// One of the states below
    state: AtomicU32,
    /// The last round of `everywhere` that this hart has finished.
    round: AtomicU32,
    /// The user address space in use, or zero.
    pub root: AtomicU64,
    /// Another hart wants this one to leave its address space.
    leave: AtomicBool,
    /// The user code that this hart has seen, as paging.rs counts it.
    pub code: AtomicU32,
    pub timer: timer::Timer,
    pub probe: trap::Probe,
    /// What handles traps from user code.
    pub handler: AtomicUsize,
    /// Page of the thread whose floating-point and vector registers this hart
    /// was the last to load.
    pub registers: AtomicU64,
}
const _: () = assert!(
    offset_of!(Hart, scratch) == 0
        && offset_of!(Hart, lowest) == 16
        && offset_of!(Hart, room) == 24
        && offset_of!(Hart, emergency) == 32
        && offset_of!(Hart, resume) == 40
);

const OFFLINE: u32 = 0;
const ONLINE: u32 = 1;
/// It did not start in time, and the others go on without it.
const LATE: u32 = 2;

static HARTS: [Hart; MAX_HARTS] = {
    let mut harts = [const { Hart::new() }; MAX_HARTS];
    let mut slot = 0;
    while slot < MAX_HARTS {
        harts[slot].slot = slot;
        slot += 1;
    }
    harts
};
static WORK: AtomicUsize = AtomicUsize::new(0);
static ROUND: AtomicU32 = AtomicU32::new(0);
static STOPPED: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn hart_entry();
}

impl Hart {
    const fn new() -> Self {
        Self {
            scratch: [const { AtomicUsize::new(0) }; 2],
            lowest: AtomicUsize::new(0),
            room: AtomicUsize::new(0),
            emergency: AtomicUsize::new(0),
            resume: AtomicUsize::new(0),
            slot: 0,
            id: AtomicUsize::new(0),
            state: AtomicU32::new(OFFLINE),
            round: AtomicU32::new(0),
            root: AtomicU64::new(0),
            leave: AtomicBool::new(false),
            code: AtomicU32::new(0),
            timer: timer::Timer::new(),
            probe: trap::Probe::new(),
            handler: AtomicUsize::new(0),
            registers: AtomicU64::new(0),
        }
    }

    fn assign(&self, id: usize, stack: Range, emergency: u64) {
        self.id.store(id, Relaxed);
        self.lowest.store((stack.start + RESERVE) as usize, Relaxed);
        self.room
            .store((stack.end - stack.start - RESERVE) as usize, Relaxed);
        self.emergency.store(emergency as usize, Relaxed);
    }

    /// End of the unmapped page below this hart's stack
    pub fn bottom(&self) -> u64 {
        self.lowest.load(Relaxed) as u64 - RESERVE
    }

    pub fn overflowed(&self, address: u64) -> bool {
        (self.bottom() - PAGE_BYTES..self.bottom()).contains(&address)
    }

    /// Settle whether this hart takes part.
    fn change(&self, state: u32) -> bool {
        self.state
            .compare_exchange(OFFLINE, state, AcqRel, Relaxed)
            .is_ok()
    }
}

/// The running hart's record.
pub(super) fn current() -> &'static Hart {
    let hart: *const Hart;
    // SAFETY: reads the register that `adopt` or entry.S has set.
    unsafe { asm!("mv {}, tp", out(reg) hart, options(nomem, nostack, preserves_flags)) };
    // SAFETY: it always points into HARTS while the kernel runs.
    unsafe { &*hart }
}

/// Give the first hart its record and handle its traps from now on.
///
/// # Safety
/// The first call in the kernel, on the boot stack.
pub(super) unsafe fn adopt(id: usize) {
    let hart = &HARTS[0];
    hart.assign(id, image::stack(), image::emergency());
    // SAFETY: the compiler never uses tp. Zero in sscratch means that the
    // kernel is running.
    unsafe {
        asm!("mv tp, {}", "csrw sscratch, zero", in(reg) hart, options(nostack));
        trap::install();
        asm!("csrs sie, {}", in(reg) SOFTWARE, options(nostack));
    }
    hart.change(ONLINE);
}

/// Give other listed harts a record and a stack. Their number is returned.
pub(super) fn prepare(
    listed: &[u64],
    memory: &mut PhysicalMemory<'_>,
    space: &mut paging::Space,
) -> Result<usize, Error> {
    let boot = current().id.load(Relaxed) as u64;
    let mut count = 0;
    let others = listed.iter().filter(|&&id| id != boot);
    for (hart, &id) in HARTS[1..].iter().zip(others) {
        // The run is never released, like the harts that use it.
        let run = memory.allocate_run(((EMERGENCY + STACK) / PAGE_BYTES) as usize)?;
        let (emergency, stack) = space
            .stack(hart.slot, run.address(), EMERGENCY, STACK)
            .map_err(|_| Error::Exhausted)?;
        hart.assign(id as usize, stack, emergency.end);
        count += 1;
    }
    Ok(count)
}

/// Start the harts that have been prepared, and wait until they run.
pub(super) fn start(count: usize, frequency: u64) -> usize {
    let entry = image::physical(hart_entry as *const u8) as usize;
    let mut requested = 0u32;
    fence(SeqCst);
    for hart in &HARTS[1..=count] {
        let record = &raw const *hart as usize;
        if sbi::start_hart(hart.id.load(Relaxed), entry, record).is_ok() {
            requested |= 1 << hart.slot;
        }
    }
    let deadline = timer::now() + frequency;
    while online() & requested != requested && timer::now() < deadline {
        core::hint::spin_loop();
    }
    for hart in &HARTS[1..=count] {
        hart.change(LATE);
    }
    online().count_ones() as usize
}

/// The harts that run the kernel, as a set of slots.
pub(super) fn online() -> u32 {
    HARTS
        .iter()
        .filter(|hart| hart.state.load(Acquire) == ONLINE)
        .fold(0, |mask, hart| mask | 1 << hart.slot)
}

fn members(slots: u32) -> impl Iterator<Item = &'static Hart> {
    HARTS.iter().filter(move |hart| slots & 1 << hart.slot != 0)
}

/// Interrupt a set of harts. One that waits in `sleep` then continues.
pub(super) fn interrupt(slots: u32) {
    try_interrupt(slots).expect("firmware interrupt between harts");
}

fn try_interrupt(slots: u32) -> Result<(), isize> {
    fence(SeqCst);
    let mut rest = slots;
    while let Some(first) = members(rest).next() {
        // The firmware takes sets of 64 consecutive numbers.
        let base = first.id.load(Relaxed) & !63;
        let mut set = 0;
        for hart in members(rest) {
            let id = hart.id.load(Relaxed);
            if id & !63 == base {
                set |= 1 << (id & 63);
                rest &= !(1 << hart.slot);
            }
        }
        sbi::interrupt(set, base)?;
    }
    Ok(())
}

/// Handle an interrupt from another hart.
pub(super) fn interrupted() {
    // SAFETY: only acknowledges the interrupt. What it is about is read
    // afterwards, so a request that comes later interrupts again.
    unsafe { asm!("csrc sip, {}", in(reg) SOFTWARE, options(nostack)) };
    answer();
}

/// Do what other harts have asked of this one.
pub(super) fn answer() {
    if STOPPED.load(Acquire) {
        super::park();
    }
    let leave = &current().leave;
    if leave.load(Relaxed) && leave.swap(false, Acquire) {
        paging::leave();
    }
}

/// Stop the other harts for good, because this one cannot continue. This
/// returns only once, so that there is one report of the first failure.
pub(super) fn stop_others() {
    if STOPPED.swap(true, AcqRel) {
        super::park();
    }
    // Without it, they stop when they next wait for a lock.
    let _ = try_interrupt(online() & !(1 << current().slot));
}

/// End the use of an address space on every hart, so that it can change. The
/// caller holds the lock that harts need to enter it again. So only one hart
/// at a time waits here, and those that wait for the lock still answer.
pub(super) fn evict(root: u64) {
    let this = current();
    let uses = |hart: &Hart| hart.root.load(Acquire) == root;
    if uses(this) {
        paging::leave();
    }
    let slots = HARTS
        .iter()
        .filter(|hart| uses(hart))
        .fold(0, |mask, hart| {
            hart.leave.store(true, Release);
            mask | 1 << hart.slot
        });
    if slots != 0 {
        interrupt(slots);
        while members(slots).any(uses) {
            core::hint::spin_loop();
        }
    }
}

/// Wait for an interrupt and take it.
pub(super) fn sleep() {
    // SAFETY: interrupts are masked, so one that arrives after the caller's
    // last check still ends the wait. It is then taken in between.
    unsafe {
        asm!(
            "wfi",
            "csrsi sstatus, 2",
            "csrci sstatus, 2",
            options(nostack)
        )
    };
}

/// Run a function on every hart at once, and wait until all have returned.
pub(super) fn everywhere(work: fn()) {
    WORK.store(work as usize, Relaxed);
    let round = ROUND.load(Relaxed) + 1;
    ROUND.store(round, Release);
    let others = online() & !(1 << current().slot);
    interrupt(others);
    work();
    while members(others).any(|hart| hart.round.load(Acquire) != round) {
        core::hint::spin_loop();
    }
}

/// Where entry.S continues on every hart but the first.
#[unsafe(no_mangle)]
extern "C" fn riscv64_hart() -> ! {
    let hart = current();
    timer::detect();
    // SAFETY: `interrupted` handles this interrupt.
    unsafe { asm!("csrs sie, {}", in(reg) SOFTWARE, options(nostack)) };
    if !hart.change(ONLINE) {
        super::park();
    }
    loop {
        let round = ROUND.load(Acquire);
        if hart.round.load(Relaxed) == round {
            sleep();
            continue;
        }
        // SAFETY: `everywhere` stored a function before this round.
        let work = unsafe { core::mem::transmute::<usize, fn()>(WORK.load(Relaxed)) };
        work();
        hart.round.store(round, Release);
    }
}
