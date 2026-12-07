//! The clock's two lines: the local time and date in the en-US forms Windows
//! shows, "2:05 PM" over "12/4/2026".
use core::sync::atomic::{AtomicU32, Ordering};

use win32::text::Text;
use win32::{GetLocalTime, SystemTime};

/// The minute last painted, as [`minute`] counts it.
static SHOWN: AtomicU32 = AtomicU32::new(u32::MAX);

fn now() -> SystemTime {
    let mut time = SystemTime::default();
    unsafe { GetLocalTime(&mut time) };
    time
}

/// A count that changes exactly when the displayed text does.
fn minute(time: &SystemTime) -> u32 {
    let days = (u32::from(time.year) * 13 + u32::from(time.month)) * 32 + u32::from(time.day);
    (days * 24 + u32::from(time.hour)) * 60 + u32::from(time.minute)
}

/// Whether the clock shows another minute than it last painted.
pub fn changed() -> bool {
    minute(&now()) != SHOWN.load(Ordering::Relaxed)
}

/// The time and date lines for now, which are thereby the ones shown.
pub fn lines() -> (Text<16>, Text<16>) {
    let time = now();
    SHOWN.store(minute(&time), Ordering::Relaxed);
    let hour = match time.hour % 12 { 0 => 12, hour => hour };
    let mut first = Text::new();
    first.number(u32::from(hour)).push(":").padded(u32::from(time.minute), 2)
        .push(if time.hour < 12 { " AM" } else { " PM" });
    let mut second = Text::new();
    second.number(u32::from(time.month)).push("/").number(u32::from(time.day))
        .push("/").number(u32::from(time.year));
    (first, second)
}
