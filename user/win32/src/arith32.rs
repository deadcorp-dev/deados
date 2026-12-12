//! MSVC i386 64-bit division helpers. LLVM lowers 64-bit `/` and `%` on
//! i686-pc-windows-msvc to `_alldiv`, `_aulldiv`, `_allrem` and `_aullrem`.
//! Each takes two 64-bit operands on the stack (dividend first), returns
//! EDX:EAX and removes its 16 argument bytes, as the documented MSVC helper
//! contract requires. The quotient uses only 32-bit `div` steps so the helpers
//! never call themselves.
use core::arch::asm;

/// `hi:lo / divisor` where `hi < divisor`; a zero divisor raises #DE.
#[inline(always)]
fn divide(hi: u32, lo: u32, divisor: u32) -> (u32, u32) {
    let (quotient, remainder);
    unsafe {
        asm!("div {d:e}", d = in(reg) divisor, inout("eax") lo => quotient,
            inout("edx") hi => remainder, options(pure, nomem, nostack));
    }
    (quotient, remainder)
}

fn unsigned(dividend: u64, divisor: u64) -> (u64, u64) {
    let (high, low) = ((dividend >> 32) as u32, dividend as u32);
    let top = (divisor >> 32) as u32;
    if top == 0 {
        let small = divisor as u32;
        let (upper, carry) = divide(0, high, small);
        let (lower, remainder) = divide(carry, low, small);
        return ((u64::from(upper) << 32) | u64::from(lower), u64::from(remainder));
    }
    // Normalized estimate (Hacker's Delight, divDU): at most one too large
    // after the decrement below, and never too small by more than one.
    let shift = top.leading_zeros();
    let normal = ((divisor << shift) >> 32) as u32;
    let half = dividend >> 1;
    let (estimate, _) = divide((half >> 32) as u32, half as u32, normal);
    let mut quotient = u64::from(estimate >> (31 - shift));
    quotient = quotient.saturating_sub(1);
    let mut remainder = dividend.wrapping_sub(quotient.wrapping_mul(divisor));
    if remainder >= divisor {
        quotient += 1;
        remainder -= divisor;
    }
    (quotient, remainder)
}

#[cfg(target_arch = "x86")]
mod helpers {
    use super::unsigned;
    use core::arch::global_asm;

    extern "C" fn aulldiv(dividend: u64, divisor: u64) -> u64 {
        unsigned(dividend, divisor).0
    }
    extern "C" fn aullrem(dividend: u64, divisor: u64) -> u64 {
        unsigned(dividend, divisor).1
    }
    extern "C" fn alldiv(dividend: i64, divisor: i64) -> i64 {
        let quotient = unsigned(dividend.unsigned_abs(), divisor.unsigned_abs()).0 as i64;
        if (dividend < 0) != (divisor < 0) { quotient.wrapping_neg() } else { quotient }
    }
    extern "C" fn allrem(dividend: i64, divisor: i64) -> i64 {
        let remainder = unsigned(dividend.unsigned_abs(), divisor.unsigned_abs()).1 as i64;
        if dividend < 0 { remainder.wrapping_neg() } else { remainder }
    }

    // Copy the four argument dwords for a cdecl call, then pop them on return.
    macro_rules! helper {
        ($name:literal, $body:ident) => {
            global_asm!(
                concat!(".globl ", $name),
                concat!($name, ":"),
                "push dword ptr [esp + 16]",
                "push dword ptr [esp + 16]",
                "push dword ptr [esp + 16]",
                "push dword ptr [esp + 16]",
                "call {f}",
                "add esp, 16",
                "ret 16",
                f = sym $body,
            );
        };
    }
    helper!("__aulldiv", aulldiv);
    helper!("__aullrem", aullrem);
    helper!("__alldiv", alldiv);
    helper!("__allrem", allrem);
}

#[cfg(test)]
mod tests {
    use super::unsigned;
    #[test]
    fn unsigned_division_matches_native_results() {
        let values = [0u64, 1, 2, 3, 7, 0xffff_ffff, 0x1_0000_0000, 0x1_0000_0001,
            0x8000_0000_0000_0000, 0xffff_ffff_ffff_ffff, 0x1234_5678_9abc_def0, 1_000_000_007];
        for &n in &values {
            for &d in &values[1..] {
                assert_eq!(unsigned(n, d), (n / d, n % d), "{n:#x} / {d:#x}");
            }
        }
    }
}
