//! Bounded housekeeping policy for the duplicate resident file-page cache.
//! These are internal DeadOS watermarks, not NT working-set quota values.

const INTERVAL_MS: u64 = 500;
const CACHE_HIGH: usize = 512;
const CACHE_LOW: usize = 384;
const FREE_LOW: usize = 256;
const FREE_HIGH: usize = 512;
const SWEEP_LIMIT: usize = 128;
const PRIVATE_SWEEP_LIMIT: usize = 32;

/// Disk writes are synchronous; keep the private sweep smaller than the
/// clean-file sweep, and react to ordinary RAM commitment pressure as well
/// as physical free-page pressure.
#[derive(Debug, Default)]
pub struct PrivatePressure {
    next: u64,
    active: bool,
}
impl PrivatePressure {
    pub fn budget(
        &mut self,
        now: u64,
        free: usize,
        ordinary: usize,
        slots: usize,
        resident_disk: usize,
        borrowed_disk: usize,
    ) -> usize {
        if now < self.next {
            return 0;
        }
        self.next = now.saturating_add(INTERVAL_MS);
        let available = free.min(ordinary);
        self.active = if self.active {
            available < FREE_HIGH
        } else {
            available < FREE_LOW
        };
        if !self.active {
            return 0;
        }
        let capacity = slots
            + if free < FREE_HIGH {
                resident_disk
            } else {
                borrowed_disk
            };
        FREE_HIGH
            .saturating_sub(available)
            .min(PRIVATE_SWEEP_LIMIT)
            .min(capacity)
    }
    pub fn physical_pressure(free: usize) -> bool {
        free < FREE_HIGH
    }
}

/// Clean image pages do not need paging slots or disk writes. Use the
/// ordinary-RAM watermark as well as the physical one, even without swap.
#[derive(Debug, Default)]
pub struct ImagePressure {
    next: u64,
    active: bool,
}
impl ImagePressure {
    pub fn budget(&mut self, now: u64, free: usize, ordinary: usize) -> usize {
        if now < self.next {
            return 0;
        }
        self.next = now.saturating_add(INTERVAL_MS);
        let available = free.min(ordinary);
        self.active = if self.active {
            available < FREE_HIGH
        } else {
            available < FREE_LOW
        };
        if self.active { FREE_HIGH.saturating_sub(available).min(64) } else { 0 }
    }
}

#[derive(Debug, Default)]
pub struct CachePressure {
    next: u64,
    cache_pressure: bool,
    ram_pressure: bool,
}

impl CachePressure {
    pub fn due(&self, now: u64) -> bool {
        now >= self.next
    }

    /// At most one bounded sweep per interval. Free RAM and cache occupancy
    /// have separate hysteresis, so low RAM alone need not empty the cache.
    pub fn budget(&mut self, now: u64, free: usize, cached: usize) -> usize {
        if !self.due(now) {
            return 0;
        }
        self.next = now.saturating_add(INTERVAL_MS);
        self.cache_pressure = if self.cache_pressure {
            cached > CACHE_LOW
        } else {
            cached > CACHE_HIGH
        };
        self.ram_pressure = if self.ram_pressure {
            free < FREE_HIGH
        } else {
            free < FREE_LOW
        };
        let cache = if self.cache_pressure {
            cached.saturating_sub(CACHE_LOW)
        } else {
            0
        };
        let ram = if self.ram_pressure {
            FREE_HIGH.saturating_sub(free)
        } else {
            0
        };
        cache.max(ram).min(cached).min(SWEEP_LIMIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_pressure_is_bounded_hysteretic_and_needs_no_paging_slots() {
        let mut p = ImagePressure::default();
        assert_eq!(p.budget(0, 5000, 300), 0);
        assert_eq!(p.budget(500, 5000, 255), 64);
        assert_eq!(p.budget(501, 0, 0), 0);
        assert_eq!(p.budget(1000, 5000, 500), 12);
        assert_eq!(p.budget(1500, 512, 512), 0);
        assert_eq!(p.budget(2000, 5000, 300), 0);
        assert_eq!(p.budget(2500, 240, 240), 64);
    }
    #[test]
    fn private_pressure_has_separate_bounded_io_budget_and_slot_constraints() {
        let mut p = PrivatePressure::default();
        assert_eq!(p.budget(0, 1000, 300, 100, 0, 0), 0);
        assert_eq!(p.budget(500, 1000, 255, 100, 0, 0), 32);
        assert_eq!(p.budget(501, 1000, 0, 100, 0, 0), 0);
        assert_eq!(p.budget(1000, 1000, 300, 0, 128, 0), 0);
        assert_eq!(p.budget(1500, 200, 0, 0, 7, 0), 7);
        assert_eq!(p.budget(2000, 512, 512, 100, 128, 0), 0);
        assert_eq!(p.budget(2500, 1000, 200, 0, 300, 17), 17);
    }

    #[test]
    fn cache_pressure_is_bounded_rate_limited_and_hysteretic() {
        let mut policy = CachePressure::default();
        assert_eq!(policy.budget(0, 10000, 512), 0);
        assert_eq!(policy.budget(499, 10000, 768), 0);
        assert_eq!(policy.budget(500, 10000, 768), 128);
        assert_eq!(policy.budget(1000, 10000, 500), 116);
        assert_eq!(policy.budget(1500, 10000, 384), 0);
        assert_eq!(policy.budget(2000, 10000, 500), 0);
    }

    #[test]
    fn physical_pressure_can_reclaim_below_cache_watermark() {
        let mut policy = CachePressure::default();
        assert_eq!(policy.budget(0, 255, 70), 70);
        assert_eq!(policy.budget(500, 440, 100), 72);
        assert_eq!(policy.budget(1000, 512, 100), 0);
        assert_eq!(policy.budget(1500, 300, 100), 0);
        assert_eq!(policy.budget(2000, 0, 0), 0);
    }
}
