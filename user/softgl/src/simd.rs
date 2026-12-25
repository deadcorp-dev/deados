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
    #[inline]
    pub fn neg(self) -> Self {
        Self(unsafe { _mm_xor_ps(self.0, _mm_set1_ps(-0.0)) })
    }
    #[inline]
    pub fn abs(self) -> Self {
        Self(unsafe { _mm_andnot_ps(_mm_set1_ps(-0.0), self.0) })
    }
    #[inline]
    pub fn min(self, other: Self) -> Self {
        Self(unsafe { _mm_min_ps(self.0, other.0) })
    }
    #[inline]
    pub fn max(self, other: Self) -> Self {
        Self(unsafe { _mm_max_ps(self.0, other.0) })
    }
    #[inline]
    pub fn clamp(self, lo: Self, hi: Self) -> Self {
        self.max(lo).min(hi)
    }
    #[inline]
    pub fn step(edge: Self, x: Self) -> Self {
        unsafe {
            let lt = _mm_cmplt_ps(x.0, edge.0);
            Self(_mm_andnot_ps(lt, _mm_set1_ps(1.0)))
        }
    }
    #[inline]
    pub fn cmp_lt(self, other: Self) -> Self {
        Self(unsafe { _mm_and_ps(_mm_cmplt_ps(self.0, other.0), _mm_set1_ps(1.0)) })
    }
    #[inline]
    pub fn cmp_le(self, other: Self) -> Self {
        Self(unsafe { _mm_and_ps(_mm_cmple_ps(self.0, other.0), _mm_set1_ps(1.0)) })
    }
    #[inline]
    pub fn cmp_gt(self, other: Self) -> Self {
        Self(unsafe { _mm_and_ps(_mm_cmpgt_ps(self.0, other.0), _mm_set1_ps(1.0)) })
    }
    #[inline]
    pub fn cmp_ge(self, other: Self) -> Self {
        Self(unsafe { _mm_and_ps(_mm_cmpge_ps(self.0, other.0), _mm_set1_ps(1.0)) })
    }
    #[inline]
    pub fn cmp_eq(self, other: Self) -> Self {
        Self(unsafe { _mm_and_ps(_mm_cmpeq_ps(self.0, other.0), _mm_set1_ps(1.0)) })
    }
    #[inline]
    pub fn cmp_ne(self, other: Self) -> Self {
        Self(unsafe { _mm_and_ps(_mm_cmpneq_ps(self.0, other.0), _mm_set1_ps(1.0)) })
    }
    #[inline]
    pub fn cmp_not(self) -> Self {
        Self(unsafe { _mm_and_ps(_mm_cmpeq_ps(self.0, _mm_setzero_ps()), _mm_set1_ps(1.0)) })
    }
    #[inline]
    pub fn cmp_and(self, other: Self) -> Self {
        unsafe {
            let z = _mm_setzero_ps();
            let m = _mm_and_ps(_mm_cmpneq_ps(self.0, z), _mm_cmpneq_ps(other.0, z));
            Self(_mm_and_ps(m, _mm_set1_ps(1.0)))
        }
    }
    #[inline]
    pub fn cmp_or(self, other: Self) -> Self {
        unsafe {
            let z = _mm_setzero_ps();
            let m = _mm_or_ps(_mm_cmpneq_ps(self.0, z), _mm_cmpneq_ps(other.0, z));
            Self(_mm_and_ps(m, _mm_set1_ps(1.0)))
        }
    }
    #[inline]
    pub fn transpose4(r0: Self, r1: Self, r2: Self, r3: Self) -> [Self; 4] {
        // SAFETY: baseline SSE register shuffles.
        unsafe {
            let t0 = _mm_unpacklo_ps(r0.0, r1.0);
            let t1 = _mm_unpackhi_ps(r0.0, r1.0);
            let t2 = _mm_unpacklo_ps(r2.0, r3.0);
            let t3 = _mm_unpackhi_ps(r2.0, r3.0);
            [
                Self(_mm_movelh_ps(t0, t2)),
                Self(_mm_movehl_ps(t2, t0)),
                Self(_mm_movelh_ps(t1, t3)),
                Self(_mm_movehl_ps(t3, t1)),
            ]
        }
    }
    #[inline]
    pub fn pack_rgb4(r: Self, g: Self, b: Self) -> [u32; 4] {
        // SAFETY: baseline SSE2 register conversions; NaN maps to 0 matching `clamp` + `as u32`.
        unsafe {
            let zero = _mm_setzero_ps();
            let one = _mm_set1_ps(1.0);
            let scale = _mm_set1_ps(255.0);
            let half = _mm_set1_ps(0.5);
            let quant = |x: __m128| {
                let c = _mm_min_ps(_mm_max_ps(x, zero), one);
                _mm_cvttps_epi32(_mm_add_ps(_mm_mul_ps(c, scale), half))
            };
            let ri = _mm_slli_epi32(quant(r.0), 16);
            let gi = _mm_slli_epi32(quant(g.0), 8);
            let bi = quant(b.0);
            let packed = _mm_or_si128(_mm_or_si128(ri, gi), bi);
            core::mem::transmute::<__m128i, [u32; 4]>(packed)
        }
    }

    #[inline(always)]
    pub fn rgba_u8_to_bgrx4(src: &[[u8; 4]; 4]) -> [u32; 4] {
        // SAFETY: baseline SSE2 unaligned 16-byte load and register bit operations.
        unsafe {
            let v = _mm_loadu_si128(src.as_ptr().cast());
            let mask_ff = _mm_set1_epi32(0x0000_00ff);
            let mask_g = _mm_set1_epi32(0x0000_ff00);
            let r = _mm_slli_epi32(_mm_and_si128(v, mask_ff), 16);
            let g = _mm_and_si128(v, mask_g);
            let b = _mm_and_si128(_mm_srli_epi32(v, 16), mask_ff);
            let out = _mm_or_si128(_mm_or_si128(r, g), b);
            core::mem::transmute::<__m128i, [u32; 4]>(out)
        }
    }

    #[inline(always)]
    pub fn edge_mask(self, include: bool) -> Self {
        unsafe {
            let z = _mm_setzero_ps();
            Self(if include {
                _mm_cmpge_ps(self.0, z)
            } else {
                _mm_cmpgt_ps(self.0, z)
            })
        }
    }

    #[inline(always)]
    pub fn cmplt_mask(self, other: Self) -> Self {
        Self(unsafe { _mm_cmplt_ps(self.0, other.0) })
    }

    #[inline(always)]
    pub fn cmpne_mask(self, other: Self) -> Self {
        Self(unsafe { _mm_cmpneq_ps(self.0, other.0) })
    }

    #[inline(always)]
    pub fn mask_and(self, other: Self) -> Self {
        Self(unsafe { _mm_and_ps(self.0, other.0) })
    }

    #[inline(always)]
    pub fn movemask(self) -> i32 {
        unsafe { _mm_movemask_ps(self.0) }
    }

    #[inline(always)]
    pub fn blend_mask(mask: Self, yes: Self, no: Self) -> Self {
        Self(unsafe { _mm_or_ps(_mm_and_ps(mask.0, yes.0), _mm_andnot_ps(mask.0, no.0)) })
    }

    #[inline(always)]
    pub fn blend_mask_u32(mask: Self, yes: [u32; 4], no: [u32; 4]) -> [u32; 4] {
        unsafe {
            let m = _mm_castps_si128(mask.0);
            let y = core::mem::transmute::<[u32; 4], __m128i>(yes);
            let n = core::mem::transmute::<[u32; 4], __m128i>(no);
            let out = _mm_or_si128(_mm_and_si128(m, y), _mm_andnot_si128(m, n));
            core::mem::transmute::<__m128i, [u32; 4]>(out)
        }
    }

    /// Exact 4-lane floor returning `(floored_i32, frac)` when all 4 lanes
    /// fit cleanly inside `i32` range without saturation.
    #[inline(always)]
    pub fn floor_checked(self) -> Option<([i32; 4], Self)> {
        unsafe {
            let abs = _mm_andnot_ps(_mm_set1_ps(-0.0), self.0);
            let limit = _mm_set1_ps(2147483520.0);
            if _mm_movemask_ps(_mm_cmplt_ps(abs, limit)) != 0xf {
                return None;
            }
            let trunc = _mm_cvttps_epi32(self.0);
            let trunc_f = _mm_cvtepi32_ps(trunc);
            let lt = _mm_cmplt_ps(self.0, trunc_f);
            let floored = _mm_add_epi32(trunc, _mm_castps_si128(lt));
            let frac = _mm_sub_ps(self.0, _mm_cvtepi32_ps(floored));
            Some((core::mem::transmute::<__m128i, [i32; 4]>(floored), Self(frac)))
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
