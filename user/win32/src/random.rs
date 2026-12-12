//! Hardware random source shared by RPC and CryptoAPI.
#[cfg(target_arch = "x86")]
use core::arch::x86::{__cpuid, _rdrand32_step};
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::{__cpuid, _rdrand32_step};

pub(crate) fn fill(bytes: &mut [u8]) -> bool {
    // Both PE machines execute on the AMD64 profile. An advertised RDRAND
    // supplies private random bits on hardware or through the VM CPU model.
    // A missing feature or exhausted retries reports failure.
    if __cpuid(1).ecx & (1 << 30) == 0 {
        return false;
    }
    for word in bytes.chunks_mut(4) {
        let mut value = 0u32;
        if !(0..10).any(|_| unsafe { _rdrand32_step(&mut value) } == 1) {
            return false;
        }
        word.copy_from_slice(&value.to_le_bytes()[..word.len()]);
    }
    true
}
