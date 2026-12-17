//! CRT time uses the guest clock and time-zone policy, with whole seconds
//! since 1970. Broken-down time and asctime each reuse a CRT-owned buffer.
use crate::stdlib::errno;
use core::ptr;
use deados_bindings::*;
const EPOCH: i64 = 11644473600;
const SECOND: i64 = 10_000_000;
pub(super) fn seconds(parts: [u32; 2]) -> i64 {
    let ticks = (i64::from(parts[1]) << 32) | i64::from(parts[0]);
    if ticks <= 0 {
        -1
    } else {
        ticks / SECOND - EPOCH
    }
}
static mut BASE: u64 = 0;
pub(super) unsafe fn start() {
    unsafe { BASE = GetTickCount64() }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clock() -> i32 {
    i32::try_from(unsafe { GetTickCount64().saturating_sub(BASE) }).unwrap_or(-1)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _time64(out: *mut i64) -> i64 {
    let mut value = FileTime::default();
    unsafe { GetSystemTimeAsFileTime(&mut value) }
    let t = seconds([value.low, value.high]);
    if !out.is_null() {
        unsafe { out.write(t) }
    }
    t
}
#[repr(C)]
pub struct Tm {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    weekday: i32,
    yearday: i32,
    dst: i32,
}
const _: () = assert!(size_of::<Tm>() == 36 && core::mem::offset_of!(Tm, weekday) == 24);
static mut TIME: Tm = unsafe { core::mem::zeroed() };
static mut TEXT: [u8; 26] = [0; 26];

unsafe fn split(input: *const i64, local: bool) -> *mut Tm {
    let Some(t) = (unsafe { input.as_ref() })
        .copied()
        .filter(|v| (0..=32535215999).contains(v))
    else {
        errno(22);
        return ptr::null_mut();
    };
    let ticks = (t + EPOCH) * SECOND;
    let mut file = FileTime {
        low: ticks as u32,
        high: (ticks >> 32) as u32,
    };
    if local {
        let utc = file;
        if unsafe { FileTimeToLocalFileTime(&utc, &mut file) } == 0 {
            errno(22);
            return ptr::null_mut();
        }
    }
    let mut st = SystemTime::default();
    if unsafe { FileTimeToSystemTime(&file, &mut st) } == 0 {
        errno(22);
        return ptr::null_mut();
    }
    let year = i32::from(st.year);
    let month = i32::from(st.month) - 1;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let yearday = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][month as usize]
        + i32::from(st.day)
        - 1
        + i32::from(leap && month >= 2);
    unsafe {
        TIME = Tm {
            second: st.second.into(),
            minute: st.minute.into(),
            hour: st.hour.into(),
            day: st.day.into(),
            month,
            year: year - 1900,
            weekday: st.day_of_week.into(),
            yearday,
            dst: 0,
        }
    }
    &raw mut TIME
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _gmtime64(input: *const i64) -> *mut Tm {
    unsafe { split(input, false) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _localtime64(input: *const i64) -> *mut Tm {
    unsafe { split(input, true) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn asctime(p: *const Tm) -> *mut u8 {
    let Some(t) = (unsafe { p.as_ref() }) else {
        errno(22);
        return ptr::null_mut();
    };
    if !(0..7).contains(&t.weekday)
        || !(0..12).contains(&t.month)
        || !(1..=31).contains(&t.day)
        || !(0..24).contains(&t.hour)
        || !(0..60).contains(&t.minute)
        || !(0..=60).contains(&t.second)
        || !(0..=8099).contains(&t.year)
    {
        errno(22);
        return ptr::null_mut();
    }
    let mut line = *b"Sun Jan  1 00:00:00 1970\n\0";
    let w = t.weekday as usize * 3;
    let m = t.month as usize * 3;
    line[..3].copy_from_slice(&b"SunMonTueWedThuFriSat"[w..w + 3]);
    line[4..7].copy_from_slice(&b"JanFebMarAprMayJunJulAugSepOctNovDec"[m..m + 3]);
    let y = t.year + 1900;
    for (i, v) in [
        (8, t.day),
        (11, t.hour),
        (14, t.minute),
        (17, t.second),
        (20, y / 100),
        (22, y % 100),
    ] {
        line[i] = 48 + (v / 10) as u8;
        line[i + 1] = 48 + (v % 10) as u8;
    }
    unsafe { TEXT = line }
    (&raw mut TEXT).cast()
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ctime64(input: *const i64) -> *mut u8 {
    unsafe { asctime(_localtime64(input)) }
}
