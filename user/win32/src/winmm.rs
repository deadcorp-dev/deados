//! Multimedia timer requests are scoped to this process. DeadOS deadlines
//! are already expressed in whole milliseconds, including for a 1 ms request.
mod common;
mod legacy;
mod midi;
mod wave;
use core::sync::atomic::{AtomicU32, Ordering};

const TIMERR_NOCANDO: u32 = 97;
static PERIODS: [AtomicU32; 15] = [const { AtomicU32::new(0) }; 15];

fn period(ms: u32, begin: bool) -> u32 {
    if ms == 0 {
        return TIMERR_NOCANDO;
    }
    // Build 26100 does not require balancing requests at 16 ms and above.
    let Some(count) = PERIODS.get(ms as usize - 1) else {
        return 0;
    };
    match count.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        if begin {
            n.checked_add(1)
        } else {
            n.checked_sub(1)
        }
    }) {
        Ok(_) => 0,
        Err(_) => TIMERR_NOCANDO,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn timeBeginPeriod(ms: u32) -> u32 {
    period(ms, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn timeEndPeriod(ms: u32) -> u32 {
    period(ms, false)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn timeGetTime() -> u32 {
    unsafe { crate::GetTickCount() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn timeGetDevCaps(
    caps: *mut deados_bindings::TimeCaps,
    size: u32,
) -> u32 {
    use deados_bindings::TimeCaps;
    if caps.is_null() || size < size_of::<TimeCaps>() as u32 {
        return TIMERR_NOCANDO;
    }
    // Observed range on NT 10 build 26100.
    unsafe {
        caps.write(TimeCaps {
            minimum: 1,
            maximum: 1_000_000,
        })
    };
    0
}
