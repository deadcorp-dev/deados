//! Ordinary PE DLL for module-name-services on Windows and DeadOS. DllMain
//! records each notification so the probe can observe attach and detach.
#![no_std]

use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

static ATTACHES: AtomicU32 = AtomicU32::new(0);
static LAST: AtomicU32 = AtomicU32::new(0);
static DETACH: AtomicPtr<u32> = AtomicPtr::new(core::ptr::null_mut());

/// Attach count, then the last reason, then whether its lpReserved was NULL.
#[unsafe(no_mangle)]
pub extern "system" fn State() -> u32 {
    ATTACHES.load(Ordering::Relaxed) | LAST.load(Ordering::Relaxed) << 8
}

#[unsafe(no_mangle)]
pub extern "system" fn Value() -> u32 {
    0x5151
}

/// DLL_PROCESS_DETACH stores 0xD0, plus 1 if lpReserved was NULL, here.
#[unsafe(no_mangle)]
pub extern "system" fn SetDetachSlot(slot: *mut u32) {
    DETACH.store(slot, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, reserved: usize) -> i32 {
    let null = u32::from(reserved == 0);
    LAST.store(reason | null << 8, Ordering::Relaxed);
    match reason {
        1 => {
            ATTACHES.fetch_add(1, Ordering::Relaxed);
        }
        0 => {
            let slot = DETACH.load(Ordering::Relaxed);
            if !slot.is_null() {
                unsafe { slot.write_volatile(0xd0 | null) };
            }
        }
        _ => {}
    }
    1
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
