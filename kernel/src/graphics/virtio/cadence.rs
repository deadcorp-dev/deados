//! Match a timer-driven paint to consecutive direct submissions for
//! the same process and window. All timestamps use one BSP tick clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Finished,
    Receive,
    Timer,
    Invalidate,
    Paint,
    Begin,
    Acquired,
    Validated,
    DcLookup,
    Capture,
    Staged,
    End,
    Submit,
}

use Mark::*;
pub const MARKS: [Mark; 13] = [
    Finished, Receive, Timer, Invalidate, Paint, Begin, Acquired, Validated, DcLookup, Capture,
    Staged, End, Submit,
];

#[derive(Default)]
pub struct Phase {
    pub ticks: u64,
    pub peak: u64,
    pub pump: u64,
    pub user: u64,
    pub idle: u64,
    pub join: u64,
    /// Number of previous flushes first observed during this interval.
    pub retired: u64,
}

type Client = (u32, u32);

struct Pair {
    client: Client,
    slot: usize,
    start: u64,
    retired: Option<u64>,
    next: usize,
    marks: [u64; MARKS.len()],
    pump_start: Option<u64>,
    resumed: Option<(u64, bool)>,
    activity: [Phase; MARKS.len()],
    blocked: bool,
}

#[derive(Default)]
pub struct Cadence {
    pair: Option<Pair>,
    armed: Option<Client>,
    pub submissions: u64,
    pub samples: u64,
    pub interval: u64,
    pub in_flight: u64,
    pub blocked: u64,
    pub gap: u64,
    pub phases: [Phase; MARKS.len()],
}

impl Cadence {
    pub fn mark(&mut self, client: Client, mark: Mark, now: impl FnOnce() -> u64) {
        let Some(pair) = &mut self.pair else { return };
        if pair.client != client {
            return;
        }
        // Exclude paused timers and nested paints from a continuous pair.
        if (mark == Timer && pair.next == Invalidate as usize)
            || (mark == Begin && pair.next > Begin as usize)
        {
            self.pair = None;
            return;
        }
        if mark != Submit && MARKS.get(pair.next) == Some(&mark) {
            let time = now();
            // The pump can satisfy a blocked GetMessage in the middle
            // of a pass. Split that pass at the delivery timestamp.
            if let Some(start) = pair.pump_start {
                pair.activity[pair.next].pump += time.saturating_sub(start);
                pair.pump_start = Some(time);
                if mark == Timer {
                    pair.blocked = true;
                }
            }
            pair.marks[pair.next] = time;
            pair.next += 1;
        }
    }

    pub fn receive(&mut self, owner: u32, now: impl FnOnce() -> u64) {
        if let Some(pair) = &self.pair
            && pair.client.0 == owner
        {
            self.mark(pair.client, Receive, now);
        }
    }

    pub fn pump(&mut self, entering: bool, now: impl FnOnce() -> u64) {
        if let Some(pair) = &mut self.pair {
            if entering {
                pair.pump_start = Some(now());
            } else if let Some(start) = pair.pump_start.take() {
                pair.activity[pair.next].pump += now().saturating_sub(start);
            }
        }
    }

    /// The BSP can return to any process or go idle between marks.
    /// Include the transition itself and separate the cost of joining APs.
    pub fn resume(&mut self, idle: bool, now: impl FnOnce() -> u64) {
        if let Some(pair) = &mut self.pair {
            pair.resumed = Some((now(), idle));
        }
    }

    pub fn stopped(&mut self, entered: u64, now: impl FnOnce() -> u64) {
        if let Some(pair) = &mut self.pair
            && let Some((start, idle)) = pair.resumed.take()
        {
            let phase = &mut pair.activity[pair.next];
            let elapsed = entered.saturating_sub(start);
            if idle {
                phase.idle += elapsed;
            } else {
                phase.user += elapsed;
            }
            phase.join += now().saturating_sub(entered);
        }
    }

    pub fn interrupt(&mut self, client: Client) {
        if self.pair.as_ref().is_some_and(|p| p.client == client) {
            self.pair = None;
        }
    }

    /// The next successful submission supplies the exact queue timestamp
    /// and slot. The startup probes have no paint owner.
    pub fn arm(&mut self, client: Client) {
        self.armed = Some(client);
    }

    pub fn submitted(&mut self, slot: usize, now: u64) {
        let Some(client) = self.armed.take() else {
            return;
        };
        self.submissions += 1;
        if let Some(mut pair) = self.pair.take()
            && pair.client == client
            && pair.next == Submit as usize
        {
            pair.marks[Submit as usize] = now;
            self.finish(pair, now);
        }
        self.pair = Some(Pair {
            client,
            slot,
            start: now,
            retired: None,
            next: 0,
            marks: [0; MARKS.len()],
            pump_start: None,
            resumed: None,
            activity: Default::default(),
            blocked: false,
        });
    }

    pub fn retired(&mut self, slot: usize, now: u64) {
        if let Some(pair) = &mut self.pair
            && pair.slot == slot
        {
            pair.retired = Some(now);
        }
    }

    fn finish(&mut self, pair: Pair, now: u64) {
        if pair.marks[0] < pair.start
            || !pair.marks.is_sorted()
            || pair
                .retired
                .is_some_and(|t| !(pair.start..=now).contains(&t))
        {
            return;
        }
        self.samples += 1;
        self.blocked += u64::from(pair.blocked);
        self.interval += now - pair.start;
        if let Some(retired) = pair.retired {
            self.gap += now - retired;
            let index = pair.marks.partition_point(|&t| t < retired);
            self.phases[index].retired += 1;
        } else {
            self.in_flight += 1;
        }
        let mut start = pair.start;
        for ((phase, end), activity) in self.phases.iter_mut().zip(pair.marks).zip(pair.activity) {
            phase.pump += activity.pump;
            phase.user += activity.user;
            phase.idle += activity.idle;
            phase.join += activity.join;
            let ticks = end - start;
            phase.ticks += ticks;
            phase.peak = phase.peak.max(ticks);
            start = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: Client = (3, 5);

    fn submit(c: &mut Cadence, slot: usize, time: u64) {
        c.arm(KEY);
        c.submitted(slot, time);
    }

    fn paint(c: &mut Cadence, start: u64) {
        for (i, &mark) in MARKS[..Submit as usize].iter().enumerate() {
            c.mark(KEY, mark, || start + i as u64 + 1);
        }
    }

    #[test]
    fn only_the_preceding_slot_can_close_a_submission_gap() {
        let mut c = Cadence::default();
        c.submitted(1, 0); // No owner for a startup probe.
        submit(&mut c, 0, 10);
        paint(&mut c, 10);
        submit(&mut c, 1, 24);
        c.retired(0, 25);
        c.retired(1, 30);
        paint(&mut c, 24);
        submit(&mut c, 0, 40);
        assert_eq!((c.submissions, c.samples, c.in_flight), (3, 2, 1));
        assert_eq!((c.interval, c.gap), (30, 10));
        assert_eq!(c.phases[Begin as usize].retired, 1);
        assert_eq!(c.phases[Submit as usize].peak, 4);
        assert_eq!(c.phases.iter().map(|p| p.ticks).sum::<u64>(), c.interval);
    }

    #[test]
    fn incomplete_paused_nested_and_interrupted_paints_do_not_mix() {
        let mut c = Cadence::default();
        submit(&mut c, 0, 0);
        c.mark((1, 5), Timer, || panic!());
        c.mark((3, 6), Timer, || panic!());
        c.mark(KEY, Finished, || 1);
        c.receive(3, || 2);
        c.mark(KEY, Timer, || 3);
        paint(&mut c, 3);
        submit(&mut c, 0, 20);
        paint(&mut c, 20);
        c.mark(KEY, Begin, || panic!());
        submit(&mut c, 0, 40);
        paint(&mut c, 40);
        c.interrupt(KEY);
        submit(&mut c, 0, 60);
        c.mark(KEY, Timer, || 61);
        submit(&mut c, 0, 80);
        paint(&mut c, 80);
        c.arm((3, 6));
        c.submitted(1, 100);
        assert_eq!((c.submissions, c.samples), (6, 0));
    }

    #[test]
    fn blocked_delivery_splits_pump_time_across_the_message_boundary() {
        let mut c = Cadence::default();
        submit(&mut c, 0, 0);
        c.mark(KEY, Finished, || 1);
        c.receive(7, || panic!());
        c.receive(3, || 2);
        c.pump(true, || 3);
        c.retired(0, 4);
        c.mark(KEY, Timer, || 6);
        c.pump(false, || 8);
        for &mark in &MARKS[Invalidate as usize..Submit as usize] {
            c.mark(KEY, mark, || 10 + mark as u64);
        }
        submit(&mut c, 1, 25);
        assert_eq!((c.samples, c.blocked), (1, 1));
        assert_eq!(c.phases[Timer as usize].pump, 3);
        assert_eq!(c.phases[Invalidate as usize].pump, 2);
        assert_eq!(c.phases[Timer as usize].retired, 1);
    }

    #[test]
    fn bsp_slices_and_ap_stops_belong_to_the_current_phase() {
        let mut c = Cadence::default();
        submit(&mut c, 0, 0);
        c.mark(KEY, Finished, || 1);
        c.stopped(2, || panic!());
        c.resume(false, || 3);
        c.stopped(7, || 9);
        c.resume(true, || 10);
        c.stopped(13, || 14);
        c.receive(3, || 15);
        paint(&mut c, 15);
        submit(&mut c, 1, 30);
        let phase = &c.phases[Receive as usize];
        assert_eq!(
            (phase.user, phase.idle, phase.join, phase.ticks),
            (4, 3, 3, 14)
        );
    }

    #[test]
    fn bad_timestamps_are_rejected_without_poisoning_the_next_pair() {
        let mut c = Cadence::default();
        submit(&mut c, 0, 100);
        paint(&mut c, 10);
        submit(&mut c, 0, 120);
        c.retired(0, 119);
        paint(&mut c, 120);
        submit(&mut c, 0, 140);
        c.interrupt((4, 5));
        c.retired(0, 141);
        paint(&mut c, 140);
        submit(&mut c, 0, 160);
        assert_eq!((c.samples, c.interval, c.gap), (1, 20, 19));
        assert_eq!(c.phases[Finished as usize].retired, 1);
    }
}
