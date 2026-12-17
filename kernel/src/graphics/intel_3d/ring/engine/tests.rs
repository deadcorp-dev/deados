use super::super::{Backing, tests::blank};
use super::*;
use core::cell::Cell;

#[test]
fn canvas_loses_ownership_after_stale_fence() {
    use super::super::tests::{OVERLAP, blank_target};
    let mut image = blank_target();
    let mut session = CanvasSession::new(&mut image, 0x0800_0000).unwrap();
    assert_eq!(session.submit(&[]), Err(Error::Setup));
    session.submit(&OVERLAP).unwrap();
    session.memory.sync[FINAL_SLOT * 16] ^= 1;
    assert_eq!(session.submit(&OVERLAP), Err(Error::Readback));
    session.memory.sync[FINAL_SLOT * 16] ^= 1;
    assert_eq!(session.submit(&OVERLAP), Err(Error::Ownership));
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Injection {
    None,
    HeadOnly,
    FenceOnly,
    NotIdle,
    LateFence,
    FrozenClock,
    InvalidHead,
    PageFault,
    LostBase,
    LostAtEnable,
    LostTail,
    LostAfterPrepare,
    MovedAfterPrepare,
    EnablePosted,
    TailPosted,
    DroppedBase,
    StopStuck,
    FlushStuck,
    DisableDropped,
    BadPixels,
    StaleBeforeKick,
}

struct TestPort<'a> {
    shadow: Shadow<'a>,
    injection: Injection,
    ticks: Cell<u64>,
    reads: Cell<u32>,
    prepared: usize,
    verified: Cell<usize>,
    writes: usize,
    kicks: usize,
    stops: usize,
    flushes: usize,
}

impl<'a> TestPort<'a> {
    fn new(plan: &'a Plan, b: &'a mut Backing, injection: Injection) -> Self {
        Self {
            shadow: Shadow::new(plan, b),
            injection,
            ticks: Cell::new(u64::MAX - 2),
            reads: Cell::new(0),
            prepared: 0,
            verified: Cell::new(0),
            writes: 0,
            kicks: 0,
            stops: 0,
            flushes: 0,
        }
    }
    fn run(&mut self) -> Result<()> {
        let plan = self.shadow.plan;
        Engine {
            port: self,
            plan,
            timeout: 8,
        }
        .run()
    }
    fn stopped(&self) {
        assert_eq!(self.shadow.regs.control, 0);
        assert_eq!(self.shadow.regs.mode, IDLE);
        assert_eq!(self.stops, self.flushes);
    }
}

impl Port for TestPort<'_> {
    fn read(&self, reg: Reg) -> u32 {
        self.shadow.read(reg)
    }

    fn write(&mut self, reg: Reg, value: u32) -> Result<()> {
        use Injection::*;
        self.writes += 1;
        if reg == Head {
            assert_eq!(self.shadow.regs.control, 0);
        }
        if reg == Base && self.injection == DroppedBase {
            return Ok(());
        }
        if reg == Control && value == 0 && self.injection == DisableDropped {
            return Ok(());
        }
        self.shadow.write(reg, value)?;
        let r = &mut self.shadow.regs;
        match (reg, value) {
            (Control, 1) if self.injection == EnablePosted => return Err(Error::Setup),
            (Control, 1) if self.injection == LostAtEnable => r.status += PAGE,
            (Tail, TAIL) => {
                self.kicks += 1;
                self.reads.set(0);
                match self.injection {
                    TailPosted => return Err(Error::Setup),
                    FenceOnly => r.head = BEGIN,
                    InvalidHead => r.head = TAIL + 4,
                    NotIdle => r.mode &= !IDLE,
                    PageFault => r.fault = 0x1234_5001,
                    LostBase => r.base += PAGE,
                    LostTail => r.tail += 8,
                    BadPixels => self.shadow.memory.color[0] ^= 1,
                    _ => {}
                }
            }
            (Mode, v) if v & STOP != 0 => {
                self.stops += 1;
                if self.injection == StopStuck {
                    r.mode &= !IDLE;
                } else {
                    r.mode |= IDLE;
                }
            }
            (Parser, _) => {
                self.flushes += 1;
                assert_eq!(r.control, 0);
                if self.injection == FlushStuck {
                    r.parser |= SYNC_FLUSH;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn ticks(&self) -> u64 {
        let t = self.ticks.get();
        if self.injection != Injection::FrozenClock {
            self.ticks.set(t.wrapping_add(1));
        }
        t
    }

    fn prepare(&mut self, plan: &Plan, case: Case, first: bool) -> Result<()> {
        assert_eq!(self.verified.get(), self.prepared);
        self.prepared += 1;
        self.shadow.prepare(plan, case, first)?;
        if self.injection == Injection::LostAfterPrepare {
            self.shadow.regs.status = 4096;
        }
        if self.injection == Injection::MovedAfterPrepare {
            self.shadow.regs.head = TAIL;
            self.shadow.regs.tail = TAIL;
        }
        if self.injection == Injection::StaleBeforeKick {
            self.shadow.memory.sync[48] = 9;
        }
        Ok(())
    }

    fn completion(&self) -> u64 {
        if self.shadow.regs.control == 1 {
            self.reads.set(self.reads.get() + 1);
            match self.injection {
                Injection::HeadOnly | Injection::FrozenClock => return 0,
                Injection::LateFence if self.reads.get() < 4 => return 0,
                _ => {}
            }
        }
        self.shadow.completion()
    }

    fn verify(&self, plan: &Plan, case: Case) -> Result<()> {
        self.verified.set(self.verified.get() + 1);
        self.shadow.verify(plan, case)
    }
}

fn plan() -> Plan {
    Plan::new(
        0x10_0000,
        [
            0x1000_0000,
            0x1000_2000,
            0x1000_4000,
            0x1000_6000,
            0x1000_8000,
        ],
    )
    .unwrap()
}

#[test]
fn refuses_busy_foreign_and_unsupported_state_without_writes() {
    let plan = plan();
    let mut memory = blank();
    for change in 0..11 {
        let mut p = TestPort::new(&plan, &mut memory, Injection::None);
        let r = &mut p.shadow.regs;
        match change {
            0 => r.control = 1,
            1 => r.mode = STOP | IDLE,
            2 => r.status = 0x2000,
            3 => r.base = 0x1000,
            4 => r.head = 8,
            5 => r.tail = 8,
            6 => r.graphics = PPGTT,
            7 => r.parser = DISABLE_3D,
            8 => r.pending = 1,
            9 => r.fault = 1,
            _ => r.mode = u32::MAX,
        }
        assert_eq!(p.run(), Err(Error::Busy));
        assert_eq!((p.writes, p.prepared), (0, 0));
    }
}

#[test]
fn requires_head_fence_idle_and_bounded_clock() {
    use Injection::*;
    let plan = plan();
    let mut memory = blank();
    for injection in [HeadOnly, FenceOnly, NotIdle, FrozenClock] {
        let mut p = TestPort::new(&plan, &mut memory, injection);
        assert_eq!(p.run(), Err(Error::Timeout), "{injection:?}");
        assert_eq!((p.prepared, p.kicks, p.stops), (1, 1, 1));
        if injection == FrozenClock {
            assert_eq!(p.reads.get(), MAX_POLLS);
        }
        p.stopped();
    }
}

#[test]
fn late_completion_across_clock_wrap_and_no_reuse_of_published_ring() {
    let plan = plan();
    let mut memory = blank();
    let mut p = TestPort::new(&plan, &mut memory, Injection::LateFence);
    assert_eq!(p.run(), Ok(()));
    assert_eq!((p.prepared, p.kicks, p.stops, p.flushes), (3, 3, 3, 3));
    assert_eq!(p.reads.get(), 4);
    p.stopped();
    let writes = p.writes;
    assert_eq!(p.run(), Err(Error::Busy));
    assert_eq!(p.writes, writes);
}

#[test]
fn faults_posted_writes_and_bad_readback_retire_before_reuse() {
    use Injection::*;
    let plan = plan();
    let mut memory = blank();
    for (injection, error, kicks) in [
        (PageFault, Error::Fault, 1),
        (InvalidHead, Error::Ring, 1),
        (EnablePosted, Error::Setup, 0),
        (TailPosted, Error::Setup, 1),
        (BadPixels, Error::Readback, 1),
    ] {
        let mut p = TestPort::new(&plan, &mut memory, injection);
        assert_eq!(p.run(), Err(error), "{injection:?}");
        assert_eq!((p.prepared, p.kicks, p.stops), (1, kicks, 1));
        p.stopped();
        if injection == PageFault {
            assert_eq!(p.read(Fault), 0x1234_5001);
        }
    }
}

#[test]
fn resume_checks_previous_marker_and_stable_empty_position_before_writing() {
    let mut plan = plan();
    plan.advance(plan.first).unwrap();
    for (injection, previous, error, staged) in [
        (Injection::None, Case::NearFirst, Error::Readback, 0),
        (
            Injection::MovedAfterPrepare,
            Case::DepthDisabled,
            Error::Ownership,
            1,
        ),
    ] {
        let mut memory = blank();
        let fence = Case::DepthDisabled.marker_at(FINAL_SLOT, 0);
        memory.sync[FINAL_SLOT * 16] = fence as u32;
        memory.sync[FINAL_SLOT * 16 + 1] = (fence >> 32) as u32;
        let mut p = TestPort::new(&plan, &mut memory, injection);
        p.shadow.regs.status = plan.bases[0];
        p.shadow.regs.base = plan.bases[0] + PAGE;
        assert_eq!(
            resume(
                &mut p,
                &plan,
                8,
                previous.marker_at(FINAL_SLOT, 0),
                Case::NearFirst
            ),
            Err(error)
        );
        assert_eq!((p.prepared, p.writes, p.kicks), (staged, 0, 0));
    }
}

#[test]
fn failed_shutdown_never_allows_the_next_scene() {
    use Injection::*;
    let plan = plan();
    let mut memory = blank();
    for injection in [StopStuck, FlushStuck, DisableDropped] {
        let mut p = TestPort::new(&plan, &mut memory, injection);
        assert_eq!(p.run(), Err(Error::Shutdown));
        assert_eq!((p.prepared, p.kicks, p.stops), (1, 1, 1));
        assert_ne!(p.read(Mode) & STOP, 0);
        assert_eq!(p.flushes, usize::from(injection == FlushStuck));
    }
}

#[test]
fn lost_ownership_prevents_further_writes() {
    use Injection::*;
    let plan = plan();
    let mut memory = blank();
    for (injection, error, kicks) in [
        (LostAfterPrepare, Error::Ownership, 0),
        (StaleBeforeKick, Error::Setup, 0),
        (LostBase, Error::Ownership, 1),
        (LostAtEnable, Error::Ownership, 0),
        (LostTail, Error::Ownership, 1),
        (DroppedBase, Error::Setup, 0),
    ] {
        let mut p = TestPort::new(&plan, &mut memory, injection);
        assert_eq!(p.run(), Err(error));
        assert_eq!((p.kicks, p.stops), (kicks, 0));
        if matches!(injection, LostAfterPrepare | StaleBeforeKick) {
            assert_eq!(p.writes, 0);
        }
    }
}
