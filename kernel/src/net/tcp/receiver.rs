//! Receive side of one stream: the window and segments that arrive early.
use super::{CAPACITY, Ring, after, load, store};

// Separate early ranges per stream. A further one is dropped and sent again.
const EARLY: usize = 8;

/// A byte's position in the ring is its sequence number, so early segments
/// go straight to their place.
#[derive(Default)]
pub(super) struct Receiver {
    /// The first sequence number that has not arrived.
    pub next: u32,
    /// Unread bytes before `next`.
    pub used: usize,
    /// Right edge of the window last offered to the peer. It never moves back.
    edge: u32,
    early: [(u32, u32); EARLY],
    count: usize,
    fin: Option<u32>,
    pub eof: bool,
    /// Acknowledgments owed. The peer detects a loss by counting repeated
    /// ones, so each early segment gets its own.
    pub acks: u8,
}

impl Receiver {
    pub fn start(&mut self, next: u32) {
        self.next = next;
        self.edge = next.wrapping_add(u32::from(u16::MAX));
        self.acks = 1;
    }

    fn free(&self) -> usize {
        CAPACITY - self.used
    }

    /// Distance of a segment from `next` if any part of it is new and fits.
    /// The ACK field of a segment at `next` counts even if the window is full.
    pub fn admits(&self, seq: u32, length: usize) -> bool {
        let offset = seq.wrapping_sub(self.next) as i32;
        match offset {
            0 => true,
            1.. => (offset as usize) < self.free(),
            _ => (offset.unsigned_abs() as usize) < length,
        }
    }

    /// Owe one acknowledgment without repeating it for the peer's count.
    pub fn owe(&mut self) {
        self.acks = self.acks.max(1);
    }

    /// Take the new part of an admitted segment.
    pub fn accept(&mut self, ring: &mut Ring, seq: u32, data: &[u8], fin: bool) {
        if data.is_empty() && !fin {
            return;
        }
        if self.eof {
            self.owe();
            return;
        }
        let old = (self.next.wrapping_sub(seq) as i32).max(0) as usize;
        let data = &data[old.min(data.len())..];
        let start = seq.wrapping_add(old as u32);
        let offset = start.wrapping_sub(self.next) as usize;
        let count = data.len().min(self.free() - offset);
        let end = start.wrapping_add(count as u32);
        store(ring, start, &data[..count]);
        if fin && count == data.len() {
            self.fin = Some(end);
        }
        if offset == 0 {
            self.owe();
            self.advance(end);
        } else {
            self.acks = self.acks.saturating_add(1);
            if count != 0 {
                self.hold(start, end);
            }
        }
        if self.fin == Some(self.next) {
            self.next = self.next.wrapping_add(1);
            self.eof = true;
            self.acks = 1;
        }
    }

    /// Everything before `end` has arrived. Add the early ranges it reaches.
    fn advance(&mut self, mut end: u32) {
        while let Some(i) = self.early[..self.count]
            .iter()
            .position(|&(first, _)| !after(first, end))
        {
            self.count -= 1;
            let (_, last) = self.early[i];
            self.early[i] = self.early[self.count];
            if after(last, end) {
                end = last;
            }
        }
        let count = end.wrapping_sub(self.next) as usize;
        if count != 0 {
            self.used += count;
            self.next = end;
            // Repeated acknowledgments of the old position are obsolete.
            self.acks = 1;
        }
    }

    fn hold(&mut self, mut first: u32, mut last: u32) {
        let mut kept = 0;
        for i in 0..self.count {
            let (a, b) = self.early[i];
            if after(first, b) || after(a, last) {
                self.early[kept] = (a, b);
                kept += 1;
            } else {
                if after(first, a) {
                    first = a;
                }
                if after(b, last) {
                    last = b;
                }
            }
        }
        if kept < EARLY {
            self.early[kept] = (first, last);
            kept += 1;
        }
        self.count = kept;
    }

    // The edge moves in steps, or the peer would answer with tiny segments
    // (RFC 9293, section 3.8.6.2.2).
    fn opened(&self, mss: usize) -> Option<u32> {
        let edge = self.next.wrapping_add(self.free().min(u16::MAX.into()) as u32);
        let gain = edge.wrapping_sub(self.edge) as i32;
        (gain >= mss.min(CAPACITY / 2) as i32).then_some(edge)
    }

    /// The window to offer in the next segment.
    pub fn window(&mut self, mss: usize) -> u16 {
        if let Some(edge) = self.opened(mss) {
            self.edge = edge;
        } else if after(self.next, self.edge) {
            self.edge = self.next;
        }
        self.edge.wrapping_sub(self.next) as u16
    }

    /// Copy unread bytes after the first `skip` ones.
    pub fn read(&self, ring: &Ring, skip: usize, out: &mut [u8]) -> usize {
        let left = self.used.saturating_sub(skip);
        let count = left.min(out.len());
        // The FIN took one sequence number but no space.
        let end = self.next.wrapping_sub(self.eof.into());
        load(ring, end.wrapping_sub(left as u32), &mut out[..count]);
        count
    }

    pub fn consume(&mut self, count: usize, mss: usize) {
        self.used -= count;
        // No data follows a FIN. The peer may have forgotten the connection
        // and would answer an update with a reset.
        if !self.eof && self.opened(mss).is_some() {
            self.owe();
        }
    }
}
