//! Synchronous Gen6 RCS protocol for the RAM and opt-in board ports.
//! SNB PRM Vol 1 Part 3 sections 1.1.2, 1.1.5 and 1.1.6,
//! and Vol 1 Part 2 p. 61 (render page fault).
use super::super::FINAL_SLOT;
use super::{Case, Error, PAGE, Plan, START, TAIL};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub(in crate::graphics) enum Reg {
    Tail = 0x2030,
    Head = 0x2034,
    Base = 0x2038,
    Control = 0x203c,
    Mode = 0x209c,
    Parser = 0x20c0,
    Pending = 0x2134,
    Graphics = 0x2520,
    Status = 0x4080,
    Fault = 0x4094,
}
use Reg::*;

const IDLE: u32 = 1 << 9;
const STOP: u32 = 1 << 8;
const SUSPEND_FLUSH: u32 = 1 << 15;
const PPGTT: u32 = 1 << 9;
const SYNC_FLUSH: u32 = 1 << 5;
const DISABLE_3D: u32 = 6;
const BEGIN: u32 = START as u32 * 4;
const MAX_POLLS: u32 = 100_000;
type Result<T> = core::result::Result<T, Error>;

/// The owner supplies exclusive access, an awake GT, ordered register I/O
/// and coherent views of the fixed mappings. A write may take effect even
/// if it reports an error. Once published, status and all referenced pages
/// must remain pinned for the boot, even on timeout or a failed stop.
/// The RAM implementation never publishes anything to a physical device.
pub(in crate::graphics) trait Port<const M: usize = { super::PAGES }> {
    fn read(&self, reg: Reg) -> u32;
    fn unclaimed_status(&self) -> bool {
        self.read(Status) == 0
    }
    fn write(&mut self, reg: Reg, value: u32) -> Result<()>;
    fn ticks(&self) -> u64;
    fn prepare(&mut self, plan: &Plan<M>, case: Case, first: bool) -> Result<()>;
    fn completion(&self) -> u64;
    fn verify(&self, plan: &Plan<M>, case: Case) -> Result<()>;
}

struct Engine<'a, P, const M: usize = { super::PAGES }> {
    port: &'a mut P,
    plan: &'a Plan<M>,
    timeout: u64,
}

impl<const M: usize, P: Port<M>> Engine<'_, P, M> {
    fn wait(&self, timeout: Error, ready: impl Fn(&P) -> Result<bool>) -> Result<()> {
        let start = self.port.ticks();
        for _ in 0..MAX_POLLS {
            let done = ready(self.port)?;
            if self.port.ticks().wrapping_sub(start) >= self.timeout {
                break;
            }
            if done {
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(timeout)
    }

    fn eligible(&self) -> bool {
        let p = &self.port;
        p.read(Control) == 0
            && p.read(Mode) & (IDLE | STOP | SUSPEND_FLUSH) == IDLE
            && p.read(Graphics) & PPGTT == 0
            && p.read(Parser) & (SYNC_FLUSH | DISABLE_3D) == 0
            && p.read(Pending) & 1 == 0
            && p.read(Fault) & 1 == 0
    }

    fn owned(&self) -> bool {
        self.port.read(Status) == self.plan.bases[0]
            && self.port.read(Base) == self.plan.bases[0] + PAGE
            && self.port.read(Graphics) & PPGTT == 0
            && self.port.read(Pending) & 1 == 0
    }

    fn set(&mut self, reg: Reg, value: u32) -> Result<()> {
        self.port.write(reg, value)?;
        if self.port.read(reg) != value {
            return Err(Error::Setup);
        }
        Ok(())
    }

    fn finished(&self, case: Case) -> Result<()> {
        self.wait(Error::Timeout, |p| {
            if p.read(Fault) & 1 != 0 {
                return Err(Error::Fault);
            }
            if !self.owned() || p.read(Tail) != TAIL || p.read(Control) != 1 {
                return Err(Error::Ownership);
            }
            let head = p.read(Head);
            let mode = p.read(Mode);
            if !(BEGIN..=TAIL).contains(&head)
                || head % 4 != 0
                || mode & (STOP | SUSPEND_FLUSH) != 0
            {
                return Err(Error::Ring);
            }
            // HEAD tracks parsing. The final PIPE_CONTROL store follows the
            // render/depth flush, and may become visible on a later poll.
            Ok(head == TAIL
                && p.completion() == case.marker_at(FINAL_SLOT, self.plan.generation)
                && mode & IDLE != 0)
        })
    }

    fn stop(&mut self) -> Result<()> {
        if !self.owned()
            || !matches!(self.port.read(Control), 0 | 1)
            || !matches!(self.port.read(Tail), BEGIN | TAIL)
        {
            return Err(Error::Ownership);
        }
        // MI_MODE and INSTPM use upper-half write masks. Only issue a
        // synchronizing flush after Stop Rings and Rings Idle are observed.
        self.port.write(Mode, (STOP << 16) | STOP)?;
        self.wait(Error::Shutdown, |p| {
            let mode = p.read(Mode);
            Ok(mode != u32::MAX && mode & (STOP | IDLE) == STOP | IDLE)
        })?;
        if !self.owned() || !matches!(self.port.read(Control), 0 | 1) {
            return Err(Error::Ownership);
        }
        self.set(Control, 0)?;
        self.port.write(Parser, (SYNC_FLUSH << 16) | SYNC_FLUSH)?;
        self.wait(Error::Shutdown, |p| Ok(p.read(Parser) & SYNC_FLUSH == 0))?;
        if !self.owned() || self.port.read(Control) != 0 {
            return Err(Error::Ownership);
        }
        self.port.write(Mode, STOP << 16)?;
        if self.port.read(Mode) & (STOP | IDLE | SUSPEND_FLUSH) != IDLE {
            return Err(Error::Shutdown);
        }
        Ok(())
    }

    fn ready_offset(&self, first: bool) -> Option<u32> {
        if !self.eligible() {
            return None;
        }
        if first {
            return (self.port.unclaimed_status()
                && [Head, Tail, Base].iter().all(|&r| self.port.read(r) == 0))
            .then_some(0);
        }
        // On the 8460p both offsets can read zero on a later wake. Only
        // accept that empty position on runtime re-entry, never between
        // boot draws. Both positions require our original base and HWS.
        let head = self.port.read(Head);
        (self.owned()
            && self.port.read(Tail) == head
            && (head == TAIL || (self.plan.generation != 0 && head == 0)))
            .then_some(head)
    }

    // Consume this controller. No failed or partially issued scene can be
    // retried, and the next scene cannot touch pages still in use.
    fn run(self) -> Result<()> {
        match self.draw(&Case::ALL, None)? {
            Output::Verified => Ok(()),
            Output::Rejected => Err(Error::Readback),
        }
    }

    fn draw(mut self, cases: &[Case], previous: Option<u64>) -> Result<Output> {
        if self.timeout == 0 {
            return Err(Error::Setup);
        }
        for (i, &case) in cases.iter().enumerate() {
            let first = self.plan.generation == 0 && i == 0;
            let offset = self.ready_offset(first).ok_or(if first {
                Error::Busy
            } else {
                Error::Ownership
            })?;
            if let Some(previous) = previous {
                // Check the retired generation before staging clears sync.
                if self.port.completion() != previous {
                    return Err(Error::Readback);
                }
            }
            self.port.prepare(self.plan, case, first)?;
            if self.ready_offset(first) != Some(offset) {
                return Err(Error::Ownership);
            }
            if self.port.completion() != 0 {
                return Err(Error::Setup);
            }
            // Only initialize HEAD on a disabled ring. Enable empty, then
            // advance TAIL over the kernel's single MI_BATCH_BUFFER_START.
            self.set(Head, BEGIN)?;
            self.set(Tail, BEGIN)?;
            if first {
                self.set(Base, self.plan.bases[0] + PAGE)?;
                if !self.eligible() || !self.port.unclaimed_status() {
                    return Err(Error::Ownership);
                }
                self.set(Status, self.plan.bases[0])?;
            }
            if !self.owned() || !self.eligible() {
                return Err(Error::Ownership);
            }
            let result = (|| {
                self.set(Control, 1)?;
                if !self.owned() || self.port.read(Tail) != BEGIN {
                    return Err(Error::Ownership);
                }
                self.port.write(Tail, TAIL)?;
                match self.port.read(Tail) {
                    TAIL => (),
                    BEGIN => return Err(Error::Setup),
                    _ => return Err(Error::Ownership),
                }
                self.finished(case)
            })();
            // A lost owner forbids further writes. Otherwise stop after even
            // an attempted enable. Preserve the fault and avoid shared GT reset.
            if result == Err(Error::Ownership) {
                return Err(Error::Ownership);
            }
            self.stop().map_err(|e| {
                if e == Error::Ownership {
                    e
                } else {
                    Error::Shutdown
                }
            })?;
            result?;
            if self.port.read(Fault) & 1 != 0 {
                return Err(Error::Fault);
            }
            match self.port.verify(self.plan, case) {
                Err(Error::Overlap) if previous.is_some() && matches!(case, Case::Batch(_)) => {
                    // This is a new transaction boundary, never a retry. Require
                    // the stopped ring and the same fence after CPU inspection.
                    if self.ready_offset(false) != Some(TAIL)
                        || self.port.completion() != self.plan.expected_fence(case)
                    {
                        return Err(Error::Ownership);
                    }
                    return Ok(Output::Rejected);
                }
                result => result?,
            }
        }
        Ok(Output::Verified)
    }
}

// Separate register model. Doorbell writes drive the existing packet replay.
// It models register ordering only. No engine timing or GT reset is simulated.
#[derive(Default)]
struct Registers {
    head: u32,
    tail: u32,
    base: u32,
    status: u32,
    control: u32,
    mode: u32,
    parser: u32,
    fault: u32,
    pending: u32,
    graphics: u32,
}

struct Shadow<'a, const M: usize = { super::PAGES }, const N: usize = { super::WORDS }> {
    plan: &'a Plan<M>,
    memory: &'a mut super::Backing<N>,
    used: usize,
    regs: Registers,
    lose_overlap: bool,
}

impl<'a, const M: usize, const N: usize> Shadow<'a, M, N> {
    fn new(plan: &'a Plan<M>, memory: &'a mut super::Backing<N>) -> Self {
        Self {
            plan,
            memory,
            used: 0,
            lose_overlap: false,
            regs: Registers {
                mode: IDLE,
                ..Registers::default()
            },
        }
    }
}

impl<const M: usize, const N: usize> Port<M> for Shadow<'_, M, N> {
    fn read(&self, reg: Reg) -> u32 {
        let r = &self.regs;
        match reg {
            Head => r.head,
            Tail => r.tail,
            Base => r.base,
            Status => r.status,
            Control => r.control,
            Mode => r.mode,
            Parser => r.parser,
            Pending => r.pending,
            Graphics => r.graphics,
            Fault => r.fault,
        }
    }

    fn write(&mut self, reg: Reg, value: u32) -> Result<()> {
        let r = &mut self.regs;
        match reg {
            Head if r.control == 0 => r.head = value,
            Base if r.control == 0 => r.base = value,
            Status if r.control == 0 && r.status == 0 => r.status = value,
            Tail if value % 8 == 0 && value < PAGE => {
                r.tail = value;
                if r.control == 1 {
                    if r.mode & STOP != 0 || r.head != BEGIN || value != TAIL {
                        return Err(Error::Ring);
                    }
                    r.mode &= !IDLE;
                    let result = self.plan.replay(self.memory, self.used);
                    r.mode |= IDLE;
                    result?;
                    if self.lose_overlap {
                        // Only the RAM checkpoint injects a lost near fragment.
                        let pixel = 6 * 32 + 5;
                        if self.memory.color[pixel] != 0xff34_5678 {
                            return Err(Error::Readback);
                        }
                        self.memory.color[pixel] = 0xff12_3456;
                    }
                    r.head = value;
                }
            }
            Control
                if value == 1
                    && r.control == 0
                    && r.head == r.tail
                    && r.base == self.plan.bases[0] + PAGE
                    && r.status == self.plan.bases[0] =>
            {
                r.control = 1
            }
            Control if value == 0 && r.mode & (IDLE | STOP) == IDLE | STOP => r.control = 0,
            Mode if value >> 16 == STOP => r.mode = (r.mode & !STOP) | (value & STOP),
            Parser
                if value == (SYNC_FLUSH << 16) | SYNC_FLUSH
                    && r.mode & (IDLE | STOP) == IDLE | STOP =>
            {
                // In RAM the synchronizing flush completes immediately.
                r.parser &= !SYNC_FLUSH;
            }
            _ => return Err(Error::Setup),
        }
        Ok(())
    }

    // RAM operations are synchronous. The poll count still bounds all waits.
    fn ticks(&self) -> u64 {
        0
    }

    fn prepare(&mut self, plan: &Plan<M>, case: Case, first: bool) -> Result<()> {
        if self.regs.control != 0 {
            return Err(Error::Busy);
        }
        if first {
            self.memory.status.fill(0);
        }
        self.used = plan.prepare(self.memory, &super::Probe::for_draw(case, plan.generation))?;
        Ok(())
    }

    fn completion(&self) -> u64 {
        self.memory.fence()
    }

    fn verify(&self, plan: &Plan<M>, case: Case) -> Result<()> {
        if self.regs.control != 0 || self.regs.mode != IDLE {
            return Err(Error::Shutdown);
        }
        plan.check(self.memory, case)
    }
}

pub(in crate::graphics) fn pristine<const M: usize>(
    port: &mut impl Port<M>,
    plan: &Plan<M>,
    timeout: u64,
) -> bool {
    Engine {
        port,
        plan,
        timeout,
    }
    .ready_offset(true)
    .is_some()
}

pub(in crate::graphics) fn run<const M: usize>(
    port: &mut impl Port<M>,
    plan: &Plan<M>,
    timeout: u64,
) -> Result<()> {
    Engine {
        port,
        plan,
        timeout,
    }
    .run()
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::graphics) enum Output {
    Verified,
    Rejected,
}

pub(in crate::graphics) fn resume<const M: usize>(
    port: &mut impl Port<M>,
    plan: &Plan<M>,
    timeout: u64,
    previous: u64,
    case: Case,
) -> Result<Output> {
    if plan.generation == 0 {
        return Err(Error::Ownership);
    }
    Engine {
        port,
        plan,
        timeout,
    }
    .draw(&[case], Some(previous))
}

// Vol 1 Part 3 pp. 30-31. The command parser must be stopped before
// invalidating render translations. Preserve the prior register settings.
pub(in crate::graphics) fn invalidate<const M: usize>(
    port: &mut impl Port<M>,
    plan: &Plan<M>,
    timeout: u64,
) -> Result<()> {
    let owner = Engine {
        port,
        plan,
        timeout,
    };
    if owner.ready_offset(true).is_none() {
        return Err(Error::Busy);
    }
    owner.port.write(Mode, (STOP << 16) | STOP)?;
    owner.wait(Error::Timeout, |p| {
        let v = p.read(Mode);
        Ok(v != u32::MAX && v & (IDLE | STOP) == IDLE | STOP)
    })?;
    if owner.port.read(Control) != 0 {
        return Err(Error::Ownership);
    }
    const INVALIDATE: u32 = 1 << 9;
    let original = owner.port.read(Parser) & INVALIDATE;
    let bits = SYNC_FLUSH | INVALIDATE;
    owner.port.write(Parser, (bits << 16) | bits)?;
    owner.wait(Error::Timeout, |p| Ok(p.read(Parser) & SYNC_FLUSH == 0))?;
    if owner.port.read(Control) != 0 || owner.port.read(Mode) & (STOP | IDLE) != STOP | IDLE {
        return Err(Error::Ownership);
    }
    if owner.port.read(Parser) & INVALIDATE != original {
        owner.port.write(Parser, (INVALIDATE << 16) | original)?;
        if owner.port.read(Parser) & INVALIDATE != original {
            return Err(Error::Shutdown);
        }
    }
    owner.port.write(Mode, STOP << 16)?;
    if owner.ready_offset(true).is_none() {
        return Err(Error::Shutdown);
    }
    Ok(())
}

// Keep the modeled register file and previous fence across complete
// single-batch frames. A failed controller is never reused.
pub(in crate::graphics) struct CanvasSession<'a> {
    plan: super::canvas::CanvasPlan,
    memory: &'a mut super::Canvas,
    retired: Option<(Registers, u64)>,
    failed: bool,
}

impl<'a> CanvasSession<'a> {
    pub(in crate::graphics) fn new(memory: &'a mut super::Canvas, first: u64) -> Result<Self> {
        Ok(Self {
            plan: super::canvas::CanvasPlan::shadow(first)?,
            memory,
            retired: None,
            failed: false,
        })
    }

    pub(in crate::graphics) fn submit(&mut self, faces: &[[u16; 8]]) -> Result<(&[u32], usize)> {
        if self.failed {
            return Err(Error::Ownership);
        }
        let case = Case::Batch(super::super::Batch::canvas(faces).ok_or(Error::Setup)?);
        self.failed = true;
        let retired = self.retired.take();
        if retired.is_some() {
            self.plan.advance(self.plan.first)?;
        }
        let mut device = Shadow::new(&self.plan, self.memory);
        let output = if let Some((regs, previous)) = retired {
            device.regs = regs;
            resume(&mut device, &self.plan, 1, previous, case)?
        } else {
            let engine = Engine {
                port: &mut device,
                plan: &self.plan,
                timeout: 1,
            };
            engine.draw(&[case], None)?
        };
        if output != Output::Verified {
            return Err(Error::Readback);
        }
        self.retired = Some((device.regs, self.plan.expected_fence(case)));
        self.failed = false;
        Ok((device.memory.colors(), device.used))
    }
}

pub(super) fn rehearse(mut plan: Plan, memory: &mut super::Backing) -> Result<()> {
    let mut device = Shadow::new(&plan, memory);
    run(&mut device, &plan, 1)?;
    let mut regs = device.regs;
    let mut previous = plan.expected_fence(Case::DepthDisabled);

    // Keep the retired registers and RAM across an intentionally rejected
    // two-layer draw and the next independently verified submission.
    let faces = [
        [1, 8, 509, 9, 9, 510, 0x1234, 0x156],
        [1, 8, 509, 9, 9, 510, 0x3456, 0x078],
    ];
    let batch = super::super::Batch::new(0, &faces).ok_or(Error::Setup)?;
    for (case, expected) in [
        (Case::Batch(batch), Output::Rejected),
        (Case::NearFirst, Output::Verified),
    ] {
        plan.advance(plan.first)?;
        let mut device = Shadow::new(&plan, memory);
        device.regs = regs;
        device.lose_overlap = expected == Output::Rejected;
        if resume(&mut device, &plan, 1, previous, case)? != expected {
            return Err(Error::Readback);
        }
        regs = device.regs;
        previous = plan.expected_fence(case);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
