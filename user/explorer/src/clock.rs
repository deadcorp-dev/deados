//! Local time and date in the shell's en-US format.
use win32::text::Text;
use win32::{GetLocalTime, SystemTime};

pub fn date() -> Text<16> {
    let mut time = SystemTime::default();
    unsafe { GetLocalTime(&mut time) };
    let mut text = Text::new();
    text.number(time.month.into())
        .push("/")
        .number(time.day.into())
        .push("/")
        .number(time.year.into());
    text
}

pub fn time() -> Text<16> {
    let mut time = SystemTime::default();
    unsafe { GetLocalTime(&mut time) };
    let hour = match time.hour % 12 {
        0 => 12,
        hour => hour,
    };
    let mut text = Text::new();
    text.number(u32::from(hour))
        .push(":")
        .padded(u32::from(time.minute), 2)
        .push(if time.hour < 12 { " AM" } else { " PM" });
    text
}
