//! Two independent split-ring chains. Used elements identify the chain,
//! not its submission order. Only reset can cancel a loan.
use super::{Command, DISPLAY_WORDS, HEADER, completed};

pub const CHAINS: usize = 2;

struct Request {
    command: Option<Command>,
    ticket: u64,
    start: u64,
}

#[derive(Default)]
pub struct Control {
    available: u16,
    used: u16,
    sequence: u64,
    pending: [Option<Request>; CHAINS],
}

impl Control {
    pub fn available(&self) -> u16 {
        self.available
    }
    pub fn used(&self) -> u16 {
        self.used
    }

    /// Check before writing even the first word of the next packet.
    pub fn ticket(&self, slot: usize) -> Result<u64, &'static str> {
        if !matches!(self.pending.get(slot), Some(None)) {
            return Err("control queue busy");
        }
        self.sequence.checked_add(1).ok_or("fence exhausted")
    }

    pub fn begin(
        &mut self,
        slot: usize,
        command: Option<Command>,
        now: u64,
    ) -> Result<(), &'static str> {
        self.sequence = self.ticket(slot)?;
        self.pending[slot] = Some(Request {
            command,
            start: now,
            ticket: self.sequence,
        });
        self.available = self.available.wrapping_add(1);
        Ok(())
    }

    pub fn outstanding(&self, slot: usize) -> Option<(u64, Option<Command>)> {
        self.pending
            .get(slot)?
            .as_ref()
            .map(|r| (r.ticket, r.command))
    }

    /// Check every loan when the used ring is empty. Polling, or completing
    /// the other chain, must never renew a device deadline.
    pub fn ready(&self, used: u16, now: u64, timeout: u64) -> Result<bool, &'static str> {
        let n = used.wrapping_sub(self.used);
        if self.available == self.used {
            return Err("no control request");
        }
        if n > self.available.wrapping_sub(self.used) {
            return Err("invalid control index");
        }
        if n == 0
            && self
                .pending
                .iter()
                .flatten()
                .any(|r| now.wrapping_sub(r.start) >= timeout)
        {
            return Err("command timeout");
        }
        Ok(n != 0)
    }

    /// Only call after observing a used element with an acquire fence.
    /// Bound the device-selected slot and length before reading any reply.
    pub fn complete(
        &mut self,
        head: u32,
        bytes: u32,
        read: impl FnOnce(usize, &mut [u32]),
    ) -> Result<usize, &'static str> {
        let slot = (head / 2) as usize;
        let (ticket, command) = self.outstanding(slot).ok_or("unknown control chain")?;
        let count = command.map_or(HEADER, Command::response_words);
        if head % 2 != 0 || bytes != (count * 4) as u32 {
            return Err("invalid control completion");
        }
        let mut reply = [0; DISPLAY_WORDS];
        let reply = &mut reply[..count];
        read(slot, reply);
        if !completed(matches!(command, Some(Command::DisplayInfo)), ticket, reply) {
            return Err("command rejected or stale fence");
        }
        self.used = self.used.wrapping_add(1);
        self.pending[slot] = None;
        Ok(slot)
    }

    /// Only after reset. Do not recycle old fence numbers.
    pub fn reset(&mut self) {
        self.available = 0;
        self.used = 0;
        self.pending = [None, None];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(words: &mut [u32], ticket: u64) {
        words.copy_from_slice(&[0x1100, 1, ticket as u32, (ticket >> 32) as u32, 0, 0]);
    }

    #[test]
    fn reverse_completion_and_slot_reuse_across_ring_wrap() {
        let mut q = Control {
            used: u16::MAX,
            available: u16::MAX,
            sequence: u32::MAX as u64,
            ..Default::default()
        };
        let draw = q.ticket(0).unwrap();
        q.begin(0, None, 1).unwrap();
        assert_eq!(q.ticket(1), Ok(draw + 1));
        q.begin(1, None, 2).unwrap();
        assert_eq!(q.available(), 1);
        assert!(q.begin(1, None, 3).is_err());
        assert!(q.begin(2, None, 3).is_err());
        assert_eq!(q.ready(u16::MAX, 3, 5), Ok(false));
        assert!(q.ready(2, 4, 5).is_err());
        assert_eq!(q.ready(1, 4, 5), Ok(true));
        assert_eq!(
            q.complete(2, 24, |slot, words| {
                assert_eq!(slot, 1);
                reply(words, draw + 1)
            }),
            Ok(1)
        );
        assert_eq!(q.used(), 0);
        assert!(q.ticket(0).is_err());
        assert!(q.complete(2, 24, |_, _| panic!()).is_err());
        q.begin(1, None, 5).unwrap();
        assert_eq!(q.ready(1, 8, 5), Ok(true));
        assert_eq!(q.complete(0, 24, |_, w| reply(w, draw)), Ok(0));
        assert_eq!(q.ready(1, 9, 5), Ok(false));
        assert_eq!(q.complete(2, 24, |_, w| reply(w, draw + 2)), Ok(1));
        assert_eq!(q.used(), q.available());
        assert!(q.ready(2, 10, 5).is_err());
    }

    #[test]
    fn independent_deadlines_and_reset_after_two_unconfirmed_requests() {
        let mut q = Control::default();
        q.begin(0, Some(Command::Create), u64::MAX - 2).unwrap();
        q.begin(1, None, 0).unwrap();
        assert_eq!(q.ready(0, 1, 5), Ok(false));
        assert_eq!(q.ready(0, 2, 5), Err("command timeout"));
        assert!(matches!(q.outstanding(0), Some((1, Some(Command::Create)))));
        assert!(q.ticket(0).is_err() && q.ticket(1).is_err());
        q.reset();
        assert_eq!(q.available(), 0);
        assert_eq!(q.used(), 0);
        assert_eq!(q.ticket(0), Ok(3));
        assert_eq!(q.ticket(1), Ok(3));
        q.begin(1, None, 3).unwrap();
        assert!(q.complete(2, 24, |_, r| reply(r, 2)).is_err());
        assert!(q.ticket(1).is_err());
    }

    #[test]
    fn malformed_completions_keep_both_loans_until_reset() {
        for (id, bytes, fence, status) in [
            (1, 24, 1, 0x1100),
            (u32::MAX, 24, 1, 0x1100),
            (4, 24, 1, 0x1100),
            (0, 20, 1, 0x1100),
            (0, 28, 1, 0x1100),
            (0, 24, 1 + (1u64 << 32), 0x1100),
            (0, 24, 1, 0x1200),
            (2, 24, 1, 0x1100),
        ] {
            let mut q = Control::default();
            q.begin(0, None, 0).unwrap();
            q.begin(1, None, 0).unwrap();
            assert!(
                q.complete(id, bytes, |slot, r| {
                    assert_eq!(id, slot as u32 * 2);
                    assert_eq!(bytes, 24);
                    reply(r, fence);
                    r[0] = status;
                })
                .is_err()
            );
            assert_eq!(q.used(), 0);
            assert!(q.ticket(0).is_err() && q.ticket(1).is_err());
        }
        let mut q = Control {
            sequence: u64::MAX,
            ..Default::default()
        };
        assert!(q.begin(0, None, 0).is_err());
    }
}
