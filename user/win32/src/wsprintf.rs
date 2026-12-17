//! USER's legacy A/W formatters. Callers must supply sufficient writable
//! space and arguments of the types described by the format string.
use crate::nls::codepage::{decode_byte, encode_scalar};
use core::arch::naked_asm;

// cdecl on I386. Windows AMD64 reserves four home slots so R8 and R9
// can be made contiguous with the caller's remaining stack arguments.
macro_rules! formatter {
    ($name:ident, $unit:ty) => {
        #[unsafe(naked)]
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "C" fn $name(_out: *mut $unit, _format: *const $unit) -> i32 {
            #[cfg(target_arch = "x86_64")]
            naked_asm!("mov [rsp+24], r8","mov [rsp+32], r9","lea r8, [rsp+24]","jmp {format}",format=sym format::<$unit>);
            #[cfg(target_arch = "x86")]
            naked_asm!("lea eax, [esp+12]","push eax","push dword ptr [esp+12]","push dword ptr [esp+12]","call {format}","add esp, 12","ret",format=sym format::<$unit>);
        }
    };
}
formatter!(wsprintfA, u8);
formatter!(wsprintfW, u16);

trait Unit: Copy {
    const ANSI: bool;
    fn decode(self) -> u16;
    fn encode(unit: u16) -> Self;
}
impl Unit for u16 {
    const ANSI: bool = false;
    fn decode(self) -> u16 {
        self
    }
    fn encode(unit: u16) -> Self {
        unit
    }
}
impl Unit for u8 {
    const ANSI: bool = true;
    fn decode(self) -> u16 {
        decode_byte(self)
    }
    fn encode(unit: u16) -> Self {
        char::from_u32(u32::from(unit)).map_or(b'?', encode_scalar)
    }
}

const LIMIT: usize = 1024;
struct Output<T> {
    ptr: *mut T,
    len: usize,
}
impl<T: Unit> Output<T> {
    fn put(&mut self, c: u16) {
        if self.len < LIMIT {
            unsafe { self.ptr.add(self.len).write(T::encode(c)) };
            self.len += 1
        }
    }
    fn repeat(&mut self, c: u8, count: usize) {
        for _ in 0..count.min(LIMIT - self.len) {
            self.put(u16::from(c))
        }
    }
}
struct Args(*const usize);
impl Args {
    unsafe fn word(&mut self) -> usize {
        let arg = unsafe { self.0.read_unaligned() };
        self.0 = unsafe { self.0.add(1) };
        arg
    }
    unsafe fn number(&mut self, size: usize, signed: bool) -> u64 {
        let low = unsafe { self.word() } as u64;
        match size {
            2 if signed => low as i16 as i64 as u64,
            2 => low as u16 as u64,
            4 if signed => low as i32 as i64 as u64,
            4 => low as u32 as u64,
            8 if cfg!(target_pointer_width = "32") => low | ((unsafe { self.word() } as u64) << 32),
            _ => low,
        }
    }
}

unsafe fn digits<T: Unit>(fmt: &mut *const T) -> usize {
    let mut value = 0;
    while let Some(d) = (unsafe { (*fmt).read().decode() })
        .checked_sub(48)
        .filter(|n| *n <= 9)
    {
        value = (value * 10 + usize::from(d)).min(LIMIT);
        *fmt = unsafe { fmt.add(1) };
    }
    value
}
unsafe extern "C" fn format<T: Unit>(out: *mut T, mut fmt: *const T, args: *const usize) -> i32 {
    if out.is_null() || fmt.is_null() {
        return 0;
    }
    let mut output = Output { ptr: out, len: 0 };
    let mut args = Args(args);
    unsafe {
        while output.len < LIMIT && fmt.read().decode() != 0 {
            let unit = fmt.read().decode();
            fmt = fmt.add(1);
            if unit != 37 {
                output.put(unit);
                continue;
            }
            let mut left = false;
            let mut zero = false;
            let mut prefix = false;
            while matches!(fmt.read().decode(), 45 | 35 | 48) {
                match fmt.read().decode() {
                    45 => left = true,
                    35 => prefix = true,
                    _ => zero = true,
                }
                fmt = fmt.add(1);
            }
            let width = digits(&mut fmt);
            let precision = if fmt.read().decode() == 46 {
                fmt = fmt.add(1);
                Some(digits(&mut fmt))
            } else {
                None
            };
            let mut size = 4;
            let mut encoding = None;
            match fmt.read().decode() {
                104 => {
                    size = 2;
                    encoding = Some(true);
                    fmt = fmt.add(1)
                }
                108 | 119 => {
                    encoding = Some(false);
                    fmt = fmt.add(1)
                }
                73 => {
                    fmt = fmt.add(1);
                    size = size_of::<usize>();
                    if fmt.read().decode() == 54 && fmt.add(1).read().decode() == 52 {
                        size = 8;
                        fmt = fmt.add(2)
                    } else if fmt.read().decode() == 51 && fmt.add(1).read().decode() == 50 {
                        size = 4;
                        fmt = fmt.add(2)
                    }
                }
                _ => {}
            }
            let kind = fmt.read().decode();
            if kind == 0 {
                break;
            }
            fmt = fmt.add(1);
            let start = output.len;
            match kind {
                83 | 115 | 67 | 99 => {
                    let ansi = encoding.unwrap_or(T::ANSI ^ matches!(kind, 83 | 67));
                    let arg = args.word();
                    let character = matches!(kind, 67 | 99);
                    let read = |i: usize| -> u16 {
                        if character {
                            if i != 0 {
                                0
                            } else if ansi {
                                decode_byte(arg as u8)
                            } else {
                                arg as u16
                            }
                        } else if arg == 0 {
                            0
                        } else if ansi {
                            decode_byte((arg as *const u8).add(i).read())
                        } else {
                            (arg as *const u16).add(i).read_unaligned()
                        }
                    };
                    let mut n = 0;
                    while n < precision.unwrap_or(LIMIT) && read(n) != 0 {
                        n += 1
                    }
                    if !left {
                        output.repeat(b' ', width.saturating_sub(n))
                    }
                    for i in 0..n {
                        output.put(read(i))
                    }
                }
                100 | 105 | 117 | 120 | 88 | 112 => {
                    let signed = matches!(kind, 100 | 105);
                    let hex = matches!(kind, 120 | 88 | 112);
                    let pointer = kind == 112;
                    if pointer {
                        size = size_of::<usize>();
                        zero = true
                    }
                    let raw = args.number(size, signed);
                    let negative = signed && (raw as i64) < 0;
                    let mut value = if negative { raw.wrapping_neg() } else { raw };
                    let mut buf = [0u8; 20];
                    let mut i = buf.len();
                    let alphabet = if kind == 120 {
                        b"0123456789abcdef"
                    } else {
                        b"0123456789ABCDEF"
                    };
                    let base = if hex { 16 } else { 10 };
                    loop {
                        i -= 1;
                        buf[i] = alphabet[(value % base) as usize];
                        value /= base;
                        if value == 0 {
                            break;
                        }
                    }
                    let n = buf.len() - i;
                    let width = if pointer { size * 2 } else { width };
                    let mut places = n.max(precision.unwrap_or(0));
                    if zero && !left {
                        places = places.max(width.saturating_sub(usize::from(negative)))
                    }
                    let tag = prefix && hex;
                    if !left {
                        output.repeat(
                            b' ',
                            width.saturating_sub(
                                places + usize::from(negative) + 2 * usize::from(tag),
                            ),
                        )
                    }
                    if negative {
                        output.put(45)
                    }
                    if tag {
                        output.put(48);
                        output.put(if kind == 120 { 120 } else { 88 })
                    }
                    output.repeat(b'0', places - n);
                    for &c in &buf[i..] {
                        output.put(c as u16)
                    }
                }
                _ => output.put(kind),
            }
            if left {
                output.repeat(b' ', width.saturating_sub(output.len - start))
            }
        }
        out.add(output.len).write(T::encode(0));
    }
    output.len as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wvsprintfA(out: *mut u8, fmt: *const u8, args: *const usize) -> i32 {
    unsafe { format(out, fmt, args) }
}
