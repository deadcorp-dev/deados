//! Reloadable user-mode visibility pass for the development tile format.
//! Return a bit for each face winning at least one sample, in input order.
#![cfg_attr(not(test), no_std, no_main)]

#[cfg(not(test))]
use core::ffi::c_void;

type Face = [u16; 8];
const INVALID: u32 = u32::MAX;

// The guest compiles the two files side by side in src/gen6.
#[cfg_attr(not(gen6_worker), path = "../../user/triangle/src/visibility.rs")]
mod visibility;

/// # Safety
/// The worker supplies count initialized, aligned records for this call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Gen6VisibleV1(tile: u32, count: u32, input: *const Face) -> u32 {
    if tile >= 4 || !(1..=20).contains(&count) || input.is_null() || !input.is_aligned() {
        return INVALID;
    }
    // SAFETY: the caller owns this fixed-size array until the function returns.
    let faces = unsafe { core::slice::from_raw_parts(input, count as usize) };
    visibility::mask(tile, faces).unwrap_or(INVALID)
}

// This freestanding DLL has no CRT. LLVM uses memset for the coverage rows.
#[cfg(not(test))]
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(dst: *mut c_void, value: i32, len: usize) -> *mut c_void {
    for i in 0..len {
        // SAFETY: the caller provides len writable bytes. Volatile stores
        // prevent the compiler from lowering this loop to memset again.
        unsafe { dst.cast::<u8>().add(i).write_volatile(value as u8) }
    }
    dst
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // No unwinding across the private DLL boundary.
    unsafe { core::arch::asm!("ud2", options(noreturn)) }
}
