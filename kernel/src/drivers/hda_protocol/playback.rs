//! Frame accounting for the two-second cyclic DMA buffer.
/// Leave half a revolution silent ahead of the producer at full capacity.
pub const RING_FRAMES: u32 = super::RATE * 2;
use deados_abi::AUDIO_FRAMES;
const _: () = assert!(AUDIO_FRAMES <= RING_FRAMES / 2);

#[derive(Default)]
pub struct Queue {
    read: u32,
    padding: u32,
}

/// Contiguous frame counts on each side of the wrap.
#[derive(Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub first: usize,
    pub second: usize,
}
fn span(start: u32, frames: u32) -> Span {
    let first = frames.min(RING_FRAMES - start);
    Span {
        start: start as usize,
        first: first as usize,
        second: (frames - first) as usize,
    }
}
impl Queue {
    pub fn padding(&self) -> u32 {
        self.padding
    }
    /// Locate the unplayed tail for a stopped stream, then rebase its
    /// accounting to match the reset hardware cursor.
    pub fn rebase(&mut self) -> Span {
        let pending = span(self.read, self.padding);
        self.read = 0;
        pending
    }
    pub fn push(&mut self, frames: u32) -> Option<Span> {
        if frames == 0 || frames > AUDIO_FRAMES - self.padding {
            return None;
        }
        let start = (self.read + self.padding) % RING_FRAMES;
        self.padding += frames;
        Some(span(start, frames))
    }
    // Service at least once per revolution. A late observation beyond
    // the queued tail consumes only submitted frames, never future data.
    pub fn advance(&mut self, bytes: u32) -> Option<Span> {
        if bytes >= RING_FRAMES * 4 {
            return None;
        }
        let position = bytes / 4;
        let count = ((position + RING_FRAMES - self.read) % RING_FRAMES).min(self.padding);
        let retired = span(self.read, count);
        self.padding -= count;
        self.read = position;
        Some(retired)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_preserves_wrapped_tail_and_restarts_at_zero() {
        let mut q = Queue::default();
        q.push(AUDIO_FRAMES).unwrap();
        q.advance(40_000 * 4).unwrap();
        q.push(40_000).unwrap();
        q.advance(81_000 * 4).unwrap();
        q.push(10_000).unwrap();
        assert_eq!(
            q.rebase(),
            Span {
                start: 81_000,
                first: 15_000,
                second: 2000
            }
        );
        assert_eq!(q.advance(0).unwrap().first, 0);
        assert_eq!(q.padding(), 17_000);
        assert_eq!(q.push(50).unwrap().start, 17_000);
    }
    #[test]
    fn back_pressure_wrap_and_underrun() {
        let mut q = Queue::default();
        assert_eq!(q.push(0), None);
        q.push(AUDIO_FRAMES).unwrap();
        assert_eq!(q.push(1), None);
        assert_eq!(q.advance(RING_FRAMES * 4), None);
        assert_eq!(q.padding(), AUDIO_FRAMES);
        assert_eq!(q.advance(44_000 * 4 + 3).unwrap().first, 44_000);
        q.push(44_000).unwrap();
        q.advance(88_000 * 4).unwrap();
        assert_eq!(
            q.push(10_000),
            Some(Span {
                start: 92_000,
                first: 4000,
                second: 6000
            })
        );
        assert_eq!(
            q.advance(2000 * 4),
            Some(Span {
                start: 88_000,
                first: 8000,
                second: 2000
            })
        );
        assert_eq!(q.padding(), 4000);
        assert_eq!(q.advance(12_000 * 4).unwrap().first, 4000);
        assert_eq!(q.padding(), 0);
    }
}
