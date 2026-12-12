//! Random generation declarations from bcrypt.h.
use crate::Handle;

pub const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
pub const BCRYPT_RNG_ALG_HANDLE: Handle = 0x81usize as Handle;

#[cfg_attr(
    target_arch = "x86",
    link(name = "bcrypt", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "bcrypt", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn BCryptGenRandom(algorithm: Handle, buffer: *mut u8, size: u32, flags: u32) -> i32;
}
