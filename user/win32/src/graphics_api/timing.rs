//! Timestamp domain of the synchronous D3D command stream. Both the
//! software renderer and Gen6 readback finish before the next command.
//! These are completion timestamps including CPU work, not GPU cycles.

pub(crate) fn timestamp() -> Option<u64> {
    let mut counter = 0;
    // SAFETY: both calls receive writable local i64 storage.
    (unsafe { crate::QueryPerformanceCounter(&mut counter) } != 0 && counter >= 0)
        .then_some(counter as u64)
}

pub(crate) fn frequency() -> Option<u64> {
    let mut hz = 0;
    (unsafe { crate::QueryPerformanceFrequency(&mut hz) } != 0 && hz > 0).then_some(hz as u64)
}

#[derive(Clone, Copy)]
pub(crate) struct Interval {
    start: u64,
    hz: u64,
}
impl Interval {
    pub(crate) fn begin() -> Option<Self> {
        Some(Self {
            start: timestamp()?,
            hz: frequency()?,
        })
    }

    pub(crate) fn end(self) -> Option<(u64, bool)> {
        let hz = frequency()?;
        let now = timestamp()?;
        Some((hz, hz != self.hz || now < self.start))
    }
}
