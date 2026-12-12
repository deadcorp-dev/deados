//! CNG preferred RNG and CryptoAPI verification-only contexts.
//! Use " n" only in a guest without RDRAND to check failure propagation.
#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::{ExitProcess, GetCommandLineW, advapi32::*, bcrypt::*};

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut arg = GetCommandLineW();
        while arg.read_volatile() != 0 {
            arg = arg.add(1);
        }
        let absent = arg.sub(1).read() == 110;
        let mut a = [0x5au8; 259];
        let mut b = a;
        let p = a.as_mut_ptr().add(1);
        let q = b.as_mut_ptr().add(1);
        let preferred = BCRYPT_USE_SYSTEM_PREFERRED_RNG;
        let rng = BCRYPT_RNG_ALG_HANDLE;
        let invalid = 0xc000000du32 as i32;
        require(BCryptGenRandom(null_mut(), p, 1, 0) as u32 == 0xc0000008, 1);
        require(
            BCryptGenRandom(null_mut(), null_mut(), 0, preferred) == invalid,
            2,
        );
        require(BCryptGenRandom(null_mut(), p, 1, 6) == invalid, 3);
        require(BCryptGenRandom(rng, p, 1, preferred) == invalid, 4);
        require(
            BCryptGenRandom(null_mut(), p, 0, preferred) == 0 && a == b,
            5,
        );
        let mut provider = 0;
        require(
            CryptAcquireContextW(&mut provider, null(), null(), 1, 0xf0000000) != 0,
            6,
        );
        if absent {
            require(
                BCryptGenRandom(null_mut(), p, 257, preferred) < 0 && a == b,
                7,
            );
            require(CryptGenRandom(provider, 257, p) == 0 && a == b, 8);
        } else {
            require(
                BCryptGenRandom(null_mut(), p, 257, preferred) == 0 && a != b,
                9,
            );
            require(BCryptGenRandom(rng, q, 257, 0) == 0 && a != b, 10);
            require(
                a[0] == 0x5a && b[0] == 0x5a && a[258] == 0x5a && b[258] == 0x5a,
                11,
            );
            let before = a;
            require(
                BCryptGenRandom(null_mut(), p, 257, preferred | 1) == 0 && a != before,
                12,
            );
            let before = b;
            require(CryptGenRandom(provider, 257, q) != 0 && b != before, 13);
        }
        require(CryptReleaseContext(provider, 0) != 0, 14);
        require(
            CryptAcquireContextA(&mut provider, null(), null(), 24, 0xf0000000) != 0,
            15,
        );
        require(CryptReleaseContext(provider, 0) != 0, 16);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
