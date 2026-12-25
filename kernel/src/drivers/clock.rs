//! UTC CMOS boot time and PIT-calibrated monotonic TSC for the PC profile.
use crate::arch::{in8, out8};
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering::*};
pub(crate) struct Clock {
    epoch: Epoch,
    speaker_until: Option<u64>,
}
/// Everything a time query needs besides the running processor's TSC.
#[derive(Clone, Copy)]
pub(crate) struct Epoch {
    start: u64,
    hz: u64,
    utc_at_start: u64,
}
// The system clock's epoch, for queries answered without the World. Only the
// World's owner writes it, while no AP runs a user slice. Launching a slice
// releases the mailbox that the AP acquires, so the AP sees the whole epoch.
static START: AtomicU64 = AtomicU64::new(0);
static UTC_AT_START: AtomicU64 = AtomicU64::new(0);
static HZ: AtomicU64 = AtomicU64::new(0);

impl Epoch {
    /// The published system clock, or None before `Clock::publish`.
    pub(crate) fn system() -> Option<Self> {
        let hz = HZ.load(Relaxed);
        (hz != 0).then(|| Self {
            start: START.load(Relaxed),
            hz,
            utc_at_start: UTC_AT_START.load(Relaxed),
        })
    }
    pub(crate) fn performance_count(&self) -> u64 {
        ticks().wrapping_sub(self.start)
    }
    pub(crate) fn frequency(&self) -> u64 {
        self.hz
    }
    pub(crate) fn milliseconds(&self) -> u64 {
        (u128::from(self.performance_count()) * 1000 / u128::from(self.hz)) as u64
    }
    pub(crate) fn file_time(&self) -> Option<i64> {
        let elapsed = u128::from(self.performance_count()) * u128::from(deados_time::SECOND)
            / u128::from(self.hz);
        let value = u128::from(self.utc_at_start).checked_add(elapsed)?;
        i64::try_from(value).ok()
    }
}
// Intel SDM Vol 2, RDTSC. Drain preceding scanout stores and keep later
// work on the far side of the timestamp. Also act as a compiler barrier.
pub(crate) fn stamp() -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: MFENCE and LFENCE are available on the AMD64 baseline.
    unsafe {
        core::arch::asm!("mfence", "lfence", "rdtsc", "lfence",
            out("eax") lo, out("edx") hi, options(nostack, preserves_flags));
    }
    (u64::from(hi) << 32) | u64::from(lo)
}

pub(crate) fn ticks() -> u64 {
    let lo: u32;
    let hi: u32;
    unsafe {
        asm!("lfence","rdtsc",out("eax")lo,out("edx")hi,options(nomem,nostack));
    }
    (u64::from(hi) << 32) | u64::from(lo)
}
impl Clock {
    /// Calibrate the BSP's TSC before using device deadlines; no RTC required.
    pub(crate) fn calibrate_tsc() -> Result<u64, &'static str> {
        let saved = unsafe { in8(0x61) };
        unsafe {
            out8(0x61, saved & !3);
            out8(0x43, 0xb0);
            out8(0x42, (11932 & 255) as u8);
            out8(0x42, (11932 >> 8) as u8);
        }
        let start = ticks();
        unsafe {
            out8(0x61, (saved & !2) | 1);
        }
        let mut complete = false;
        for _ in 0..2_000_000 {
            if unsafe { in8(0x61) } & 0x20 != 0 {
                complete = true;
                break;
            }
        }
        let elapsed = ticks() - start;
        unsafe {
            out8(0x61, saved);
        }
        if !complete || elapsed == 0 {
            return Err("PIT calibration");
        }
        Ok(elapsed
            .checked_mul(1193182)
            .ok_or("TSC calibration overflow")?
            / 11932)
    }
    pub(crate) fn new() -> Result<Self, &'static str> {
        let hz = Self::calibrate_tsc()?;
        let utc_at_start = deados_time::encode(&Self::rtc_time()).ok_or("invalid UTC CMOS time")?;
        Ok(Self {
            epoch: Epoch {
                start: ticks(),
                hz,
                utc_at_start,
            },
            speaker_until: None,
        })
    }
    /// Make this the clock that `Epoch::system` reads.
    pub(crate) fn publish(&self) {
        START.store(self.epoch.start, Relaxed);
        UTC_AT_START.store(self.epoch.utc_at_start, Relaxed);
        HZ.store(self.epoch.hz, Relaxed);
    }
    /// Channel 2 is free after boot calibration. Channel 0 keeps ticking.
    pub(crate) fn tone(&mut self, frequency: u32, duration: u32) {
        let divisor = (1_193_182u32 / frequency) as u16;
        unsafe {
            let control = in8(0x61);
            out8(0x61, control & !3);
            out8(0x43, 0xb6);
            out8(0x42, divisor as u8);
            out8(0x42, (divisor >> 8) as u8);
            out8(0x61, control | 3);
        }
        self.speaker_until = Some(self.milliseconds() + u64::from(duration));
    }

    pub(crate) fn service_speaker(&mut self) {
        if self
            .speaker_until
            .is_some_and(|end| self.milliseconds() >= end)
        {
            self.silence();
        }
    }

    pub(crate) fn silence(&mut self) {
        if self.speaker_until.take().is_some() {
            unsafe { out8(0x61, in8(0x61) & !3) };
        }
    }

    /// Firmware can reset the TSC on wake. Continue the old performance
    /// counter epoch and advance wall time from CMOS if it moved forward.
    /// Every AP must be idle, because this replaces the published epoch.
    pub(crate) fn resume(&mut self, before: u64) {
        let Epoch {
            hz, utc_at_start, ..
        } = self.epoch;
        let rtc = deados_time::encode(&Self::rtc_time()).unwrap_or(utc_at_start);
        let elapsed = u128::from(rtc.saturating_sub(utc_at_start)) * u128::from(hz)
            / u128::from(deados_time::SECOND);
        let since = u64::try_from(elapsed).unwrap_or(before).max(before);
        self.epoch.start = ticks().wrapping_sub(since);
        self.publish();
    }

    pub(crate) fn performance_count(&self) -> u64 {
        self.epoch.performance_count()
    }
    pub(crate) fn frequency(&self) -> u64 {
        self.epoch.frequency()
    }
    pub(crate) fn milliseconds(&self) -> u64 {
        self.epoch.milliseconds()
    }
    pub(crate) fn file_time(&self) -> Option<i64> {
        self.epoch.file_time()
    }
    pub(crate) fn local_time(&self) -> deados_abi::SystemTime {
        // UTC is the configured local zone for the selected machine profile.
        deados_time::decode(self.file_time().expect("clock range") as u64).expect("clock calendar")
    }
    fn rtc_time() -> deados_abi::SystemTime {
        fn read(index: u8) -> u8 {
            unsafe {
                out8(0x70, index | 0x80);
                let value = in8(0x71);
                out8(0x70, 0);
                value
            }
        }
        let mut values = [0; 8];
        let mut mode = 0;
        for _ in 0..100 {
            if read(0x0a) & 0x80 != 0 {
                continue;
            }
            values = [
                read(0),
                read(2),
                read(4),
                read(7),
                read(8),
                read(9),
                read(6),
                read(0x32),
            ];
            mode = read(0x0b);
            if read(0x0a) & 0x80 == 0 && read(0) == values[0] {
                break;
            }
        }
        let bcd = |v: u8| {
            if mode & 4 != 0 {
                u16::from(v)
            } else {
                u16::from(v & 15) + u16::from(v >> 4) * 10
            }
        };
        let mut hour = bcd(values[2] & 0x7f);
        if mode & 2 == 0 {
            hour = hour % 12 + if values[2] & 0x80 != 0 { 12 } else { 0 };
        }
        deados_abi::SystemTime {
            year: bcd(values[7]) * 100 + bcd(values[5]),
            month: bcd(values[4]),
            day: bcd(values[3]),
            weekday: bcd(values[6]).saturating_sub(1),
            hour,
            minute: bcd(values[1]),
            second: bcd(values[0]),
            milliseconds: 0,
        }
    }
}
