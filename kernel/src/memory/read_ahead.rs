//! Private paging read-ahead policy. This is a bounded DeadOS heuristic,
//! not an externally defined NT working-set policy.
pub const PAGE_IN_BATCH: usize = 8;
// Sequential writes into a shared buffer need no disk I/O or read buffer.
// Bound each demand and its neighbors to 256 KiB of zero-filled pages.
pub const ZERO_FILL_BATCH: usize = 64;
const _: () = assert!(ZERO_FILL_BATCH >= PAGE_IN_BATCH);
const PAGE: u64 = 4096;
// Leave the pressure sweep's high-water target available for normal work.
const ORDINARY_RESERVE: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Forward,
    Backward,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoredRun {
    /// Lowest virtual address, even when the access stream runs backward.
    pub base: u64,
    pub pages: usize,
}
impl StoredRun {
    /// Remove the demanded page at the appropriate end of an inclusive run.
    pub fn neighbors(self, direction: Direction) -> Option<Self> {
        if self.pages <= 1 {
            return None;
        }
        Some(Self {
            base: match direction {
                Direction::Forward => self.base.checked_add(PAGE)?,
                Direction::Backward => self.base,
            },
            pages: self.pages - 1,
        })
    }
}

#[derive(Debug, Default)]
pub struct ReadAhead {
    // The endpoint of the preceding successful demand plus its read-ahead.
    anchor: Option<(u64, u64)>,
}
impl ReadAhead {
    pub fn direction(&self, region: u64, page: u64) -> Option<Direction> {
        let (previous_region, previous) = self.anchor?;
        if previous_region != region {
            return None;
        }
        if previous.checked_add(PAGE) == Some(page) {
            Some(Direction::Forward)
        } else if previous.checked_sub(PAGE) == Some(page) {
            Some(Direction::Backward)
        } else {
            None
        }
    }

    pub fn record(&mut self, region: u64, page: u64, direction: Option<Direction>, extra: usize) {
        // Only successfully published neighbors extend the prediction.
        let distance = extra.min(ZERO_FILL_BATCH - 1) as u64 * PAGE;
        let endpoint = match direction {
            Some(Direction::Forward) => page.checked_add(distance),
            Some(Direction::Backward) => page.checked_sub(distance),
            None => Some(page),
        };
        self.anchor = endpoint.map(|end| (region, end));
    }
    pub fn reset(&mut self) {
        self.anchor = None;
    }
}

/// Speculation must never force a replacement or consume the ordinary
/// reserve. Account for the demanded page before admitting neighbors.
pub fn speculative_budget(ordinary: usize, disk_available: usize) -> usize {
    ordinary
        .saturating_sub(ORDINARY_RESERVE + 1)
        .min(disk_available.saturating_sub(1))
        .min(PAGE_IN_BATCH - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequential_prediction_tracks_only_successful_runs_and_resets_on_jumps() {
        let mut state = ReadAhead::default();
        let base = 0x1000000000;
        assert_eq!(state.direction(base, base), None);
        state.record(base, base, None, 0);
        assert_eq!(state.direction(base, base + PAGE), Some(Direction::Forward));
        state.record(base, base + PAGE, Some(Direction::Forward), 7);
        assert_eq!(
            state.direction(base, base + 9 * PAGE),
            Some(Direction::Forward)
        );
        assert_eq!(state.direction(base + PAGE, base + 9 * PAGE), None);
        assert_eq!(state.direction(base, base + 20 * PAGE), None);
        state.record(base, base + 20 * PAGE, None, 0);
        assert_eq!(
            state.direction(base, base + 19 * PAGE),
            Some(Direction::Backward)
        );
        state.record(base, base + 19 * PAGE, Some(Direction::Backward), 3);
        assert_eq!(
            state.direction(base, base + 15 * PAGE),
            Some(Direction::Backward)
        );
        state.reset();
        assert_eq!(state.direction(base, base + 15 * PAGE), None);
    }

    #[test]
    fn zero_fill_tracks_the_last_attachment_in_both_directions() {
        let mut state = ReadAhead::default();
        let base = 0x10000;
        let stride = ZERO_FILL_BATCH as u64 * PAGE;
        state.record(base, base, Some(Direction::Forward), ZERO_FILL_BATCH - 1);
        assert_eq!(
            state.direction(base, base + stride),
            Some(Direction::Forward)
        );
        assert_eq!(state.direction(base, base + 8 * PAGE), None);
        state.record(
            base,
            base + stride,
            Some(Direction::Backward),
            ZERO_FILL_BATCH - 1,
        );
        assert_eq!(state.direction(base, base), Some(Direction::Backward));
    }

    #[test]
    fn speculation_never_crosses_the_resident_budget_or_overflows() {
        assert_eq!(speculative_budget(0, 256), 0);
        assert_eq!(speculative_budget(2000, 0), 0);
        assert_eq!(speculative_budget(513, 256), 0);
        assert_eq!(speculative_budget(516, 100), 3);
        assert_eq!(speculative_budget(900, 4), 3);
        assert_eq!(speculative_budget(900, 100), 7);
        let run = StoredRun {
            base: PAGE,
            pages: 4,
        };
        assert_eq!(
            run.neighbors(Direction::Forward),
            Some(StoredRun {
                base: 2 * PAGE,
                pages: 3
            })
        );
        assert_eq!(
            run.neighbors(Direction::Backward),
            Some(StoredRun {
                base: PAGE,
                pages: 3
            })
        );
        assert_eq!(
            StoredRun {
                base: PAGE,
                pages: 1
            }
            .neighbors(Direction::Forward),
            None
        );
    }
}
