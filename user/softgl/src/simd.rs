//! Four packed f32 components. Both supported Windows PE targets provide
//! SSE2. Only register operations are used, including the byte expansion.
#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;
use core::ops::{Add, Div, Mul, Sub};

#[derive(Clone, Copy)]
#[repr(transparent)]
pub(super) struct F4(__m128);

impl F4 {
    #[inline]
    pub fn from(v: [f32; 4]) -> Self {
        // SAFETY: __m128 and [f32;4] have identical lane layouts. This
        // converts by value and imposes no alignment on the caller.
        Self(unsafe { core::mem::transmute::<[f32; 4], __m128>(v) })
    }
    #[inline]
    pub fn array(self) -> [f32; 4] {
        unsafe { core::mem::transmute::<__m128, [f32; 4]>(self.0) }
    }
    #[inline]
    pub fn splat(x: f32) -> Self {
        Self::from([x; 4])
    }
    #[inline]
    pub fn rgba(v: [u8; 4]) -> Self {
        // SAFETY: unpack local RGBA bytes to unsigned 32-bit lanes. No
        // reads beyond the single texel, even on the last row or mip.
        unsafe {
            let z = _mm_setzero_si128();
            let b = _mm_cvtsi32_si128(i32::from_le_bytes(v));
            let x = _mm_unpacklo_epi16(_mm_unpacklo_epi8(b, z), z);
            Self(_mm_cvtepi32_ps(x)) * Self::splat(1. / 255.)
        }
    }
    #[inline]
    pub fn mix(self, y: Self, t: Self) -> Self {
        self + (y - self) * t
    }
    #[inline]
    pub fn sqrt(self) -> Self {
        Self(unsafe { _mm_sqrt_ps(self.0) })
    }
    #[inline]
    pub fn unit(self, len: Self) -> Self {
        unsafe {
            let mask = _mm_cmpgt_ps(len.0, _mm_setzero_ps());
            Self(_mm_and_ps(mask, _mm_div_ps(self.0, len.0)))
        }
    }
    #[inline]
    pub fn select(self, yes: Self, no: Self) -> Self {
        unsafe {
            let mask = _mm_cmpneq_ps(self.0, _mm_setzero_ps());
            Self(_mm_or_ps(
                _mm_and_ps(mask, yes.0),
                _mm_andnot_ps(mask, no.0),
            ))
        }
    }
}
macro_rules! op {
    ($trait:ident,$method:ident,$intrinsic:ident) => {
        impl $trait for F4 {
            type Output = Self;
            #[inline]
            fn $method(self, other: Self) -> Self {
                // SAFETY: baseline packed arithmetic, no pointer operands.
                Self(unsafe { $intrinsic(self.0, other.0) })
            }
        }
    };
}
op!(Add, add, _mm_add_ps);
op!(Sub, sub, _mm_sub_ps);
op!(Mul, mul, _mm_mul_ps);
op!(Div, div, _mm_div_ps);
