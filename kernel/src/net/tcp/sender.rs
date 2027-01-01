//! Send side of one stream: what may be sent now, and recovery from loss.
//! RFC 9293 section 3.8, RFC 5681, RFC 6298 and RFC 6582. Times are in ms.
use super::{CAPACITY, DEFAULT_MSS, Ring, after, store};

const MINIMUM_RTO: u64 = 1000;
const MAXIMUM_RTO: u64 = 60_000;
// Several probes fit into the time after which a silent peer is given up.
const MAXIMUM_PROBE: u64 = 5000;

/// A part of the queue to send, as an offset from the oldest unacknowledged byte.
pub(super) struct Segment {
    pub offset: usize,
    pub length: usize,
    pub fin: bool,
}

pub(super) struct Sender {
    /// The oldest unacknowledged sequence number, and the ring position of
    /// the first queued byte.
    pub first: u32,
    /// Bytes accepted from the application and not yet acknowledged.
    pub queued: usize,
    /// A FIN follows the queue. It counts as one more byte below.
    pub fin: bool,
    /// Bytes to treat as in flight. A timeout starts again from zero.
    sent: usize,
    /// The most that was ever sent, and so the most a peer can acknowledge.
    pub highest: usize,
    pub mss: usize,
    window: usize,
    largest_window: usize,
    window_seq: u32,
    window_ack: u32,
    congestion: usize,
    threshold: usize,
    // Bytes acknowledged since the last step of congestion avoidance.
    acknowledged: usize,
    repeats: u32,
    // The last byte that was in flight at the latest loss.
    recover: Option<u32>,
    recovering: bool,
    partial: bool,
    resend: bool,
    rto: u64,
    // Smoothed round trip and its variation.
    estimate: Option<(u64, u64)>,
    timed: Option<(u32, u64)>,
    retransmit: Option<u64>,
    // When to ask about a closed window, and the delay before the next time.
    probe: Option<(u64, u64)>,
    timeouts: u8,
    last: u64,
    pub nodelay: bool,
}

impl Sender {
    pub fn new(first: u32) -> Self {
        Self {
            first,
            queued: 0,
            fin: false,
            sent: 0,
            highest: 0,
            mss: DEFAULT_MSS,
            window: 0,
            largest_window: 0,
            window_seq: 0,
            window_ack: 0,
            congestion: 0,
            threshold: CAPACITY,
            acknowledged: 0,
            repeats: 0,
            recover: None,
            recovering: false,
            partial: false,
            resend: false,
            rto: MINIMUM_RTO,
            estimate: None,
            timed: None,
            retransmit: None,
            probe: None,
            timeouts: 0,
            last: 0,
            nodelay: false,
        }
    }

    fn initial(&self) -> usize {
        // RFC 5681, equation (1). The segments never exceed 2190 bytes.
        self.mss * if self.mss > 1095 { 3 } else { 4 }
    }

    /// The handshake is complete. `retried` tells that the SYN was repeated.
    pub fn start(&mut self, now: u64, seq: u32, ack: u32, window: usize, mss: usize, retried: bool) {
        self.first = ack;
        self.mss = mss;
        (self.window_seq, self.window_ack) = (seq, ack);
        (self.window, self.largest_window) = (window, window);
        self.last = now;
        self.congestion = if retried { mss } else { self.initial() };
        if retried {
            self.rto = 3000;
        }
    }

    pub fn room(&self) -> usize {
        CAPACITY - self.queued
    }

    pub fn queue(&mut self, ring: &mut Ring, bytes: &[u8]) -> usize {
        let count = bytes.len().min(self.room());
        store(ring, self.first.wrapping_add(self.queued as u32), &bytes[..count]);
        self.queued += count;
        count
    }

    fn total(&self) -> usize {
        self.queued + usize::from(self.fin)
    }

    pub fn pending(&self) -> bool {
        self.total() != 0
    }

    /// The sequence number after everything sent so far.
    pub fn end(&self) -> u32 {
        self.first.wrapping_add(self.highest as u32)
    }

    /// The next segment to send now. Call again until it returns None.
    pub fn poll(&mut self, now: u64) -> Option<Segment> {
        if self.sent != 0 && self.retransmit.is_some_and(|time| now >= time) {
            self.time_out();
        }
        if core::mem::take(&mut self.resend) {
            let length = self.queued.min(self.mss).min(self.highest);
            return Some(Segment {
                offset: 0,
                length,
                fin: length == self.queued && self.highest > self.queued,
            });
        }
        if self.sent == self.total() {
            return None;
        }
        if self.highest == 0 && now.saturating_sub(self.last) > self.rto {
            // The path may have changed while nothing was in flight.
            self.congestion = self.congestion.min(self.initial());
        }
        // The first two repeated acknowledgments each let out a new segment,
        // to produce the third one (RFC 3042).
        let limited = if self.recovering { 0 } else { self.repeats.min(2) as usize * self.mss };
        let usable = self.window.min(self.congestion + limited).saturating_sub(self.sent);
        let left = self.queued - self.sent.min(self.queued);
        let length = left.min(self.mss).min(usable);
        let idle = self.sent == 0;
        // Send full segments, the end of the queue, half the peer's window or
        // a repetition. Without TCP_NODELAY a short end waits for earlier
        // data to be acknowledged, as more may join it.
        let send = if left == 0 {
            idle || usable != 0
        } else {
            length == self.mss
                || length == left && (idle || self.nodelay || self.fin)
                || length != 0
                    && (idle && length >= self.largest_window / 2 || self.sent < self.highest)
        };
        if send {
            self.probe = None;
            let fin = self.fin && length == left && (left == 0 || usable > length);
            let offset = self.sent;
            self.record(now, length + usize::from(fin));
            return Some(Segment { offset, length, fin });
        }
        if !idle {
            return None;
        }
        // The peer's window is closed, and the update that opens it can get
        // lost. Ask with one byte, which a closed window does not accept.
        let first = self.rto.min(MAXIMUM_PROBE);
        let (time, delay) = *self.probe.get_or_insert((now + first, 2 * first));
        if now < time {
            return None;
        }
        if length != 0 {
            // The window stays small. Use it after all.
            self.probe = None;
            self.record(now, length);
            return Some(Segment { offset: 0, length, fin: false });
        }
        let delay = delay.min(MAXIMUM_PROBE);
        self.probe = Some((now + delay, 2 * delay));
        self.highest = self.highest.max(1);
        Some(Segment { offset: 0, length: 1, fin: false })
    }

    fn record(&mut self, now: u64, count: usize) {
        let end = self.sent + count;
        if end > self.highest {
            // Only data sent once has an unambiguous round trip.
            if self.timed.is_none() && self.sent == self.highest {
                self.timed = Some((self.first.wrapping_add(end as u32), now));
            }
            self.highest = end;
        }
        self.sent = end;
        self.last = now;
        self.retransmit.get_or_insert(now + self.rto);
    }

    fn time_out(&mut self) {
        if self.timeouts == 0 {
            self.threshold = (self.sent / 2).max(2 * self.mss);
        }
        self.timeouts = self.timeouts.saturating_add(1);
        if self.timeouts == 2 {
            // Full-size packets may vanish on this path without a report
            // (RFC 2923, section 2.1).
            self.mss = self.mss.min(DEFAULT_MSS);
        }
        self.rto = (self.rto * 2).min(MAXIMUM_RTO);
        self.recover = Some(self.end().wrapping_sub(1));
        self.recovering = false;
        self.congestion = self.mss;
        self.restart();
    }

    fn restart(&mut self) {
        self.sent = 0;
        self.acknowledged = 0;
        self.repeats = 0;
        self.resend = false;
        self.timed = None;
        self.retransmit = None;
    }

    /// A router could not forward a segment of this size.
    pub fn shrink(&mut self, mss: usize) {
        let mss = mss.max(DEFAULT_MSS);
        if mss < self.mss {
            self.congestion = (self.congestion * mss / self.mss).max(mss);
            self.mss = mss;
            self.recovering = false;
            self.restart();
        }
    }

    /// Process the ACK and window fields. The caller has checked that `ack`
    /// does not exceed `highest`. Returns whether the peer acknowledged more.
    pub fn acknowledge(&mut self, now: u64, seq: u32, ack: u32, window: usize, empty: bool) -> bool {
        let same = window == self.window;
        if after(seq, self.window_seq) || seq == self.window_seq && !after(self.window_ack, ack) {
            (self.window_seq, self.window_ack) = (seq, ack);
            self.window = window;
            self.largest_window = self.largest_window.max(window);
        }
        let count = ack.wrapping_sub(self.first) as usize;
        if count == 0 {
            if empty && same && self.sent != 0 {
                self.repeat(now, ack);
            }
            return false;
        }
        let bytes = count.min(self.queued);
        self.queued -= bytes;
        if count > bytes {
            self.fin = false;
        }
        self.first = ack;
        self.sent = self.sent.saturating_sub(count);
        self.highest -= count;
        self.repeats = 0;
        self.timeouts = 0;
        if let Some((_, start)) = self.timed.take_if(|(end, _)| !after(*end, ack)) {
            self.measure(now.saturating_sub(start));
        }
        let mut restart = true;
        if !self.recovering {
            self.grow(count);
        } else if self.recover.is_some_and(|last| after(ack, last)) {
            self.recovering = false;
            self.congestion = self.threshold.min(self.sent.max(self.mss) + self.mss);
        } else {
            // More of the same window was lost. Only the first of these
            // restarts the timer, so many losses end in a timeout.
            self.resend = true;
            self.congestion = self.congestion.saturating_sub(count)
                + if count >= self.mss { self.mss } else { 0 };
            self.congestion = self.congestion.max(self.mss);
            restart = !core::mem::replace(&mut self.partial, true);
        }
        if self.recover.is_some_and(|last| after(ack.wrapping_sub(1), last)) {
            self.recover = None;
        }
        if self.sent == 0 {
            self.retransmit = None;
        } else if restart {
            self.retransmit = Some(now + self.rto);
        }
        true
    }

    fn grow(&mut self, count: usize) {
        if self.congestion < self.threshold {
            self.congestion += count.min(self.mss);
        } else {
            self.acknowledged += count;
            if self.acknowledged >= self.congestion {
                self.acknowledged -= self.congestion;
                self.congestion += self.mss;
            }
        }
        // More than the ring is never in flight.
        self.congestion = self.congestion.min(CAPACITY);
    }

    fn repeat(&mut self, now: u64, ack: u32) {
        self.repeats += 1;
        if self.recovering {
            // Another segment has left the network.
            self.congestion = (self.congestion + self.mss).min(CAPACITY);
        } else if self.repeats == 3
            && self.recover.is_none_or(|last| after(ack.wrapping_sub(1), last))
        {
            self.threshold = (self.sent.min(self.congestion) / 2).max(2 * self.mss);
            self.congestion = self.threshold + 3 * self.mss;
            self.recover = Some(self.end().wrapping_sub(1));
            self.recovering = true;
            self.partial = false;
            self.resend = true;
            self.timed = None;
            self.retransmit = Some(now + self.rto);
        }
    }

    fn measure(&mut self, time: u64) {
        let (mean, variation) = match self.estimate {
            None => (time, time / 2),
            Some((mean, variation)) => (
                (7 * mean + time) / 8,
                (3 * variation + mean.abs_diff(time)) / 4,
            ),
        };
        self.estimate = Some((mean, variation));
        self.rto = (mean + (4 * variation).max(1)).clamp(MINIMUM_RTO, MAXIMUM_RTO);
    }
}
