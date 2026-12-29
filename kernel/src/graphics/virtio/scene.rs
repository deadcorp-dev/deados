//! One compositor publication. Opposite sides of a protected direct
//! client must stay separate even when both rectangles arrive together.
use super::{Command, Region};
use deados_abi::compositor::MAX_DAMAGE;

#[derive(Default)]
pub struct Transfers {
    regions: [Option<Region>; MAX_DAMAGE],
    count: usize,
    step: usize,
    joined: usize,
    damage: Option<Region>,
}

impl Transfers {
    pub fn rectangles(&self) -> usize {
        self.count
    }

    /// A client blit must miss every captured rectangle, even across a
    /// gap in their bounding box. Include rectangles already in flight.
    pub fn disjoint(&self, dst: Region) -> bool {
        self.regions[..self.count].iter().flatten().all(|r| {
            let before = |x: u32, w: u32, y| x.checked_add(w).is_some_and(|end| end <= y);
            before(r.x, r.width, dst.x)
                || before(dst.x, dst.width, r.x)
                || before(r.y, r.height, dst.y)
                || before(dst.y, dst.height, r.y)
        })
    }

    pub fn push(&mut self, r: Region) -> bool {
        if self.step != 0 || self.count >= MAX_DAMAGE {
            return false;
        }
        self.regions[self.count] = Some(r);
        self.count += 1;
        true
    }

    /// Only the visibility operation can span a gap. Each transfer
    /// reads exactly one captured rectangle from guest backing.
    pub fn joined(&self) -> usize {
        self.joined
    }

    pub fn flush_region(&self, dst: Region) -> Region {
        self.damage.map_or(dst, |r| dst.include(r))
    }

    /// The caller retains the blit and the captured scene until the
    /// common flush response. Only join an already accepted, disjoint
    /// blit on this scanout. Never wait for a future presentation.
    pub fn advance(&mut self, display: Option<Region>) -> Option<Command> {
        while self.step / 2 < self.count {
            let r = self.regions[self.step / 2]?;
            self.step += 1;
            if self.step % 2 == 1 {
                return Some(Command::Transfer(r));
            }
            if !display.is_some_and(|dst| self.disjoint(dst)) {
                return Some(Command::Flush(r));
            }
            self.damage = Some(self.damage.map_or(r, |old| old.include(r)));
            self.joined += 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_visibility_can_cross_the_retained_gap() {
        let left = Region::full(8, 4);
        let right = Region { x: 16, ..left };
        let front = Region { x: 8, ..left };
        for late in [false, true] {
            let mut t = Transfers::default();
            assert!(t.push(left) && t.push(right));
            assert!(matches!(t.advance(None),Some(Command::Transfer(r)) if r == left));
            if late {
                assert!(matches!(t.advance(None),Some(Command::Flush(r)) if r == left));
            }
            assert!(matches!(t.advance(Some(front)),Some(Command::Transfer(r)) if r == right));
            assert!(t.advance(Some(front)).is_none());
            assert_eq!(t.joined(), if late { 1 } else { 2 });
            let combined = t.flush_region(front);
            assert_eq!(
                combined,
                if late {
                    front.include(right)
                } else {
                    left.include(right)
                }
            );
            assert!(!t.push(front));
            assert!(t.advance(Some(front)).is_none());
        }
    }

    #[test]
    fn intersecting_blit_keeps_every_visibility_fence() {
        let mut t = Transfers::default();
        let a = Region::full(4, 4);
        let b = Region { x: 8, ..a };
        assert!(t.push(a) && t.push(b));
        for rect in [a, b] {
            assert!(matches!(t.advance(Some(b)),Some(Command::Transfer(r)) if r == rect));
            assert!(matches!(t.advance(Some(b)),Some(Command::Flush(r)) if r == rect));
        }
        assert!(t.advance(Some(b)).is_none());
        assert_eq!(t.joined(), 0);
        assert_eq!(t.flush_region(b), b);
    }

    #[test]
    fn protected_gap_survives_every_transfer_and_flush() {
        let mut t = Transfers::default();
        assert!(t.advance(None).is_none());
        let rect = |i| Region {
            x: 8 * i as u32,
            ..Region::full(3, 5)
        };
        for i in 0..MAX_DAMAGE {
            assert!(t.push(rect(i)));
        }
        assert!(!t.push(rect(0)));
        assert!(t.disjoint(Region {
            x: 3,
            ..Region::full(5, 5)
        }));
        assert!(!t.disjoint(Region {
            x: 3,
            ..Region::full(6, 5)
        }));
        assert!(!t.disjoint(Region { y: 4, ..rect(1) }));
        assert!(t.disjoint(Region { y: 5, ..rect(1) }));
        for i in 0..MAX_DAMAGE {
            assert!(matches!(t.advance(None), Some(Command::Transfer(r)) if r == rect(i)));
            assert!(matches!(t.advance(None), Some(Command::Flush(r)) if r == rect(i)));
        }
        assert!(t.advance(None).is_none());
    }
}
