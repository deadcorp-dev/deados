use super::*;

fn backing() -> Backing {
    Backing {
        ring: [!0; 1024],
        batch: [!0; 1024],
        status: [!0; 1024],
        completion: [!0; 1024],
        source: [0; 4096],
        target: [0; 4096],
    }
}

fn find(read: impl FnMut(u32) -> u32) -> Option<Candidate> {
    Survey::read(read).candidate()
}

fn frames() -> [u64; PAGES] {
    [
        0x1000,
        0x5000,
        0x1_0000_0000,
        0x8000,
        0xff_ffff_f000,
        0x4000,
    ]
}

#[test]
fn guarded_slot_requires_eight_zeros_and_revalidation() {
    let start = START / PAGE;
    let end = LIMIT / PAGE;
    let area = find(|page| {
        assert!((start..end).contains(&page));
        if (start + 1..start + 9).contains(&page) {
            0
        } else {
            0x8000
        }
    })
    .unwrap();
    assert_eq!(area.offset, START + 2 * PAGE);
    for changed in start + 1..start + 9 {
        assert!(!area.unchanged(|p| if p == changed { 3 } else { 0 }));
    }
    assert!(find(|_| 0xffff_ffff).is_none());
    assert!(find(|_| 0x1000).is_none());
    assert!(find(|p| if p >= end - 7 { 0 } else { 3 }).is_none());
    let last = find(|p| if p >= end - 9 { 0 } else { 3 }).unwrap();
    assert_eq!(last.offset, LIMIT - 8 * PAGE);
}

#[test]
fn survey_finds_a_guarded_hole_beyond_the_old_window_and_rechecks_it() {
    let first = (144 << 20) / PAGE;
    let mut reads = 0;
    let result = Survey::read(|page| {
        assert!((START / PAGE..=first + 8).contains(&page));
        reads += 1;
        if page > first { 0 } else { 0x9003 }
    });
    let slot = result.candidate().unwrap();
    assert_eq!(slot.offset, (first + 2) * PAGE);
    assert_eq!(reads, first - START / PAGE + 9 + 8);
    assert_eq!(
        rehearse(&mut backing(), 0x8000, ShadowSample(slot)),
        Some(())
    );
    for changed in 1..=8 {
        let mut reread = false;
        let survey = Survey::read(|p| {
            if p == START / PAGE + changed {
                if reread {
                    return 3;
                }
                reread = true;
            }
            0
        });
        assert_eq!(survey, Survey::Changed);
    }
}

#[test]
fn survey_keeps_all_nonzero_entries_and_reports_the_obstacle() {
    let mut reads = 0;
    let survey = Survey::read(|p| {
        assert_eq!(p, START / PAGE + reads);
        reads += 1;
        p * PAGE | 3
    });
    assert_eq!(reads, (LIMIT - START) / PAGE);
    assert_eq!(survey, Survey::Mapped);
    assert_eq!(Survey::read(|p| 0x1001 | ((p & 1) << 1)), Survey::Repeated);
    assert_eq!(Survey::read(|i| 0x8000 | (i & 1)), Survey::NonPresent);
    assert_eq!(Survey::read(|p| p % 8), Survey::Fragmented);
    assert_eq!(Survey::read(|_| u32::MAX), Survey::Unavailable);
}

#[test]
fn metadata_is_shadow_only_and_requires_stable_guards() {
    let pte = |p: u32| p * PAGE | 2;
    let survey = Survey::read(pte);
    assert!(survey.candidate().is_none());
    let sample = survey.rehearsal().unwrap();
    assert_eq!(rehearse(&mut backing(), 0x8000, sample), Some(()));
    for page in 1..=8 {
        let mut seen = false;
        let changed = Survey::read(|p| {
            if p == START / PAGE + page && core::mem::replace(&mut seen, true) {
                return pte(p) ^ 0x1000;
            }
            pte(p)
        });
        assert_eq!(changed, Survey::Changed);
    }
    // A later all-zero range always takes precedence over metadata.
    let clear = Survey::read(|p| if p < START / PAGE + 20 { pte(p) } else { 0 });
    assert!(clear.candidate().is_some());
}

#[test]
fn physical_extension_alignment_and_aliases() {
    assert_eq!(entry(0x0000_1000), Some(0x1003));
    assert_eq!(entry(0xa5_8765_4000), Some(0x8765_4a53));
    assert_eq!(entry(0xff_ffff_f000), Some(0xffff_fff3));
    let area = find(|_| 0).unwrap();
    for bad in [0, 1, 0x1001, 1 << 40, frames()[SOURCE]] {
        let mut pages = frames();
        pages[TARGET] = bad;
        assert!(Plan::new(area, pages, 1).is_none());
    }
    assert!(Plan::new(area, frames(), 0).is_none());
}

#[test]
fn ring_bytes_and_completion_require_a_full_readback() {
    let area = find(|_| 0).unwrap();
    let plan = Plan::new(area, frames(), 0x1122_3344_5566_7788).unwrap();
    let mut b = backing();
    plan.prepare(&mut b).unwrap();
    assert_eq!(b.batch[0], 0x0500_0000);
    assert!(
        b.ring[..32]
            .iter()
            .chain(&b.ring[56..])
            .chain(&b.batch[1..])
            .chain(&b.status)
            .all(|&v| v == 0)
    );
    assert_eq!(
        &b.ring[32..56],
        &[
            0x18800000, 0x02003000, 0x50f00004, 0x03cc00a0, 0x0016006c, 0x02007140, 144,
            0x020060a0, 0x13004002, 0x02005004, 0x55667788, 0x11223344, 0x11000001, 0x2209c,
            0x20002, 0x13000002, 0, 0, 0, 0x11000001, 0x2209c, 0x20000, 0x00400000, 0,
        ]
    );
    // Decode the staged copy independently of BasicRender.
    let cmd = &b.ring[34..40];
    let (to, from) = ((cmd[3] & 4095) as usize, (cmd[5] & 4095) as usize);
    let bytes = (cmd[2] & 0xffff) as usize;
    for row in 0..(cmd[2] >> 16) as usize {
        let src = from + row * cmd[4] as usize;
        let dst = to + row * (cmd[1] & 0xffff) as usize;
        b.target[dst..dst + bytes].copy_from_slice(&b.source[src..src + bytes]);
    }
    assert!(!plan.matches_completion(&b));
    b.completion[0] = b.ring[42];
    assert!(!plan.matches_completion(&b));
    b.completion[1] = b.ring[43];
    assert!(plan.matches_completion(&b));
    for byte in [0, 319, 320, 427, 428, 3839, 4095] {
        b.target[byte] ^= 1;
        assert!(!plan.matches_completion(&b));
        b.target[byte] ^= 1;
    }
    b.completion[2] = 1;
    assert!(!plan.matches_completion(&b));
    b.completion[2] = 0;
    b.source[0] ^= 1;
    assert!(!plan.matches_completion(&b));
    plan.prepare(&mut b).unwrap();
    assert!(!plan.matches_completion(&b));
}

#[test]
fn checkpoint_uses_cpu_and_preserves_a_clear_fence() {
    let mut b = backing();
    let area = find(|_| 0).unwrap();
    assert_eq!(rehearse(&mut b, 0xff_ffff_b000, ShadowSample(area)), None);
    for first in [0x2000, 0xffff_d000, 0xff_ffff_a000] {
        assert_eq!(rehearse(&mut b, first, ShadowSample(area)), Some(()));
        assert!(b.completion.iter().all(|&v| v == 0));
    }
}

mod lifecycle {
    use super::*;
    use transaction::Progress;

    #[derive(PartialEq, Eq, Clone, Copy)]
    enum Injection {
        None,
        LostWrite(usize),
        LostClear,
        LostInvalidate(usize),
        Start,
        Timeout,
        StaleCookie,
        EarlyCookie,
        BadHead,
        NoStop,
        ChangedEntry,
        BadData,
    }

    struct Model {
        map: Shadow,
        failure: Injection,
        writes: usize,
        flushes: usize,
        polls: u64,
        started: bool,
        stopped: bool,
        cookie: u64,
    }
    const COOKIE: u64 = 0xfedc_ba98_0123_4567;
    impl Model {
        fn new(plan: &Plan, failure: Injection) -> Self {
            Self {
                map: Shadow::new(plan.candidate),
                failure,
                writes: 0,
                flushes: 0,
                polls: 0,
                started: false,
                stopped: false,
                cookie: 0,
            }
        }

        fn clean(&self) {
            assert_eq!(self.map.table, [0; PAGES + 2]);
            assert_eq!(self.map.cached, [0; PAGES + 2]);
        }
    }
    impl Target for Model {
        fn read(&self, p: u32) -> u32 {
            self.map.read(p)
        }
        fn write(&mut self, p: u32, v: u32) {
            assert!(!self.started || self.stopped);
            self.writes += 1;
            if self.failure == Injection::LostWrite(self.writes)
                || (v == 0 && self.failure == Injection::LostClear)
            {
                return;
            }
            self.map.write(p, v)
        }
        fn invalidate(&mut self) -> bool {
            self.flushes += 1;
            if self.failure == Injection::LostInvalidate(self.flushes) {
                return false;
            }
            self.map.invalidate();
            true
        }
        fn start(&mut self, plan: &Plan) -> Result<(), Failure> {
            assert_eq!(self.flushes, 1);
            for (i, frame) in frames().into_iter().enumerate() {
                assert_eq!(
                    self.map.translate(plan.candidate.offset + i as u32 * PAGE),
                    Some(frame)
                );
            }
            self.cookie = plan.probe.cookie;
            self.started = true;
            if self.failure == Injection::Start {
                return Err(Failure::Start);
            }
            Ok(())
        }
        fn progress(&mut self) -> Result<Progress, Failure> {
            self.polls += 1;
            let (head, cookie) = match self.failure {
                Injection::BadHead => (228, COOKIE),
                Injection::StaleCookie => (224, COOKIE & 0xffff_ffff),
                Injection::Timeout | Injection::NoStop => (128, 0),
                Injection::EarlyCookie if self.polls < 3 => (180, self.cookie),
                _ if self.polls < 2 => (224, 0),
                _ => (224, self.cookie),
            };
            Ok(Progress::Engine {
                head,
                cookie,
                elapsed: self.polls,
            })
        }
        fn quiesce(&mut self) -> bool {
            assert!(self.started);
            if self.failure == Injection::NoStop {
                return false;
            }
            if self.failure == Injection::ChangedEntry {
                self.map.table[2] = 0xb000_0003
            }
            self.stopped = true;
            true
        }
        fn verify(&self, _: &Plan) -> bool {
            assert!(self.stopped);
            self.failure != Injection::BadData
        }
    }
    fn plan() -> Plan {
        Plan::new(find(|_| 0).unwrap(), frames(), COOKIE).unwrap()
    }
    #[test]
    fn nonzero_shadow_restores_original_words_even_after_failed_start() {
        let sample = Survey::read(|page| page * PAGE | 2).rehearsal().unwrap();
        let p = Plan::new(sample.0, frames(), COOKIE).unwrap();
        for injection in [Injection::None, Injection::Start, Injection::LostWrite(4)] {
            let Retirement::Released(m, result) = p.execute(Model::new(&p, injection), 8) else {
                panic!()
            };
            assert_eq!(result.is_ok(), injection == Injection::None);
            assert_eq!(m.map.table, sample.0.original);
            assert_eq!(m.map.cached, sample.0.original);
        }
    }
    #[test]
    fn both_completion_signals_must_arrive_before_retiring() {
        let p = plan();
        for (injection, polls) in [(Injection::None, 2), (Injection::EarlyCookie, 3)] {
            let Retirement::Released(m, Ok(())) = p.execute(Model::new(&p, injection), 8) else {
                panic!()
            };
            assert_eq!(m.polls, polls);
            assert_eq!((m.writes, m.flushes), (12, 2));
            assert!(m.stopped);
            m.clean()
        }
    }
    #[test]
    fn changed_guard_blocks_all_writes_and_partial_install_unwinds() {
        let p = plan();
        for i in 0..PAGES + 2 {
            let mut m = Model::new(&p, Injection::None);
            m.map.table[i] = 0x1234;
            let Retirement::Released(m, Err(Failure::Occupied)) = p.execute(m, 8) else {
                panic!()
            };
            assert_eq!(m.writes, 0);
            assert_eq!(m.map.table[i], 0x1234);
        }
        for i in 1..=PAGES {
            let m = Model::new(&p, Injection::LostWrite(i));
            let Retirement::Released(m, Err(Failure::Mapping)) = p.execute(m, 8) else {
                panic!()
            };
            assert_eq!(m.writes, i + i - 1);
            assert!(!m.started);
            m.clean()
        }
    }
    #[test]
    fn failed_jobs_report_errors_after_confirmed_cleanup() {
        let p = plan();
        for (injection, expected) in [
            (Injection::LostInvalidate(1), Failure::Invalidate),
            (Injection::Start, Failure::Start),
            (Injection::Timeout, Failure::Timeout),
            (Injection::StaleCookie, Failure::Timeout),
            (Injection::BadHead, Failure::Fault),
            (Injection::BadData, Failure::Readback),
        ] {
            let Retirement::Released(m, result) = p.execute(Model::new(&p, injection), 8) else {
                panic!()
            };
            assert_eq!(result, Err(expected));
            assert_eq!(m.stopped, m.started);
            assert_eq!(m.started, injection != Injection::LostInvalidate(1));
            if expected == Failure::Timeout {
                assert_eq!(m.polls, 8)
            }
            m.clean()
        }
    }
    #[test]
    fn uncertain_engine_or_mapping_retains_the_loan() {
        let p = plan();
        for injection in [
            Injection::NoStop,
            Injection::LostClear,
            Injection::LostInvalidate(2),
            Injection::ChangedEntry,
        ] {
            let Retirement::Pinned(m) = p.execute(Model::new(&p, injection), 8) else {
                panic!()
            };
            match injection {
                Injection::NoStop => {
                    assert_eq!(m.writes, PAGES);
                    assert_eq!(m.flushes, 1);
                    assert_eq!(m.map.table[1..=PAGES], p.entries);
                }
                Injection::ChangedEntry => assert_eq!(m.map.table[2], 0xb000_0003),
                Injection::LostInvalidate(2) => {
                    assert_eq!(m.map.table, [0; PAGES + 2]);
                    assert_ne!(m.map.cached, m.map.table);
                }
                _ => assert_ne!(m.map.table, [0; PAGES + 2]),
            }
        }
    }
}
