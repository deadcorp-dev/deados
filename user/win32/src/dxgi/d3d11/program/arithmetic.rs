//! Register operations shared by the graphics and compute interpreters.

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Modifier {
    #[default]
    None,
    Neg,
    Abs,
    NegAbs,
    IntegerNeg,
}

impl Modifier {
    // Accept exactly one extended modifier token, with no precision flags.
    pub(super) fn float(token: u32) -> Option<Self> {
        match token {
            0x41 => Some(Self::Neg),
            0x81 => Some(Self::Abs),
            0xc1 => Some(Self::NegAbs),
            _ => None,
        }
    }

    // Apply after swizzling, including when a missing source supplied zero.
    // Work on the register bits so signed zero and NaN payloads are preserved.
    pub(super) fn apply(self, bits: u32) -> u32 {
        match self {
            Self::None => bits,
            Self::Neg => bits ^ 0x80000000,
            Self::Abs => bits & 0x7fffffff,
            Self::NegAbs => bits | 0x80000000,
            Self::IntegerNeg => bits.wrapping_neg(),
        }
    }
}

// Keep register contents as bits. Only floating-point instructions
// flush subnormals, preserving their sign. MOV and buffer I/O are exact.
pub(super) fn flush(bits: u32) -> u32 {
    if bits & 0x7f80_0000 == 0 {
        bits & 0x8000_0000
    } else {
        bits
    }
}

pub(super) fn saturate(bits: u32) -> u32 {
    let v = f32::from_bits(flush(bits));
    if v.is_nan() || v <= 0.0 {
        0
    } else {
        v.min(1.0).to_bits()
    }
}

// DP2, DP3 and DP4 read the first N swizzled components, independent
// of the destination channels that receive the scalar result.
fn dot_width(op: u32) -> usize {
    debug_assert!(matches!(op, 15..=17));
    (op - 13) as usize
}

pub(super) fn dot_mask(op: u32, write_mask: u8) -> u8 {
    if matches!(op, 15..=17) {
        (1 << dot_width(op)) - 1
    } else {
        write_mask
    }
}

pub(super) fn dot(op: u32, read: impl Fn(usize) -> (u32, u32)) -> u32 {
    let product = |i| {
        let (a, b) = read(i);
        let x = f32::from_bits(flush(a));
        let y = f32::from_bits(flush(b));
        f32::from_bits(flush((x * y).to_bits()))
    };
    // Seed with the first product to preserve the sign of a negative zero.
    let mut sum = product(0);
    for i in 1..dot_width(op) {
        sum = f32::from_bits(flush((sum + product(i)).to_bits()));
    }
    sum.to_bits()
}
