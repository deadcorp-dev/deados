//! Run the same character type checks on Windows and DeadOS.
//!
//! The digests are FNV-1a hashes of results recorded from Windows 11 24H2
//! build 26100; crates/nls checks its table against the same Unicode digest.
//! Only locales DeadOS installs are expected to succeed.
#![no_std]
#![no_main]

use core::{ffi::c_void, ptr::null, ptr::null_mut};
use deados_bindings::*;

#[cfg(target_arch = "x86")]
core::arch::global_asm!(include_str!("../win32/src/stack32.S"));
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("../win32/src/stack.S"));

const SENTINEL: u32 = 0x711;
const FILL: u16 = 0x7777;
const INVALID_PARAMETER: u32 = 87;
const INVALID_FLAGS: u32 = 1004;

/// Every unit under `CT_CTYPE1`, `CT_CTYPE2` and `CT_CTYPE3`, in that order.
const ALL_TYPES: u64 = 0x71685b3b56da8bb1;
/// Bytes 1 to 255 through `GetStringTypeA` for en-US, each type in order.
const ANSI_TYPES: u64 = 0x955305d5989bdf74;

const TYPES: [u32; 3] = [1, 2, 4];
const INSTALLED: [u32; 8] = [0, 0x9, 0x400, 0x409, 0x800, 0xc00, 0x1000, 0x7f];

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }
    fn units(&mut self, values: &[u16]) {
        for value in values {
            for byte in value.to_le_bytes() {
                self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Api {
    W,
    ExW(u32),
    A(u32),
    ExA(u32),
}

/// Calls the entry point with the last error preset; returns the result and
/// the last error afterwards.
fn call(api: Api, info_type: u32, text: *const c_void, count: i32, types: *mut u16) -> (i32, u32) {
    unsafe {
        SetLastError(SENTINEL);
        let result = match api {
            Api::W => GetStringTypeW(info_type, text.cast(), count, types),
            Api::ExW(locale) => GetStringTypeExW(locale, info_type, text.cast(), count, types),
            Api::A(locale) => GetStringTypeA(locale, info_type, text.cast(), count, types),
            Api::ExA(locale) => GetStringTypeExA(locale, info_type, text.cast(), count, types),
        };
        (result, GetLastError())
    }
}

fn digests() {
    let mut units = [0u16; 4096];
    let mut types = [0u16; 4096];
    for api in [Api::W, Api::ExW(0x409)] {
        let mut hash = Fnv::new();
        for info_type in TYPES {
            for chunk in 0..16u32 {
                for (index, unit) in units.iter_mut().enumerate() {
                    *unit = (chunk * 4096 + index as u32) as u16;
                }
                let result = call(
                    api,
                    info_type,
                    units.as_ptr().cast(),
                    4096,
                    types.as_mut_ptr(),
                );
                require(result == (1, SENTINEL), 100);
                hash.units(&types);
            }
        }
        require(hash.0 == ALL_TYPES, 101);
    }
    let mut bytes = [0u8; 255];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = index as u8 + 1;
    }
    for locale in INSTALLED {
        for api in [Api::A(locale), Api::ExA(locale)] {
            let mut hash = Fnv::new();
            for info_type in TYPES {
                let result = call(
                    api,
                    info_type,
                    bytes.as_ptr().cast(),
                    255,
                    types.as_mut_ptr(),
                );
                require(result == (1, SENTINEL), 102);
                hash.units(&types[..255]);
            }
            require(hash.0 == ANSI_TYPES, 103);
        }
    }
}

fn parameters() {
    let wide = [0x41u16, 0x62, 0x31, 0];
    let ansi = *b"Ab1\0";
    let apis = [Api::W, Api::ExW(0x409), Api::A(0x409), Api::ExA(0x409)];
    for (case, api) in apis.into_iter().enumerate() {
        let base = 200 + 20 * case as u32;
        let text: *const c_void = match api {
            Api::W | Api::ExW(_) => wide.as_ptr().cast(),
            _ => ansi.as_ptr().cast(),
        };
        let mut types = [FILL; 8];
        let out = types.as_mut_ptr();
        for info_type in [0, 3, 5, 6, 7, 8, 0x10, 0x100, 0x8000_0000] {
            require(
                call(api, info_type, text, 3, out) == (0, INVALID_FLAGS),
                base,
            );
        }
        let invalid = (0, INVALID_PARAMETER);
        require(call(api, 1, text, 0, out) == invalid, base + 1);
        require(call(api, 1, null(), 3, out) == invalid, base + 2);
        require(call(api, 1, null(), 0, out) == invalid, base + 3);
        require(call(api, 1, text, 3, null_mut()) == invalid, base + 4);
        require(call(api, 3, text, 0, out) == invalid, base + 5);
        require(call(api, 3, text, 3, null_mut()) == invalid, base + 6);
        require(types == [FILL; 8], base + 7);
        // Identical source and output buffers.
        let mut same = [0x41u16, 0x62, 0x31, 0];
        let pointer = same.as_mut_ptr();
        require(
            call(api, 1, pointer.cast(), 3, pointer) == invalid,
            base + 8,
        );
        require(same == [0x41, 0x62, 0x31, 0], base + 9);
        let result = call(api, 1, text, 3, out);
        require(
            result == (1, SENTINEL) && types[..4] == [0x381, 0x382, 0x284, FILL],
            base + 10,
        );
        for count in [-1, -2, -100, i32::MIN] {
            let mut types = [FILL; 8];
            let result = call(api, 1, text, count, types.as_mut_ptr());
            require(result == (1, SENTINEL), base + 11);
            require(types[..5] == [0x381, 0x382, 0x284, 0x220, FILL], base + 12);
        }
    }
    // Locale identifiers.
    let text: *const c_void = wide.as_ptr().cast();
    let mut types = [FILL; 8];
    for locale in INSTALLED {
        for api in [Api::ExW(locale), Api::A(locale), Api::ExA(locale)] {
            let text = match api {
                Api::ExW(_) => text,
                _ => ansi.as_ptr().cast(),
            };
            require(
                call(api, 1, text, 3, types.as_mut_ptr()) == (1, SENTINEL),
                290,
            );
        }
    }
    for locale in [0x1234, u32::MAX, 0x1400, 0x10409, 0x20409] {
        for api in [Api::ExW(locale), Api::A(locale), Api::ExA(locale)] {
            let text = match api {
                Api::ExW(_) => text,
                _ => ansi.as_ptr().cast(),
            };
            let invalid = (0, INVALID_PARAMETER);
            require(call(api, 1, text, 3, types.as_mut_ptr()) == invalid, 291);
            require(call(api, 3, text, 3, types.as_mut_ptr()) == invalid, 292);
        }
    }
    // An ANSI string may hold NULs; a NUL alone is a control character.
    for api in [Api::A(0x409), Api::ExA(0x409)] {
        let mut types = [FILL; 4];
        let result = call(api, 1, b"A\0B".as_ptr().cast(), 3, types.as_mut_ptr());
        require(
            result == (1, SENTINEL) && types == [0x381, 0x220, 0x381, FILL],
            293,
        );
        let mut types = [FILL; 2];
        let result = call(api, 1, b"\0".as_ptr().cast(), -1, types.as_mut_ptr());
        require(result == (1, SENTINEL) && types == [0x220, FILL], 294);
    }
}

/// Each unit is classified on its own, surrogates included.
fn surrogates() {
    let cases: [(&[u16], [&[u16]; 3]); 4] = [
        (
            &[0x41, 0xd800, 0x41],
            [&[0x381, 0x200, 0x381], &[1, 1, 1], &[0x8040, 0x800, 0x8040]],
        ),
        (
            &[0x41, 0xdc00, 0x41],
            [
                &[0x381, 0x200, 0x381],
                &[1, 1, 1],
                &[0x8040, 0x1000, 0x8040],
            ],
        ),
        (
            &[0xdc00, 0xd800],
            [&[0x200, 0x200], &[1, 1], &[0x1000, 0x800]],
        ),
        (
            &[0xd83d, 0xde00],
            [&[0x200, 0x200], &[1, 1], &[0x800, 0x1000]],
        ),
    ];
    for (input, expected) in cases {
        for (info_type, expected) in TYPES.into_iter().zip(expected) {
            let mut types = [FILL; 4];
            let result = call(
                Api::W,
                info_type,
                input.as_ptr().cast(),
                input.len() as i32,
                types.as_mut_ptr(),
            );
            require(
                result == (1, SENTINEL) && types[..input.len()] == *expected,
                300,
            );
        }
    }
}

#[repr(C, align(16))]
struct Memory([u8; 40]);

/// Windows results for overlapping buffers: the Unicode entry points read
/// each unit after writing the previous result; the ANSI entry points
/// convert the whole string first. The dumps start at the lower buffer.
fn overlap() {
    let wide: [(isize, [u8; 12]); 4] = [
        (2, [0x41, 0, 0x81, 3, 0, 0, 0x20, 2, 1, 3, 0x79, 0]),
        (4, [0x41, 0, 0x62, 0, 0x81, 3, 0x82, 3, 0, 0, 0, 0]),
        (-2, [0x81, 3, 0x82, 3, 0x84, 2, 0x48, 2, 0x20, 0, 0x78, 0]),
        (1, [0x41, 0x81, 3, 0x20, 2, 0x20, 2, 0x20, 2, 0, 0x79, 0]),
    ];
    for (index, (offset, dump)) in wide.into_iter().enumerate() {
        for api in [Api::W, Api::ExW(0x409)] {
            let mut memory = Memory([0; 40]);
            for (at, unit) in [0x41u16, 0x62, 0x31, 0x20, 0x78, 0x79]
                .into_iter()
                .enumerate()
            {
                memory.0[8 + 2 * at..10 + 2 * at].copy_from_slice(&unit.to_le_bytes());
            }
            let base = memory.0.as_mut_ptr();
            let target = unsafe { base.offset(8 + offset) };
            let result = call(api, 1, unsafe { base.add(8) }.cast(), 4, target.cast());
            require(result == (1, SENTINEL), 400 + index as u32);
            let start = (8 + offset.min(0)) as usize;
            require(memory.0[start..start + 12] == dump, 410 + index as u32);
        }
    }
    let ansi: [(isize, [u8; 12]); 3] = [
        (1, [0x41, 0x81, 3, 0x82, 3, 0x84, 2, 0x48, 2, 0, 0, 0]),
        (2, [0x41, 0x62, 0x81, 3, 0x82, 3, 0x84, 2, 0x48, 2, 0, 0]),
        (-2, [0x81, 3, 0x82, 3, 0x84, 2, 0x48, 2, 0x7a, 0, 0, 0]),
    ];
    for (index, (offset, dump)) in ansi.into_iter().enumerate() {
        for api in [Api::A(0x409), Api::ExA(0x409)] {
            let mut memory = Memory([0; 40]);
            memory.0[8..16].copy_from_slice(b"Ab1 xyz\0");
            let base = memory.0.as_mut_ptr();
            let target = unsafe { base.offset(8 + offset) };
            let result = call(api, 1, unsafe { base.add(8) }.cast(), 4, target.cast());
            require(result == (1, SENTINEL), 420 + index as u32);
            let start = (8 + offset.min(0)) as usize;
            require(memory.0[start..start + 12] == dump, 430 + index as u32);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn start() -> ! {
    parameters();
    surrogates();
    overlap();
    digests();
    unsafe { ExitProcess(0) }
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
