//! Shared hardware random source with an opt-in private lab fallback.
#[cfg(target_arch = "x86")]
use core::arch::x86::{__cpuid, _rdrand32_step};
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::{__cpuid, _rdrand32_step};

pub(crate) fn fill(bytes: &mut [u8]) -> bool {
    // Both PE machines execute on the AMD64 profile. An advertised RDRAND
    // supplies private random bits on hardware or through the VM CPU model.
    // Exhausted hardware retries report failure.
    if __cpuid(1).ecx & (1 << 30) == 0 {
        // A private development guest can have a provisioned, boot-only
        // generator. The kernel refuses this service on normal images.
        return bytes.chunks_mut(32).all(|part| unsafe {
            crate::arch::service(
                deados_abi::LAB_SERVICE,
                &[
                    deados_abi::LAB_RANDOM,
                    0,
                    part.as_mut_ptr() as u64,
                    part.len() as u64,
                ],
            ) == part.len() as u64
        });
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

// Copy only initialized bytes to the caller. A raw output buffer can be
// uninitialized, so do not construct a Rust slice over it.
pub(crate) unsafe fn generate(bytes: *mut u8, size: u32) -> bool {
    unsafe { generate_bytes(bytes, size as usize) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ProcessPrng(bytes: *mut u8, size: usize) -> i32 {
    // Do not claim success if the guest CPU lacks a random source.
    if size != 0 && (bytes.is_null() || size > isize::MAX as usize) {
        return 0;
    }
    i32::from(unsafe { generate_bytes(bytes, size) })
}

unsafe fn generate_bytes(bytes: *mut u8, size: usize) -> bool {
    let mut block = [0u8; 256];
    let mut offset = 0;
    while offset < size {
        let count = block.len().min(size - offset);
        if !fill(&mut block[..count]) {
            return false;
        }
        unsafe { core::ptr::copy_nonoverlapping(block.as_ptr(), bytes.add(offset), count) }
        offset += count;
    }
    true
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BCryptGenRandom(
    algorithm: deados_bindings::Handle,
    buffer: *mut u8,
    size: u32,
    flags: u32,
) -> i32 {
    use deados_bindings::bcrypt::{BCRYPT_RNG_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    // Windows 11 build 26100 checks the handle before the destination.
    // The legacy entropy-in-buffer flag is ignored on NT 10.
    if flags & BCRYPT_USE_SYSTEM_PREFERRED_RNG == 0 && algorithm != BCRYPT_RNG_ALG_HANDLE {
        return 0xc0000008u32 as i32;
    }
    if buffer.is_null()
        || flags & !3 != 0
        || flags & BCRYPT_USE_SYSTEM_PREFERRED_RNG != 0 && !algorithm.is_null()
    {
        return 0xc000000du32 as i32;
    }
    if unsafe { generate(buffer, size) } {
        0
    } else {
        0xc0000001u32 as i32
    }
}

// RtlGenRandom is exported by ADVAPI32 under its SDK link name.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SystemFunction036(bytes: *mut u8, len: u32) -> u8 {
    u8::from(unsafe { generate(bytes, len) })
}
