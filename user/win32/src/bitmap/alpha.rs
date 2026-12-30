//! Source-over blending between memory DCs. DIB pixels carrying
//! AC_SRC_ALPHA are already premultiplied, per the BLENDFUNCTION ABI.
//!
//! Overlapping same-DC rectangles are rejected before access, so source and
//! destination pixels are always disjoint and can be blended directly without
//! allocating a temporary snapshot buffer.
use super::*;

#[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
mod simd {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    /// Exact `(s * k * 255 + d * (65025 - alpha) + 32512) / 65025` clamped to 255
    /// across all 4 channels in SSE2 using reciprocal magic `ceil(2^44 / 65025)`.
    #[inline(always)]
    pub(super) unsafe fn over_general(src: u32, dst: u32, k: u32, per_pixel: bool) -> u32 {
        const MAGIC_44: i32 = 270_544_961;
        unsafe {
            let source = if per_pixel { src } else { src | 0xff00_0000 };
            let z = _mm_setzero_si128();
            let sv = _mm_cvtsi32_si128(source as i32);
            let dv = _mm_cvtsi32_si128(dst as i32);
            let s32 = _mm_unpacklo_epi16(_mm_unpacklo_epi8(sv, z), z);
            let d32 = _mm_unpacklo_epi16(_mm_unpacklo_epi8(dv, z), z);
            // Compute `inv = 65025 - alpha` directly in XMM to avoid scalar-to-XMM stalls.
            let k_v = _mm_set1_epi32(k as i32);
            let sa_v = if per_pixel {
                _mm_shuffle_epi32(s32, 0xff)
            } else {
                _mm_set1_epi32(255)
            };
            let inv = _mm_sub_epi64(_mm_set1_epi64x(65025), _mm_mul_epu32(sa_v, k_v));
            let k255 = _mm_set1_epi64x((k * 255) as i64);
            let half = _mm_set1_epi64x(32512);
            let magic = _mm_set1_epi64x(MAGIC_44 as i64);
            let mask_lo = _mm_set1_epi64x(0xff);

            let s_even = _mm_and_si128(s32, mask_lo);
            let d_even = _mm_and_si128(d32, mask_lo);
            let s_odd = _mm_srli_epi64(s32, 32);
            let d_odd = _mm_srli_epi64(d32, 32);

            let n_even = _mm_add_epi64(
                _mm_add_epi64(_mm_mul_epu32(s_even, k255), _mm_mul_epu32(d_even, inv)),
                half,
            );
            let n_odd = _mm_add_epi64(
                _mm_add_epi64(_mm_mul_epu32(s_odd, k255), _mm_mul_epu32(d_odd, inv)),
                half,
            );
            let q_even = _mm_srli_epi64(_mm_mul_epu32(n_even, magic), 44);
            let q_odd = _mm_srli_epi64(_mm_mul_epu32(n_odd, magic), 44);
            let merged = _mm_or_si128(q_even, _mm_slli_epi64(q_odd, 32));
            let p16 = _mm_packs_epi32(merged, z);
            let p8 = _mm_packus_epi16(p16, z);
            _mm_cvtsi128_si32(p8) as u32
        }
    }

    /// Two pixels in parallel for constant alpha (`!per_pixel`):
    /// exact `(s * k + d * (255 - k) + 127) / 255` via 16-bit SSE2 `pmulhuw`.
    #[inline(always)]
    unsafe fn blend_const_2px(s_pair: __m128i, d_pair: __m128i, vk: __m128i, vinv: __m128i) -> __m128i {
        unsafe {
            let z = _mm_setzero_si128();
            let half = _mm_set1_epi16(127);
            let magic = _mm_set1_epi16(0x8081u16 as i16);
            let force_a = _mm_set1_epi32(0xff00_0000u32 as i32);
            let s16 = _mm_unpacklo_epi8(_mm_or_si128(s_pair, force_a), z);
            let d16 = _mm_unpacklo_epi8(d_pair, z);
            let num = _mm_add_epi16(
                _mm_add_epi16(_mm_mullo_epi16(s16, vk), _mm_mullo_epi16(d16, vinv)),
                half,
            );
            let q = _mm_srli_epi16(_mm_mulhi_epu16(num, magic), 7);
            _mm_packus_epi16(q, z)
        }
    }

    /// Two pixels in parallel for `per_pixel && k == 255`:
    /// exact `min(s + (d * (255 - sa) + 127) / 255, 255)` in 16-bit SSE2.
    #[inline(always)]
    unsafe fn blend_perpx_k255_2px(s_pair: __m128i, d_pair: __m128i) -> __m128i {
        unsafe {
            let z = _mm_setzero_si128();
            let half = _mm_set1_epi16(127);
            let magic = _mm_set1_epi16(0x8081u16 as i16);
            let v255 = _mm_set1_epi16(255);
            let s16 = _mm_unpacklo_epi8(s_pair, z);
            let d16 = _mm_unpacklo_epi8(d_pair, z);
            let sa = _mm_shufflehi_epi16(_mm_shufflelo_epi16(s16, 0xff), 0xff);
            let inv = _mm_sub_epi16(v255, sa);
            let num = _mm_add_epi16(_mm_mullo_epi16(d16, inv), half);
            let q = _mm_srli_epi16(_mm_mulhi_epu16(num, magic), 7);
            _mm_packus_epi16(_mm_add_epi16(s16, q), z)
        }
    }

    pub(super) unsafe fn blend_row_32(
        sp: *const u32,
        dp: *mut u32,
        cols: usize,
        constant: u8,
        per_pixel: bool,
    ) {
        unsafe {
            if !per_pixel {
                if constant == 255 {
                    let force_a = _mm_set1_epi32(0xff00_0000u32 as i32);
                    let mut i = 0;
                    while i + 4 <= cols {
                        let v = _mm_or_si128(_mm_loadu_si128(sp.add(i).cast()), force_a);
                        _mm_storeu_si128(dp.add(i).cast(), v);
                        i += 4;
                    }
                    while i < cols {
                        dp.add(i).write(sp.add(i).read() | 0xff00_0000);
                        i += 1;
                    }
                    return;
                }
                let vk = _mm_set1_epi16(i16::from(constant));
                let vinv = _mm_set1_epi16(i16::from(255 - constant));
                let mut i = 0;
                while i + 2 <= cols {
                    let s_pair = _mm_loadl_epi64(sp.add(i).cast());
                    let d_pair = _mm_loadl_epi64(dp.add(i).cast());
                    let out = blend_const_2px(s_pair, d_pair, vk, vinv);
                    _mm_storel_epi64(dp.add(i).cast(), out);
                    i += 2;
                }
                if i < cols {
                    let s_one = _mm_cvtsi32_si128(sp.add(i).read() as i32);
                    let d_one = _mm_cvtsi32_si128(dp.add(i).read() as i32);
                    let out = blend_const_2px(s_one, d_one, vk, vinv);
                    dp.add(i).write(_mm_cvtsi128_si32(out) as u32);
                }
            } else if constant == 255 {
                let mut i = 0;
                while i + 2 <= cols {
                    let s_pair = _mm_loadl_epi64(sp.add(i).cast());
                    let d_pair = _mm_loadl_epi64(dp.add(i).cast());
                    let out = blend_perpx_k255_2px(s_pair, d_pair);
                    _mm_storel_epi64(dp.add(i).cast(), out);
                    i += 2;
                }
                if i < cols {
                    let s_one = _mm_cvtsi32_si128(sp.add(i).read() as i32);
                    let d_one = _mm_cvtsi32_si128(dp.add(i).read() as i32);
                    let out = blend_perpx_k255_2px(s_one, d_one);
                    dp.add(i).write(_mm_cvtsi128_si32(out) as u32);
                }
            } else {
                let k = u32::from(constant);
                for i in 0..cols {
                    dp.add(i)
                        .write(over_general(sp.add(i).read(), dp.add(i).read(), k, true));
                }
            }
        }
    }
}

#[inline(always)]
fn over(src: u32, dst: u32, k: u32, per_pixel: bool) -> u32 {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe {
        simd::over_general(src, dst, k, per_pixel)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        let alpha = if per_pixel { (src >> 24) * k } else { 255 * k };
        let source = if per_pixel { src } else { src | 0xff000000 };
        let mut out = 0;
        for shift in [0, 8, 16, 24] {
            let s = (source >> shift) & 255;
            let d = (dst >> shift) & 255;
            let c = (s * k * 255 + d * (65025 - alpha) + 32512) / 65025;
            out |= c.min(255) << shift;
        }
        out
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdiAlphaBlend(
    dst: Handle,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    src: Handle,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    blend: u32,
) -> i32 {
    composite(dst, x, y, w, h, src, sx, sy, sw, sh, blend, None)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AlphaBlend(
    dst: Handle, x: i32, y: i32, w: i32, h: i32,
    src: Handle, sx: i32, sy: i32, sw: i32, sh: i32, blend: u32,
) -> i32 {
    unsafe { GdiAlphaBlend(dst, x, y, w, h, src, sx, sy, sw, sh, blend) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TransparentBlt(
    dst: Handle, x: i32, y: i32, w: i32, h: i32,
    src: Handle, sx: i32, sy: i32, sw: i32, sh: i32, color: u32,
) -> i32 {
    composite(dst, x, y, w, h, src, sx, sy, sw, sh, 255 << 16, Some(bits::rgb(color)))
}

fn composite(
    dst: Handle, x: i32, y: i32, w: i32, h: i32,
    src: Handle, sx: i32, sy: i32, sw: i32, sh: i32, blend: u32, key: Option<u32>,
) -> i32 {
    if !local(src) || !local(dst) {
        return error(50);
    }
    let (x, y) = mapping(dst).device(x, y);
    let (sx, sy) = mapping(src).device(sx, sy);
    let [op, flags, constant, format] = blend.to_le_bytes();
    if op != 0
        || flags != 0
        || format > 1
        || sx < 0
        || sy < 0
        || [w, h, sw, sh].iter().any(|&v| !(1..=8192).contains(&v))
        || w as usize * h as usize > MAX_PIXELS
    {
        return error(87);
    }
    let (Some(right), Some(bottom), Some(sr), Some(sb)) = (
        x.checked_add(w),
        y.checked_add(h),
        sx.checked_add(sw),
        sy.checked_add(sh),
    ) else {
        return error(87);
    };
    if src == dst && x < sr && sx < right && y < sb && sy < bottom {
        return error(87);
    }
    access(|t| {
        let src_idx = t.surface_index(src)?;
        let dst_idx = t.surface_index(dst)?;
        {
            let source = t.images[src_idx].as_ref().ok_or(6u32)?;
            if sr as usize > source.width
                || sb as usize > source.height
                || format == 1 && source.depth != 32
            {
                return Err(87);
            }
        }
        let bounds = Rect {
            left: x,
            top: y,
            right,
            bottom,
        };
        let single;
        let pieces;
        let rects: &[Rect] = match t.style(dst)?.clip.as_deref() {
            None => core::slice::from_ref(&bounds),
            Some([]) => &[],
            Some(&[c]) => {
                single = Rect {
                    left: bounds.left.max(c.left),
                    top: bounds.top.max(c.top),
                    right: bounds.right.min(c.right),
                    bottom: bounds.bottom.min(c.bottom),
                };
                if single.left < single.right && single.top < single.bottom {
                    core::slice::from_ref(&single)
                } else {
                    &[]
                }
            }
            Some(c) => {
                pieces = regions::combine(c, &[bounds], 1)?;
                &pieces[..]
            }
        };
        if constant == 0 {
            return Ok(1);
        }
        let (wu, hu, swu, shu) = (w as usize, h as usize, sw as usize, sh as usize);
        let (sxu, syu) = (sx as usize, sy as usize);
        let per_pixel = format == 1;
        let k = u32::from(constant);

        // Fast zero-allocation 32-bit -> 32-bit path (handles both distinct and
        // non-overlapping same-surface rectangles via raw pixel pointers).
        let both_32 = {
            let s = t.images[src_idx].as_ref().ok_or(6u32)?;
            let d = t.images[dst_idx].as_ref().ok_or(6u32)?;
            s.depth == 32 && d.depth == 32
        };
        if both_32 && key.is_none() {
            let (s_ptr, s_w, s_h, s_td) = {
                let s = t.images[src_idx].as_ref().ok_or(6u32)?;
                (s.pixels(), s.width, s.height, s.top_down)
            };
            let target = t.images[dst_idx].as_mut().ok_or(6u32)?;
            let (d_ptr, d_w, d_h, d_td) = (
                target.pixel_ptr(),
                target.width,
                target.height,
                target.top_down,
            );
            let s_row_off = |row: usize| (if s_td { row } else { s_h - 1 - row }) * s_w;
            let d_row_off = |row: usize| (if d_td { row } else { d_h - 1 - row }) * d_w;

            if wu == swu && hu == shu {
                for r in rects {
                    let y0 = r.top.max(0);
                    let y1 = r.bottom.min(d_h as i32);
                    let x0 = r.left.max(0);
                    let x1 = r.right.min(d_w as i32);
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    let cols = (x1 - x0) as usize;
                    let src_x0 = sxu + (x0 - x) as usize;
                    for dy in y0..y1 {
                        let sy_row = syu + (dy - y) as usize;
                        unsafe {
                            let sp = s_ptr.add(s_row_off(sy_row) + src_x0);
                            let dp = d_ptr.add(d_row_off(dy as usize) + x0 as usize);
                            #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
                            simd::blend_row_32(sp, dp, cols, constant, per_pixel);
                            #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
                            for i in 0..cols {
                                dp.add(i).write(over(sp.add(i).read(), dp.add(i).read(), k, per_pixel));
                            }
                        }
                    }
                }
            } else {
                let x_step_q = swu / wu;
                let x_step_r = swu % wu;
                let y_step_q = shu / hu;
                let y_step_r = shu % hu;
                for r in rects {
                    let y0 = r.top.max(0);
                    let y1 = r.bottom.min(d_h as i32);
                    let x0 = r.left.max(0);
                    let x1 = r.right.min(d_w as i32);
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    let cols = (x1 - x0) as usize;
                    let x_num0 = (x0 - x) as usize * swu;
                    let sx_init = sxu + x_num0 / wu;
                    let sx_rem_init = x_num0 % wu;
                    let y_num0 = (y0 - y) as usize * shu;
                    let mut sy_cur = syu + y_num0 / hu;
                    let mut sy_rem = y_num0 % hu;
                    for dy in y0..y1 {
                        let sp_base = unsafe { s_ptr.add(s_row_off(sy_cur)) };
                        let dp = unsafe { d_ptr.add(d_row_off(dy as usize) + x0 as usize) };
                        let mut sx_cur = sx_init;
                        let mut sx_rem = sx_rem_init;
                        for i in 0..cols {
                            unsafe {
                                let s_px = sp_base.add(sx_cur).read();
                                let d_px = dp.add(i).read();
                                dp.add(i).write(over(s_px, d_px, k, per_pixel));
                            }
                            sx_cur += x_step_q;
                            sx_rem += x_step_r;
                            let carry = usize::from(sx_rem >= wu);
                            sx_cur += carry;
                            sx_rem = sx_rem.wrapping_sub(carry.wrapping_neg() & wu);
                        }
                        sy_cur += y_step_q;
                        sy_rem += y_step_r;
                        if sy_rem >= hu {
                            sy_rem -= hu;
                            sy_cur += 1;
                        }
                    }
                }
            }
            return Ok(1);
        }

        // On build 26100, BI_RGB DIB sections keep the entire destination
        // pixel on a key match and clear the unused high byte on a copy.
        let paint = |target: &mut Image, x, y, pixel| {
            if let Some(color) = key {
                if pixel & 0x00ff_ffff != color {
                    target.write(x, y, pixel & 0x00ff_ffff);
                }
            } else {
                let d = target.read(x, y);
                target.write(x, y, over(pixel, d, k, per_pixel));
            }
        };
        if src_idx != dst_idx {
            let (source, target) = if src_idx < dst_idx {
                let (lo, hi) = t.images.split_at_mut(dst_idx);
                (lo[src_idx].as_ref().ok_or(6u32)?, hi[0].as_mut().ok_or(6u32)?)
            } else {
                let (lo, hi) = t.images.split_at_mut(src_idx);
                (hi[0].as_ref().ok_or(6u32)?, lo[dst_idx].as_mut().ok_or(6u32)?)
            };
            for r in rects {
                let y0 = r.top.max(0);
                let y1 = r.bottom.min(target.height as i32);
                let x0 = r.left.max(0);
                let x1 = r.right.min(target.width as i32);
                for j in y0..y1 {
                    let sy_row = syu + (j - y) as usize * shu / hu;
                    for i in x0..x1 {
                        let sx_col = sxu + (i - x) as usize * swu / wu;
                        let pixel = source.read(sx_col, sy_row);
                        paint(target, i as usize, j as usize, pixel);
                    }
                }
            }
            return Ok(1);
        }

        // Same surface (disjoint regions, fallback snapshot).
        let mut pixels = Vec::new();
        let source = t.images[src_idx].as_ref().ok_or(6u32)?;
        pixels.try_reserve_exact(wu * hu).map_err(|_| 8u32)?;
        for j in 0..hu {
            let sy_row = syu + j * shu / hu;
            for i in 0..wu {
                pixels.push(source.read(sxu + i * swu / wu, sy_row));
            }
        }
        let target = t.images[dst_idx].as_mut().ok_or(6u32)?;
        for r in rects {
            for j in r.top.max(0)..r.bottom.min(target.height as i32) {
                for i in r.left.max(0)..r.right.min(target.width as i32) {
                    let pixel = pixels[((j - y) as usize) * wu + (i - x) as usize];
                    paint(target, i as usize, j as usize, pixel);
                }
            }
        }
        Ok(1)
    })
}
