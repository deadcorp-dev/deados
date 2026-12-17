//! Generate a single lower UNORM mip without exposing incomplete device work.
use super::{CoverageSource, Sample};

#[derive(Clone, Copy, PartialEq)]
pub enum MipFilter {
    Point,
    Linear,
    LinearEven,
    Srgb,
    SrgbEven,
}

impl CoverageSource {
    pub fn with_reduction(mut self, submit: Sample, report: fn(bool)) -> Self {
        self.reduction = Some((submit, report));
        self
    }

    /// The two slices must describe adjacent, tightly packed levels.
    pub fn reduce(
        &mut self,
        size: [usize; 2],
        src: &[u32],
        dst: &mut [u32],
        filter: MipFilter,
    ) -> Option<()> {
        self.reduce_level(size, src, dst, filter, |v| v, |v| v)
    }

    pub(crate) fn reduce_rgba(
        &mut self,
        size: [usize; 2],
        src: &[[u8; 4]],
        dst: &mut [[u8; 4]],
        srgb: bool,
    ) -> Option<()> {
        self.reduce_level(
            size,
            src,
            dst,
            if srgb {
                MipFilter::Srgb
            } else {
                MipFilter::Linear
            },
            u32::from_le_bytes,
            u32::to_le_bytes,
        )
    }

    fn reduce_level<T: Copy>(
        &mut self,
        size: [usize; 2],
        src: &[T],
        dst: &mut [T],
        filter: MipFilter,
        read: fn(T) -> u32,
        store: fn(u32) -> T,
    ) -> Option<()> {
        let [w, h] = size;
        let [nx, ny] = size.map(|n| (n / 2).max(1));
        if size.iter().any(|&v| v == 0 || v > 65536)
            || w.checked_mul(h)? != src.len()
            || nx * ny != dst.len()
        {
            return None;
        }
        let get = |x: usize, y: usize| read(src[y * w + x]);
        if let Some((submit, report)) = self.reduction
            && matches!(filter, MipFilter::Linear | MipFilter::LinearEven)
            && size.iter().all(|&n| n == 1 || n % 2 == 0)
            && nx.div_ceil(8) * ny.div_ceil(8) <= 4096
        {
            let done = self
                .reduce_tiles(submit, size, filter, get, |i, p| dst[i] = store(p))
                .is_some();
            report(done);
            if done {
                return Some(());
            }
            self.reduction = None;
            // Rewrite even the earlier, successfully completed tiles.
        }
        if w == 2 * nx && h == 2 * ny {
            match filter {
                MipFilter::Linear => {
                    const M: u32 = 0x00ff_00ff;
                    for y in 0..ny {
                        let r0 = &src[2 * y * w..2 * y * w + w];
                        let r1 = &src[(2 * y + 1) * w..(2 * y + 1) * w + w];
                        let out = &mut dst[y * nx..y * nx + nx];
                        for x in 0..nx {
                            let p0 = read(r0[2 * x]);
                            let p1 = read(r0[2 * x + 1]);
                            let p2 = read(r1[2 * x]);
                            let p3 = read(r1[2 * x + 1]);
                            let rb = (p0 & M) + (p1 & M) + (p2 & M) + (p3 & M);
                            let ga = ((p0 >> 8) & M)
                                + ((p1 >> 8) & M)
                                + ((p2 >> 8) & M)
                                + ((p3 >> 8) & M);
                            let avg = (((rb + 0x0002_0002) >> 2) & M)
                                | ((((ga + 0x0002_0002) >> 2) & M) << 8);
                            out[x] = store(avg);
                        }
                    }
                    return Some(());
                }
                MipFilter::LinearEven => {
                    const M: u32 = 0x00ff_00ff;
                    const ONE: u32 = 0x0001_0001;
                    for y in 0..ny {
                        let r0 = &src[2 * y * w..2 * y * w + w];
                        let r1 = &src[(2 * y + 1) * w..(2 * y + 1) * w + w];
                        let out = &mut dst[y * nx..y * nx + nx];
                        for x in 0..nx {
                            let p0 = read(r0[2 * x]);
                            let p1 = read(r0[2 * x + 1]);
                            let p2 = read(r1[2 * x]);
                            let p3 = read(r1[2 * x + 1]);
                            let rb = (p0 & M) + (p1 & M) + (p2 & M) + (p3 & M);
                            let ga = ((p0 >> 8) & M)
                                + ((p1 >> 8) & M)
                                + ((p2 >> 8) & M)
                                + ((p3 >> 8) & M);
                            let avg_rb = ((rb + ONE + ((rb >> 2) & ONE)) >> 2) & M;
                            let avg_ga = ((ga + ONE + ((ga >> 2) & ONE)) >> 2) & M;
                            out[x] = store(avg_rb | (avg_ga << 8));
                        }
                    }
                    return Some(());
                }
                MipFilter::Point => {
                    for y in 0..ny {
                        let r = &src[(2 * y + 1) * w..(2 * y + 1) * w + w];
                        let out = &mut dst[y * nx..y * nx + nx];
                        for x in 0..nx {
                            out[x] = r[2 * x + 1];
                        }
                    }
                    return Some(());
                }
                _ => {}
            }
        }
        for y in 0..ny {
            for x in 0..nx {
                let out = &mut dst[y * nx + x];
                if filter == MipFilter::Point {
                    *out = store(get((2 * x + 1) * w / (2 * nx), (2 * y + 1) * h / (2 * ny)));
                    continue;
                }
                // Sample at normalized destination centers. Retain the exact
                // fractional weights for odd dimensions through both axes.
                let axis = |i: usize, n: usize, d: usize| {
                    let p = (2 * i + 1) * n - d;
                    let a = p / (2 * d);
                    (a, (a + 1).min(n - 1), (p % (2 * d)) as u64, (2 * d) as u64)
                };
                let (l, r, s, u) = axis(x, w, nx);
                let (t, b, f, v) = axis(y, h, ny);
                let pixels = [get(l, t), get(r, t), get(l, b), get(r, b)].map(u32::to_le_bytes);
                let avg = core::array::from_fn(|c| {
                    if c < 3 && matches!(filter, MipFilter::Srgb | MipFilter::SrgbEven) {
                        let [a, b, d, e] = pixels.map(|p| crate::srgb::decode(p[c]));
                        let x = s as f32 / u as f32;
                        let y = f as f32 / v as f32;
                        let top = a + (b - a) * x;
                        let bottom = d + (e - d) * x;
                        return crate::srgb::encode(top + (bottom - top) * y);
                    }
                    let [a, b, d, e] = pixels.map(|p| u64::from(p[c]));
                    let sum = (a * (u - s) + b * s) * (v - f) + (d * (u - s) + e * s) * f;
                    let divisor = u * v;
                    let tie = matches!(filter, MipFilter::LinearEven | MipFilter::SrgbEven)
                        && (sum / divisor) & 1 == 0;
                    ((sum + divisor / 2 - u64::from(tie)) / divisor) as u8
                });
                *out = store(u32::from_le_bytes(avg));
            }
        }
        Some(())
    }

    #[inline(never)]
    fn reduce_tiles(
        &mut self,
        submit: Sample,
        size: [usize; 2],
        filter: MipFilter,
        get: impl Fn(usize, usize) -> u32,
        mut put: impl FnMut(usize, u32),
    ) -> Option<()> {
        let [w, h] = size;
        let [nx, ny] = size.map(|n| (n / 2).max(1));
        let mut tile = alloc::vec::Vec::new();
        tile.try_reserve_exact(4096).ok()?;
        tile.resize(4096, 0);
        // The signed Q16 sampler allows a slope of one texel per pixel.
        // Texel pairs straddle integral coordinates at even output lanes.
        let points = [[0, 0], [32 * 256, 0], [0, 32 * 256]];
        let planes = [[65536, 0, 65536], [0, 65536, 65536], [0; 3]];
        for y in (0..ny).step_by(8) {
            for x in (0..nx).step_by(8) {
                let mut texels = [0; 256];
                for (i, p) in texels.iter_mut().enumerate() {
                    *p = get((2 * x + i % 16).min(w - 1), (2 * y + i / 16).min(h - 1));
                }
                let rows = self.accept(submit(points, planes, &texels, &mut tile)?)?;
                for j in 0..8.min(ny - y) {
                    for i in 0..8.min(nx - x) {
                        if rows[2 * j] & (1 << (2 * i)) == 0 {
                            return None;
                        }
                        let mut p = tile[2 * j * 64 + 2 * i];
                        if filter == MipFilter::LinearEven {
                            // Sampler ties round up. A four-byte sum of
                            // 8*k+2 needs the lower, even neighbor instead.
                            let k = 2 * j * 16 + 2 * i;
                            let low = [k, k + 1, k + 16, k + 17].map(|n| texels[n] & 0x07070707);
                            let sum = low.iter().sum::<u32>();
                            for shift in [0, 8, 16, 24] {
                                if (sum >> shift) & 7 == 2 {
                                    p = p.checked_sub(1 << shift)?;
                                }
                            }
                        }
                        put((y + j) * nx + x + i, p);
                    }
                }
            }
        }
        Some(())
    }
}
