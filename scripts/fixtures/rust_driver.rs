//! Development build of the Intel 6300 beacon receiver. The kernel
//! continues to own the PCI device, firmware, interrupts and DMA rings.
#![no_std]
#![no_main]
mod beacon;
#[cfg(wlan_probe)]
mod rust_discovery;
mod rust_driver_abi;
#[cfg(wlan_probe)]
#[path = "../crates/protection/src/wpa2/wire.rs"]
mod wire;
#[cfg(wlan_probe)]
mod wlan_abi;
use core::sync::atomic::{AtomicBool, Ordering};
use rust_driver_abi::*;

static ACTIVE: AtomicBool = AtomicBool::new(false);
const GENERATION: u32 = if cfg!(replacement) { 2 } else { 1 };

#[inline(never)]
fn timing_check(seed: u8) -> bool {
    // Synthetic beacon body with a TSF above 32 bits and one TIM.
    let mut mpdu = [0; 46];
    mpdu[0] = 42;
    mpdu[28..36].copy_from_slice(&(0x1000193e8u64 + u64::from(seed)).to_le_bytes());
    mpdu[36] = 100;
    mpdu[40..].copy_from_slice(&[5, 4, 1, 2, 0, 0]);
    let Some(timing) = beacon::beacon_timing(&mpdu) else {
        return false;
    };
    mpdu[42] = 2;
    timing[..8] == mpdu[28..36]
        && timing[8..12] == [100, 0, 0, 0]
        && timing[12..16] == (97304 - u32::from(seed)).to_le_bytes()
        && timing[16..] == [1, 0, 2, 0]
        && beacon::beacon_timing(&mpdu).is_none()
}

#[cfg(wlan_probe)]
#[inline(never)]
fn eapol_check(seed: u8) -> bool {
    // Synthetic headers only. MIC verification and key handling stay in
    // the supplicant. No packet supplied by the radio enters this check.
    let mut packet = [0u8; wire::FIXED + 56];
    packet[..9].copy_from_slice(&[2, 3, 0, 95, 2, 0, 138, 0, 16]);
    packet[16] = seed;
    packet[17..49].fill(51);
    let mut out = [0; wire::REPLY];
    let Some(first) = wire::parse(&packet[..wire::FIXED]) else {
        return false;
    };
    if first.nonce != &[51; 32]
        || first.reply(&[85; 32], &mut out) != 121
        || out[5..7] != [1, 10]
        || out[16] != seed
        || out[17..49] != [85; 32]
        || out[99..] != wire::RSN
    {
        return false;
    }
    packet[3] = 151;
    packet[5..7].copy_from_slice(&[19, 202]);
    packet[16] = seed.wrapping_add(1);
    packet[98] = 56;
    if wire::parse(&packet[..packet.len() - 1]).is_some() {
        return false;
    }
    let Some(third) = wire::parse(&packet) else {
        return false;
    };
    third.rsc == &[0; 8]
        && third.mic == &[0; 16]
        && third.reply(&[85; 32], &mut out) == 99
        && out[5..7] == [3, 10]
        && out[16] == seed.wrapping_add(1)
        && out[17..].iter().all(|&b| b == 0)
}

/// # Safety
/// Caller passes an exclusive, aligned Request for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DriverDispatch(op: u32, packet: *mut Request) -> u32 {
    if packet.is_null() || unsafe { packet.cast::<u32>().read() } != size_of::<Request>() as u32 {
        return 87;
    }
    let request = unsafe { &mut *packet };
    if request.version != VERSION {
        return 1306;
    }
    request.generation = GENERATION;
    match op {
        START if !timing_check(request.size as u8) => 13,
        #[cfg(wlan_probe)]
        START if !eapol_check((request.size ^ request.generation) as u8) => 13,
        START if !ACTIVE.swap(true, Ordering::AcqRel) => 0,
        STOP if ACTIVE.swap(false, Ordering::AcqRel) => 0,
        RECEIVE if ACTIVE.load(Ordering::Acquire) => {
            request.used = 0;
            let Some(frame) = request.packet.get(..request.length as usize) else {
                return 87;
            };
            let Some(name) = beacon::beacon(frame) else {
                return 13;
            };
            for (dst, src) in request.ssid.iter_mut().zip(name) {
                *dst = *src;
            }
            request.used = name.len() as u32;
            0
        }
        _ => 21,
    }
}
const _: Dispatch = DriverDispatch;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { core::arch::asm!("ud2", options(noreturn)) }
}
