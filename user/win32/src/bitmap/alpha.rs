//! Source-over blending between memory DCs. DIB pixels carrying
//! AC_SRC_ALPHA are already premultiplied, per the BLENDFUNCTION ABI.
use super::*;

fn over(src: u32, dst: u32, k: u32, per_pixel: bool) -> u32 {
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
        let mut pixels = Vec::new();
        let source = t.surface(src)?;
        if sr as usize > source.width
            || sb as usize > source.height
            || format == 1 && source.depth != 32
        {
            return Err(87);
        }
        pixels
            .try_reserve_exact(w as usize * h as usize)
            .map_err(|_| 8u32)?;
        for j in 0..h {
            for i in 0..w {
                pixels.push(source.read((sx + i * sw / w) as usize, (sy + j * sh / h) as usize))
            }
        }
        let bounds = Rect {
            left: x,
            top: y,
            right,
            bottom,
        };
        let clip = t.style(dst)?.clip.as_deref();
        let rects = if let Some(c) = clip {
            regions::combine(c, &[bounds], 1)?
        } else {
            regions::rectangle(bounds)?
        };
        let target = t.surface(dst)?;
        for r in rects {
            for j in r.top.max(0)..r.bottom.min(target.height as i32) {
                for i in r.left.max(0)..r.right.min(target.width as i32) {
                    let pixel = pixels[((j - y) * w + (i - x)) as usize];
                    let d = target.read(i as usize, j as usize);
                    target.write(
                        i as usize,
                        j as usize,
                        over(pixel, d, constant.into(), format == 1),
                    )
                }
            }
        }
        Ok(1)
    })
}
