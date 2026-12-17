//! Fixed work, with one counter interval for each completed operation.
use super::TestResult;
use win32::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub const COUNT: usize = 60;

pub struct Timing {
    ticks: [u64; COUNT],
    pub len: usize,
    frequency: u64,
}

pub struct Summary {
    pub rate_tenths: u64,
    pub median_us: u64,
    pub p95_us: u64,
    pub total_us: u64,
}

fn counter() -> TestResult<i64> {
    let mut value = 0;
    if unsafe { QueryPerformanceCounter(&mut value) } == 0 || value < 0 {
        return Err("Performance counter unavailable".into());
    }
    Ok(value)
}

impl Timing {
    pub fn new() -> TestResult<Self> {
        let mut frequency = 0;
        if unsafe { QueryPerformanceFrequency(&mut frequency) } == 0 || frequency <= 0 {
            return Err("Timer frequency unavailable".into());
        }
        Ok(Self {
            ticks: [0; COUNT],
            len: 0,
            frequency: frequency as u64,
        })
    }
    pub fn measure<T>(&mut self, work: impl FnOnce() -> TestResult<T>) -> TestResult<T> {
        let start = counter()?;
        let result = work()?;
        let ticks = counter()? - start;
        if ticks <= 0 || self.len >= COUNT {
            return Err("Invalid timing interval".into());
        }
        self.ticks[self.len] = ticks as u64;
        self.len += 1;
        Ok(result)
    }

    pub fn summary(&self) -> Option<Summary> {
        if self.len != COUNT {
            return None;
        }
        let mut sorted = self.ticks;
        sorted.sort_unstable();
        let hz = u128::from(self.frequency);
        let total = sorted.iter().map(|&v| u128::from(v)).sum::<u128>();
        let micros = |ticks: u128, divisor: u128| {
            ((ticks * 1_000_000 + hz * divisor / 2) / (hz * divisor)) as u64
        };
        let middle = u128::from(sorted[COUNT / 2 - 1]) + u128::from(sorted[COUNT / 2]);
        Some(Summary {
            rate_tenths: ((COUNT as u128 * 10 * hz + total / 2) / total) as u64,
            median_us: micros(middle, 2),
            p95_us: micros(sorted[(95 * COUNT).div_ceil(100) - 1].into(), 1),
            total_us: micros(total, 1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_trials_have_statistics() {
        let mut t = Timing {
            ticks: core::array::from_fn(|i| (COUNT - i) as u64),
            len: COUNT - 1,
            frequency: 1000,
        };
        assert!(t.summary().is_none());
        t.len += 1;
        let s = t.summary().unwrap();
        assert_eq!(
            (s.median_us, s.p95_us, s.total_us, s.rate_tenths),
            (30500, 57000, 1830000, 328)
        );
    }
}
