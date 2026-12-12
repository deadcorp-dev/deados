//! Run the same code page conversion checks on Windows and DeadOS.
//!
//! The digests are FNV-1a hashes of result streams recorded from Windows 11
//! 24H2 build 26100; crates/nls checks its conversions against the same
//! values. Only code pages DeadOS installs are compared: ANSI 1252, OEM 437
//! and UTF-8, plus identifiers that Windows also rejects.
#![no_std]
#![no_main]

use core::{ffi::c_void, ptr::null, ptr::null_mut};
use deados_bindings::*;

#[cfg(target_arch = "x86")]
core::arch::global_asm!(include_str!("../win32/src/stack32.S"));
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("../win32/src/stack.S"));

const SENTINEL: u32 = 0x711;
const UNWRITTEN: i32 = 0x55;
const INVALID_PARAMETER: u32 = 87;
const INSUFFICIENT_BUFFER: u32 = 122;
const INVALID_FLAGS: u32 = 1004;
const NO_UNICODE_TRANSLATION: u32 = 1113;

const SINGLE_DECODE: u64 = 0xc134392a57fcfd58;
const SINGLE_ENCODE: u64 = 0x2b44571bc3cdf045;
const UTF8_DECODE: u64 = 0x4d680f6f005ac816;
const COMPOSITE: u64 = 0xef8b92130a7a746a;
const DISCARD_AFTER_A: u64 = 0xac57b665f8696f7c;

fn require(value: bool, code: u32) {
    if !value {
        unsafe { ExitProcess(code) }
    }
}

fn error() -> u32 {
    unsafe { GetLastError() }
}

/// A conversion result: the count, or 0 with the last error.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Outcome {
    count: i32,
    error: u32,
    used: i32,
}

fn mb_raw(
    page: u32,
    flags: u32,
    source: *const u8,
    bytes: i32,
    target: *mut u16,
    units: i32,
) -> Outcome {
    unsafe { SetLastError(SENTINEL) };
    let count = unsafe { MultiByteToWideChar(page, flags, source, bytes, target, units) };
    Outcome {
        count,
        error: error(),
        used: UNWRITTEN,
    }
}

fn wc_raw(
    page: u32,
    flags: u32,
    source: *const u16,
    units: i32,
    target: *mut u8,
    bytes: i32,
    default: *const u8,
    track: bool,
) -> Outcome {
    let mut used = UNWRITTEN;
    unsafe { SetLastError(SENTINEL) };
    let used_pointer = if track { &raw mut used } else { null_mut() };
    let count = unsafe {
        WideCharToMultiByte(
            page,
            flags,
            source,
            units,
            target,
            bytes,
            default,
            used_pointer,
        )
    };
    Outcome {
        count,
        error: error(),
        used,
    }
}

fn mb(page: u32, flags: u32, input: &[u8], output: &mut [u16]) -> Outcome {
    let target = if output.is_empty() {
        null_mut()
    } else {
        output.as_mut_ptr()
    };
    mb_raw(
        page,
        flags,
        input.as_ptr(),
        input.len() as i32,
        target,
        output.len() as i32,
    )
}

fn wc(page: u32, flags: u32, input: &[u16], output: &mut [u8], default: *const u8) -> Outcome {
    let target = if output.is_empty() {
        null_mut()
    } else {
        output.as_mut_ptr()
    };
    wc_raw(
        page,
        flags,
        input.as_ptr(),
        input.len() as i32,
        target,
        output.len() as i32,
        default,
        true,
    )
}

/// The count and last error; a success must leave the last error unchanged.
fn result(outcome: Outcome) -> (i32, u32) {
    (outcome.count, outcome.error)
}

struct Fnv(u64);

impl Fnv {
    fn bytes(&mut self, data: &[u8]) {
        for &byte in data {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }
    fn wide(&mut self, outcome: Outcome, output: &[u16]) {
        if outcome.count > 0 {
            self.u32(outcome.count as u32);
            for unit in &output[..outcome.count as usize] {
                self.bytes(&unit.to_le_bytes());
            }
        } else {
            self.u32(u32::MAX);
            self.u32(outcome.error);
        }
    }
    fn narrow(&mut self, outcome: Outcome, output: &[u8]) {
        // A conversion can produce nothing without failing.
        if outcome.count > 0 || outcome.error == SENTINEL {
            self.u32(outcome.count as u32);
            self.bytes(&output[..outcome.count as usize]);
        } else {
            self.u32(u32::MAX);
            self.u32(outcome.error);
        }
        self.bytes(&[outcome.used as u8]);
    }
}

fn fnv() -> Fnv {
    Fnv(0xcbf29ce484222325)
}

fn digests() {
    let mut hash = fnv();
    let mut wide = [0u16; 64];
    for flag_sets in [[0, 2, 4, 8, 6], [3, 5, 9, 0xa, 0xe]] {
        for page in [1252, 437] {
            for flags in flag_sets {
                for byte in 0..=255u8 {
                    let outcome = mb(page, flags, &[byte], &mut wide);
                    hash.wide(outcome, &wide);
                }
            }
        }
    }
    require(hash.0 == SINGLE_DECODE, 101);

    let mut hash = fnv();
    let mut narrow = [0u8; 64];
    for page in [1252, 437] {
        for flags in [0, 0x400] {
            for unit in 0..=u16::MAX {
                let outcome = wc(page, flags, &[unit], &mut narrow, null());
                hash.narrow(outcome, &narrow);
            }
        }
    }
    require(hash.0 == SINGLE_ENCODE, 102);

    let mut hash = fnv();
    utf8_corpus(&mut |sequence| {
        for flags in [0, 8] {
            let outcome = mb(65001, flags, sequence, &mut wide);
            hash.wide(outcome, &wide);
        }
    });
    require(hash.0 == UTF8_DECODE, 103);

    let mut hash = fnv();
    for page in [1252, 437] {
        for flags in composite_flags() {
            cluster_corpus(&mut |sequence| {
                let outcome = wc(page, flags, sequence, &mut narrow, null());
                hash.narrow(outcome, &narrow);
            });
        }
    }
    require(hash.0 == COMPOSITE, 104);

    let mut hash = fnv();
    for unit in 0..=u16::MAX {
        let outcome = wc(1252, 0x210, &[0x61, unit], &mut narrow, null());
        require(outcome.count > 0, 106);
        hash.u32(outcome.count as u32);
        hash.bytes(&narrow[..outcome.count as usize]);
    }
    require(hash.0 == DISCARD_AFTER_A, 105);
}

fn composite_flags() -> [u32; 18] {
    let mut flags = [0; 18];
    flags[1] = 0x400;
    let mut index = 2;
    for strict in [0, 0x400] {
        for options in [0, 0x10, 0x20, 0x40, 0x30, 0x50, 0x60, 0x70] {
            flags[index] = 0x200 | strict | options;
            index += 1;
        }
    }
    flags
}

fn utf8_corpus(visit: &mut impl FnMut(&[u8])) {
    for a in 0x80..=0xffu8 {
        visit(&[a]);
        visit(&[a, 0x41]);
        for b in 0..=0xffu8 {
            visit(&[a, b, 0x41]);
        }
    }
    for a in 0xe0..0xf0u8 {
        for b in [0x7f, 0x80, 0x9f, 0xa0, 0xbf, 0xc0] {
            for c in [0x7f, 0x80, 0xbf, 0xc0] {
                visit(&[a, b, c, 0x41]);
                visit(&[a, b]);
            }
        }
    }
    for a in 0xf0..=0xffu8 {
        for b in [0x7f, 0x80, 0x8f, 0x90, 0xbf, 0xc0] {
            for c in [0x80, 0xc0] {
                for d in [0x80, 0xc0] {
                    visit(&[a, b, c, d, 0x41]);
                    visit(&[a, b, c]);
                }
            }
        }
    }
    let extra: [&[u8]; 10] = [
        &[0xed, 0xa0, 0x80],
        &[0xed, 0xbf, 0xbf],
        &[0xef, 0xbf, 0xbe],
        &[0xef, 0xbf, 0xbf],
        &[0xf4, 0x8f, 0xbf, 0xbf],
        &[0xf4, 0x90, 0x80, 0x80],
        &[0xc0, 0x80],
        &[0xc1, 0xbf],
        &[0xe0, 0x80, 0x80],
        &[0xf0, 0x80, 0x80, 0x80],
    ];
    for sequence in extra {
        visit(sequence);
    }
}

fn cluster_corpus(visit: &mut impl FnMut(&[u16])) {
    let alphabet = [
        0x61, 0x41, 0xe9, 0x3b1, 0x20, 0x0, 0x300, 0x301, 0x308, 0x304, 0x323, 0x30b, 0x5b0,
        0xd800, 0xdc00, 0x200d, 0xc5,
    ];
    for length in 1..=3 {
        product(&alphabet, length, visit);
    }
    product(
        &[0x61, 0x300, 0x308, 0x30b, 0x304, 0xd83d, 0xde00],
        4,
        visit,
    );
    let extra: [&[u16]; 5] = [
        &[0xd83d, 0xde00],
        &[0x61, 0xd83d, 0xde00],
        &[0xd83d, 0xde00, 0x301],
        &[0xd83d],
        &[0xde00, 0x301],
    ];
    for sequence in extra {
        visit(sequence);
    }
}

/// Every sequence of `length` units from `alphabet`, last position fastest.
fn product(alphabet: &[u16], length: usize, visit: &mut impl FnMut(&[u16])) {
    let mut index = [0usize; 4];
    let mut units = [0u16; 4];
    loop {
        for position in 0..length {
            units[position] = alphabet[index[position]];
        }
        visit(&units[..length]);
        let mut position = length;
        loop {
            if position == 0 {
                return;
            }
            position -= 1;
            index[position] += 1;
            if index[position] < alphabet.len() {
                break;
            }
            index[position] = 0;
        }
    }
}

fn parameters() {
    let source = *b"abc\0";
    let wide_source = [0x61u16, 0x62, 0x63, 0];
    let mut wide = [0u16; 16];
    let mut narrow = [0u8; 16];
    let w = wide.as_mut_ptr();
    let n = narrow.as_mut_ptr();
    let s = source.as_ptr();
    let ws = wide_source.as_ptr();
    let invalid = (0, INVALID_PARAMETER);
    require(result(mb_raw(1252, 0, s, 0, w, 16)) == invalid, 201);
    require(result(mb_raw(1252, 0, null(), 3, w, 16)) == invalid, 202);
    require(result(mb_raw(1252, 0, null(), 0, w, 16)) == invalid, 203);
    require(result(mb_raw(1252, 0, s, 3, w, -1)) == invalid, 204);
    require(result(mb_raw(1252, 0, s, 3, null_mut(), 5)) == invalid, 205);
    require(
        result(mb_raw(1252, 0, s, 3, s.cast_mut().cast(), 3)) == invalid,
        206,
    );
    require(result(mb_raw(99999, 0x10, s, 3, w, 16)) == invalid, 207);
    require(result(mb_raw(1252, 0x10, s, 0, w, 16)) == invalid, 208);
    require(
        result(mb_raw(1252, 0x10, s, 3, w, 16)) == (0, INVALID_FLAGS),
        209,
    );
    require(
        result(mb_raw(437, 3, s, 3, w, 16)) == (0, INVALID_FLAGS),
        210,
    );
    require(
        result(mb_raw(65001, 0x10, s, 3, w, 16)) == (0, INVALID_FLAGS),
        211,
    );
    require(
        result(mb_raw(1252, 0, s, 3, null_mut(), 0)) == (3, SENTINEL),
        212,
    );

    let checks: [(Outcome, (i32, u32)); 8] = [
        (wc_raw(1252, 0, ws, 0, n, 16, null(), true), invalid),
        (wc_raw(1252, 0, null(), 3, n, 16, null(), true), invalid),
        (wc_raw(1252, 0, ws, 3, n, -1, null(), true), invalid),
        (wc_raw(1252, 0, ws, 3, null_mut(), 5, null(), true), invalid),
        (
            wc_raw(1252, 0, ws, 2, ws.cast_mut().cast(), 8, null(), true),
            invalid,
        ),
        (wc_raw(99999, 0x80, ws, 3, n, 16, null(), true), invalid),
        (
            wc_raw(1252, 0x80, ws, 3, n, 16, null(), true),
            (0, INVALID_FLAGS),
        ),
        (
            wc_raw(65001, 0x1, ws, 3, n, 16, null(), true),
            (0, INVALID_FLAGS),
        ),
    ];
    for (index, (outcome, expected)) in checks.into_iter().enumerate() {
        require(result(outcome) == expected, 220 + index as u32);
        require(outcome.used == UNWRITTEN, 230 + index as u32);
    }
    // A failed parameter check reads no default character.
    let outcome = wc_raw(1252, 0, ws, 0, n, 16, 1 as *const u8, true);
    require(result(outcome) == invalid, 240);
    let outcome = wc_raw(1252, 0, ws, 3, null_mut(), 0, null(), true);
    require(
        (outcome.count, outcome.error, outcome.used) == (3, SENTINEL, 0),
        241,
    );
}

fn code_pages() {
    let mut wide = [0u16; 4];
    let mut narrow = [0u8; 4];
    for (index, page) in [0, 3, 1252].into_iter().enumerate() {
        let outcome = mb(page, 0, &[0x80], &mut wide);
        require(outcome.count == 1 && wide[0] == 0x20ac, 300 + index as u32);
        let outcome = wc(page, 0, &[0x20ac, 0x100], &mut narrow, null());
        require(
            outcome.count == 2 && narrow[..2] == [0x80, b'A'],
            305 + index as u32,
        );
    }
    for (index, page) in [1, 437].into_iter().enumerate() {
        let outcome = mb(page, 0, &[0x80], &mut wide);
        require(outcome.count == 1 && wide[0] == 0xc7, 310 + index as u32);
        let outcome = wc(page, 0, &[0xc7], &mut narrow, null());
        require(outcome.count == 1 && narrow[0] == 0x80, 315 + index as u32);
    }
    for (index, page) in [65002, 1200, 1201, 12000, 99999, u32::MAX]
        .into_iter()
        .enumerate()
    {
        require(
            result(mb(page, 0, b"A", &mut wide)) == (0, INVALID_PARAMETER),
            320 + index as u32,
        );
        let outcome = wc(page, 0, &[0x41], &mut narrow, null());
        require(
            result(outcome) == (0, INVALID_PARAMETER),
            330 + index as u32,
        );
    }
}

const FILL16: u16 = 0x7777;
const FILL8: u8 = 0x77;

fn buffers() {
    // "a", e-acute, euro sign, "b" in each page, then a NUL.
    let texts: [(u32, &[u8]); 2] = [
        (1252, b"a\xe9\x80b\0"),
        (65001, b"a\xc3\xa9\xe2\x82\xacb\0"),
    ];
    let expected = [0x61, 0xe9, 0x20ac, 0x62, 0];
    for (case, (page, text)) in texts.into_iter().enumerate() {
        let base = 400 + 20 * case as u32;
        let input = &text[..text.len() - 1];
        for size in 0..=5usize {
            let mut wide = [FILL16; 8];
            let outcome = mb(page, 0, input, &mut wide[..size]);
            let fits = size == 0 || size >= 4;
            require(
                result(outcome)
                    == if fits {
                        (4, SENTINEL)
                    } else {
                        (0, INSUFFICIENT_BUFFER)
                    },
                base + size as u32,
            );
            let written = if size == 0 { 0 } else { size.min(4) };
            require(wide[..written] == expected[..written], base + 6);
            require(wide[written..].iter().all(|&unit| unit == FILL16), base + 7);
        }
        for (index, count) in [-1, -2, -100, i32::MIN].into_iter().enumerate() {
            let mut wide = [FILL16; 8];
            let outcome = mb_raw(page, 0, text.as_ptr(), count, wide.as_mut_ptr(), 8);
            require(
                result(outcome) == (5, SENTINEL) && wide[..5] == expected,
                base + 8 + index as u32,
            );
        }
        let mut wide = [FILL16; 2];
        let outcome = mb_raw(page, 0, b"\0".as_ptr(), -1, wide.as_mut_ptr(), 2);
        require(
            result(outcome) == (1, SENTINEL) && wide == [0, FILL16],
            base + 12,
        );
    }

    let units = [0x61, 0xe9, 0x20ac, 0x62, 0];
    let encodings: [(u32, &[u8]); 2] = [
        (1252, b"a\xe9\x80b\0"),
        (65001, b"a\xc3\xa9\xe2\x82\xacb\0"),
    ];
    for (case, (page, encoded)) in encodings.into_iter().enumerate() {
        let base = 450 + 20 * case as u32;
        let full = encoded.len() - 1;
        for size in 0..=9usize {
            let mut narrow = [FILL8; 12];
            let outcome = wc(page, 0, &units[..4], &mut narrow[..size], null());
            let fits = size == 0 || size >= full;
            require(
                result(outcome)
                    == if fits {
                        (full as i32, SENTINEL)
                    } else {
                        (0, INSUFFICIENT_BUFFER)
                    },
                base + size as u32,
            );
            // UTF-8 output keeps whole sequences only.
            let written = match (page, size) {
                (_, 0) => 0,
                (65001, 1 | 2) => 1,
                (65001, 3..=5) => 3,
                (65001, 6) => 6,
                _ => size.min(full),
            };
            require(narrow[..written] == encoded[..written], base + 10);
            require(
                narrow[written..].iter().all(|&byte| byte == FILL8),
                base + 11,
            );
        }
        for (index, count) in [-1, -2, -100, i32::MIN].into_iter().enumerate() {
            let mut narrow = [FILL8; 12];
            let outcome = wc_raw(
                page,
                0,
                units.as_ptr(),
                count,
                narrow.as_mut_ptr(),
                12,
                null(),
                false,
            );
            require(
                result(outcome) == (full as i32 + 1, SENTINEL),
                base + 12 + index as u32,
            );
            require(narrow[..=full] == encoded[..], base + 16);
        }
    }

    let pair = *b"\xf0\x9f\x98\x80";
    let mut wide = [FILL16; 4];
    require(
        result(mb(65001, 0, &pair, &mut wide[..1])) == (0, INSUFFICIENT_BUFFER),
        490,
    );
    require(wide == [0xd83d, FILL16, FILL16, FILL16], 491);
    require(
        result(mb(65001, 0, &pair, &mut wide[..2])) == (2, SENTINEL),
        492,
    );
    for size in 1..=4usize {
        let mut narrow = [FILL8; 6];
        let outcome = wc(65001, 0, &[0xd83d, 0xde00], &mut narrow[..size], null());
        let expected = if size == 4 {
            (4, SENTINEL)
        } else {
            (0, INSUFFICIENT_BUFFER)
        };
        require(result(outcome) == expected, 493);
        let written = if size == 4 { 4 } else { 0 };
        require(
            narrow[..written] == pair[..written] && narrow[written..].iter().all(|&b| b == FILL8),
            494,
        );
    }
}

fn defaults() {
    let input = [0x61, 0x62, 0xd800, 0x63, 0x100];
    let mut narrow = [FILL8; 8];
    let none: &mut [u8] = &mut [];
    let outcome = wc(1252, 0, &input, none, null());
    require((outcome.count, outcome.used) == (5, 1), 500);
    let outcome = wc(1252, 0, &input[..2], &mut [], null());
    require((outcome.count, outcome.used) == (2, 0), 501);
    let outcome = wc(1252, 0, &input, &mut narrow[..1], null());
    require(
        (result(outcome), outcome.used) == ((0, INSUFFICIENT_BUFFER), 0),
        502,
    );
    let outcome = wc(1252, 0, &input, &mut narrow[..3], null());
    require(
        (result(outcome), outcome.used) == ((0, INSUFFICIENT_BUFFER), 1),
        503,
    );
    require(narrow[..4] == [0x61, 0x62, b'?', FILL8], 504);

    let outcome = wc(65001, 0, &input[..4], &mut [], null());
    require((outcome.count, outcome.used) == (6, 1), 505);
    let outcome = wc(65001, 0, &input[..4], &mut narrow[..1], null());
    require(
        (result(outcome), outcome.used) == ((0, INSUFFICIENT_BUFFER), UNWRITTEN),
        506,
    );
    let mut narrow = [FILL8; 8];
    let outcome = wc(65001, 0x80, &input[..4], &mut narrow, null());
    require(
        (result(outcome), outcome.used) == ((0, NO_UNICODE_TRANSLATION), 1),
        507,
    );
    require(
        narrow[..7] == [0x61, 0x62, 0xef, 0xbf, 0xbd, 0x63, FILL8],
        508,
    );
    let outcome = wc(65001, 0, &[0x41], &mut narrow, b"x\0".as_ptr());
    require((result(outcome), outcome.used) == ((1, SENTINEL), 0), 509);

    let defaults: [(*const u8, u8); 4] = [
        (b"x\0".as_ptr(), b'x'),
        (b"\xe9\0".as_ptr(), 0xe9),
        (b"\0".as_ptr(), 0),
        (null(), b'?'),
    ];
    for (index, (default, byte)) in defaults.into_iter().enumerate() {
        for page in [1252, 437] {
            let outcome = wc(page, 0, &[0x4e00], &mut narrow, default);
            require(
                (outcome.count, outcome.used, narrow[0]) == (1, 1, byte),
                510 + index as u32,
            );
        }
    }
    let outcome = wc(1252, 0, &[0x100], &mut narrow, null());
    require(
        (outcome.count, outcome.used, narrow[0]) == (1, 0, b'A'),
        515,
    );
    let outcome = wc(1252, 0x400, &[0x100], &mut narrow, null());
    require(
        (outcome.count, outcome.used, narrow[0]) == (1, 1, b'?'),
        516,
    );
    // Every unit discarded: a zero result that leaves the last error alone.
    let outcome = wc(1252, 0x210, &[0x300, 0x300], &mut narrow, null());
    require(
        (outcome.count, outcome.error, outcome.used) == (0, SENTINEL, 0),
        517,
    );

    let mut wide = [FILL16; 8];
    let outcome = mb(65001, 8, b"ab\xffcd", &mut wide);
    require(result(outcome) == (0, NO_UNICODE_TRANSLATION), 520);
    require(wide[..6] == [0x61, 0x62, 0xfffd, 0x63, 0x64, FILL16], 521);
    require(
        result(mb(65001, 8, b"ab\xffcd", &mut wide[..3])) == (0, INSUFFICIENT_BUFFER),
        522,
    );
    require(
        result(mb(65001, 8, b"ab\xffcd", &mut [])) == (0, NO_UNICODE_TRANSLATION),
        523,
    );
}

#[repr(C, align(16))]
struct Memory([u8; 48]);

fn hex(text: &[u8], at: usize) -> u8 {
    let digit = |c: u8| if c <= b'9' { c - b'0' } else { c - b'a' + 10 };
    digit(text[2 * at]) << 4 | digit(text[2 * at + 1])
}

/// Windows converts overlapping buffers as a forward stream. The dumps are
/// Windows results for "abcdefgh" at offset 8, the output displaced by the
/// given number of bytes, starting at the lower of the two buffers.
fn overlap() {
    let wide: [(u32, isize, &[u8]); 3] = [
        (1252, 1, b"6161006100000061000000000000006100000000"),
        (65001, 4, b"6162636461006200630064006100000062000000"),
        (1252, -2, b"6100620063000000000000000000000000000000"),
    ];
    for (index, (page, offset, dump)) in wide.into_iter().enumerate() {
        let mut memory = Memory([0; 48]);
        memory.0[8..16].copy_from_slice(b"abcdefgh");
        let base = memory.0.as_mut_ptr();
        let target = unsafe { base.offset(8 + offset) };
        let outcome = mb_raw(page, 0, unsafe { base.add(8) }, 8, target.cast(), 8);
        require(result(outcome) == (8, SENTINEL), 600 + index as u32);
        let start = (8 + offset.min(0)) as usize;
        require(
            (0..20).all(|at| memory.0[start + at] == hex(dump, at)),
            610 + index as u32,
        );
    }
    let narrow: [(u32, isize, (i32, u32), &[u8]); 3] = [
        (
            1252,
            4,
            (8, SENTINEL),
            b"6100620061623f3f656667686700680000000000",
        ),
        (
            65001,
            4,
            (0, INSUFFICIENT_BUFFER),
            b"610062006162e689a1e8a7a66700680000000000",
        ),
        (
            1252,
            -2,
            (8, SENTINEL),
            b"6162636465666768640065006600670068000000",
        ),
    ];
    for (index, (page, offset, expected, dump)) in narrow.into_iter().enumerate() {
        let mut memory = Memory([0; 48]);
        for (at, unit) in (0x61..0x69u16).enumerate() {
            memory.0[8 + 2 * at..10 + 2 * at].copy_from_slice(&unit.to_le_bytes());
        }
        let base = memory.0.as_mut_ptr();
        let target = unsafe { base.offset(8 + offset) };
        let outcome = wc_raw(
            page,
            0,
            unsafe { base.add(8) }.cast(),
            8,
            target,
            8,
            null(),
            false,
        );
        require(result(outcome) == expected, 620 + index as u32);
        let start = (8 + offset.min(0)) as usize;
        require(
            (0..20).all(|at| memory.0[start + at] == hex(dump, at)),
            630 + index as u32,
        );
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn start() -> ! {
    parameters();
    code_pages();
    buffers();
    defaults();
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
