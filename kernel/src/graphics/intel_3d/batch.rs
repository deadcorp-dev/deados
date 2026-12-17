//! A bounded list of flat triangles. The input is a kernel snapshot of
//! little-endian data, never a command buffer, shader or GPU address.
use super::{CLEAR, FAR, NEAR, ONE, Probe, SIDE};

mod words;
pub const LIMIT: usize = 20;
const START: u32 = 0x1c0;
// Only single-triangle draws can reuse the tail of the vertex area.
const PROJECT: u32 = 0x480;
const PROGRAM: u32 = 0x580;
const STRIDE: u32 = 128;
// Private to single-face textured submissions. The existing twenty-face
// layout uses this same space only when no sampler is bound.
pub(super) const SAMPLER: u32 = 0x740;
const TEXTURE: u32 = 0x780;
const TEXELS: u32 = 0x800;
const _: () = {
    assert!(START + 48 <= PROJECT && PROJECT + 34 * 16 <= SAMPLER);
    assert!(PROGRAM + 26 * 16 <= SAMPLER);
    assert!(SAMPLER + 64 <= TEXTURE && TEXTURE + 32 <= TEXELS);
    assert!(TEXELS + 16 * 16 * 4 <= 4096);
};
const _: () = {
    assert!(START >= super::CC + 64);
    assert!(START + 48 * LIMIT as u32 <= PROGRAM);
    assert!(PROGRAM + STRIDE * (LIMIT as u32 - 1) + 208 <= 4096);
};

#[derive(Clone, Copy)]
pub struct Batch<'a> {
    tile: Option<u8>,
    faces: &'a [[u16; 8]],
    raster: Option<&'a [[i32; 2]; 3]>,
    planes: Option<&'a [[i32; 3]; 3]>,
    words: Option<words::Map<'a>>,
    keep_alpha: bool,
    truncate: bool,
    texels: Option<(&'a [u32; 256], bool)>,
}

impl core::fmt::Debug for Batch<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Batch")
            .field("index", &self.tile)
            .field("faces", &self.faces.len())
            .finish()
    }
}

fn edge(f: &[u16; 8], i: usize, x: i32, y: i32) -> i32 {
    let j = (i + 1) % 3;
    let a = i32::from(f[2 * i]);
    let b = i32::from(f[2 * i + 1]);
    (i32::from(f[2 * j]) - a) * (y - b) - (i32::from(f[2 * j + 1]) - b) * (x - a)
}

// Exact binary32 for validated geometry and shader coefficients.
// Neither conversion requires enabling floating point in the kernel.
fn position(value: i32) -> u32 {
    fixed(value, 8)
}

fn fixed(value: i32, fraction: u32) -> u32 {
    if value == 0 {
        return 0;
    }
    let n = value.unsigned_abs();
    let bit = n.ilog2();
    let sign = value as u32 & (1 << 31);
    sign | ((127 - fraction + bit) << 23) | ((n << (23 - bit)) & 0x7f_ffff)
}

#[test]
fn signed_positions_match_binary32() {
    for value in -1048576..=1048576 {
        assert_eq!(position(value), (value as f32 / 256.).to_bits());
    }
}

fn cross([ax, ay]: [i32; 2], [bx, by]: [i32; 2], [x, y]: [i32; 2]) -> i64 {
    i64::from(bx - ax) * i64::from(y - ay) - i64::from(by - ay) * i64::from(x - ax)
}

// Q16 texel units, with the center of the first texel at 0.5.
// Linear requests have exact Q8 weights. Keep the two 8-bit fractions
// until the final UNORM conversion, including on clamped edges.
fn sample_texels(data: &[u32; 256], u: i32, v: i32, linear: bool) -> u32 {
    if !linear {
        return data[((v >> 16).clamp(0, 15) * 16 + (u >> 16).clamp(0, 15)) as usize];
    }
    let axis = |q: i32| {
        let c = (q - 32768).clamp(0, 15 * 65536);
        let i = (c >> 16) as usize;
        (i, (i + 1).min(15), ((c as u32) >> 8) & 255)
    };
    let (l, r, x) = axis(u);
    let (t, b, y) = axis(v);
    let t_row = t * 16;
    let b_row = b * 16;
    let p00 = u64::from(data[t_row + l]);
    let p10 = u64::from(data[t_row + r]);
    let p01 = u64::from(data[b_row + l]);
    let p11 = u64::from(data[b_row + r]);
    let split = |p: u64| -> (u64, u64) {
        (
            (p & 0xff) | (((p >> 16) & 0xff) << 32),
            ((p >> 8) & 0xff) | (((p >> 24) & 0xff) << 32),
        )
    };
    let (l00, h00) = split(p00);
    let (l10, h10) = split(p10);
    let (l01, h01) = split(p01);
    let (l11, h11) = split(p11);
    let wx = u64::from(x);
    let iwx = 256 - wx;
    let wy = u64::from(y);
    let iwy = 256 - wy;
    let round = 0x0000_8000_0000_8000u64;
    let lo = (l00 * iwx + l10 * wx) * iwy + (l01 * iwx + l11 * wx) * wy + round;
    let hi = (h00 * iwx + h10 * wx) * iwy + (h01 * iwx + h11 * wx) * wy + round;
    (((lo >> 16) & 0xff)
        | (((hi >> 16) & 0xff) << 8)
        | (((lo >> 48) & 0xff) << 16)
        | (((hi >> 48) & 0xff) << 24)) as u32
}

impl<'a> Batch<'a> {
    /// SNB PRM vol. 2 part 1, 6.3.8. Stay inside the guard band
    /// and maximum edge delta. Clip only with the drawing rectangle.
    pub fn raster(points: &'a [[i32; 2]; 3]) -> Option<Self> {
        const MAX: i32 = 4096 * 256;
        if points.iter().flatten().any(|v| !(-MAX..=MAX).contains(v))
            || cross(points[0], points[1], points[2]) <= 0
        {
            return None;
        }
        Some(Self {
            tile: None,
            faces: &[],
            raster: Some(points),
            planes: None,
            keep_alpha: false,
            truncate: false,
            words: None,
            texels: None,
        })
    }

    pub fn shade(points: &'a [[i32; 2]; 3], planes: &'a [[i32; 3]; 3]) -> Option<Self> {
        let mut batch = Self::raster(points)?;
        // For x,y in 0..64 both products and both sums fit exactly in
        // binary32 (under 192 in Q16). No NaNs, denormals or user code.
        for &[dx, dy, bias] in planes {
            if dx.unsigned_abs() > 65536
                || dy.unsigned_abs() > 65536
                || bias.unsigned_abs() > 1 << 22
            {
                return None;
            }
        }
        batch.planes = Some(planes);
        Some(batch)
    }

    pub fn texture(
        points: &'a [[i32; 2]; 3],
        planes: &'a [[i32; 3]; 3],
        texels: &'a [u32; 256],
        linear: bool,
    ) -> Option<Self> {
        if texels.iter().any(|&v| v >> 24 != 255) {
            return None;
        }
        let mut batch = Self::rgba(points, planes, texels, linear)?;
        batch.keep_alpha = false;
        Some(batch)
    }

    pub fn projected(
        points: &'a [[i32; 2]; 3],
        planes: &'a [[i32; 3]; 3],
        texels: &'a [u32; 256],
    ) -> Option<Self> {
        let mut batch = Self::shade(points, planes)?;
        // Bound the reciprocal even for helper lanes outside triangle coverage.
        let [a, b, c] = planes[2];
        if c + 63 * (a.min(0) + b.min(0)) < 256 || c + 63 * (a.max(0) + b.max(0)) > 1 << 22 {
            return None;
        }
        batch.keep_alpha = true;
        batch.texels = Some((texels, false));
        Some(batch)
    }

    pub fn projected_linear(
        points: &'a [[i32; 2]; 3],
        planes: &'a [[i32; 3]; 3],
        texels: &'a [u32; 256],
        truncate: bool,
    ) -> Option<Self> {
        let mut batch = Self::projected(points, planes, texels)?;
        batch.texels = Some((texels, true));
        batch.truncate = truncate;
        Some(batch)
    }

    pub fn rgba(
        points: &'a [[i32; 2]; 3],
        planes: &'a [[i32; 3]; 3],
        texels: &'a [u32; 256],
        linear: bool,
    ) -> Option<Self> {
        if planes[2] != [0; 3] {
            return None;
        }
        let mut batch = Self::shade(points, planes)?;
        batch.keep_alpha = true;
        if linear && planes.iter().flatten().any(|v| v & 255 != 0) {
            return None;
        }
        batch.texels = Some((texels, linear));
        Some(batch)
    }

    pub fn keeps_alpha(self) -> bool {
        self.keep_alpha
    }

    /// The caller has verified the entire render target against the batch.
    /// Only a match with the clear value is ambiguous. Resolve that case
    /// using the same sample-center rule as the readback verifier.
    pub fn copy_rgba(self, pixels: &[u32], output: &mut [u8]) -> Option<()> {
        if !self.keep_alpha || pixels.len() != 4096 || output.len() != 4096 * 4 + 512 {
            return None;
        }
        let (colors, mask) = output.split_at_mut(4096 * 4);
        if let Some(points) = self.raster {
            let mut row_e = [0i64; 3];
            let mut de_dx = [0i64; 3];
            let mut de_dy = [0i64; 3];
            let mut min_e = [0i64; 3];
            for i in 0..3 {
                let a = points[i];
                let b = points[(i + 1) % 3];
                row_e[i] = cross(a, b, [128, 128]);
                de_dx[i] = -i64::from(b[1] - a[1]) * 256;
                de_dy[i] = i64::from(b[0] - a[0]) * 256;
                min_e[i] = if b[1] < a[1] || (b[1] == a[1] && b[0] > a[0]) {
                    0
                } else {
                    1
                };
            }
            for y in 0..64usize {
                let mut e = row_e;
                let row_px = &pixels[y * 64..(y + 1) * 64];
                let row_out = &mut colors[y * 256..(y + 1) * 256];
                let row_mask = &mut mask[y * 8..(y + 1) * 8];
                for group in 0..8usize {
                    let base = group * 8;
                    let mut bits = 0u8;
                    let dst_group = &mut row_out[base * 4..(base + 8) * 4];
                    for bit in 0..8usize {
                        let px = row_px[base + bit];
                        dst_group[bit * 4..bit * 4 + 4].copy_from_slice(&px.to_le_bytes());
                        if px != CLEAR || (e[0] >= min_e[0] && e[1] >= min_e[1] && e[2] >= min_e[2])
                        {
                            bits |= 1 << bit;
                        }
                        e[0] += de_dx[0];
                        e[1] += de_dx[1];
                        e[2] += de_dx[2];
                    }
                    row_mask[group] = bits;
                }
                row_e[0] += de_dy[0];
                row_e[1] += de_dy[1];
                row_e[2] += de_dy[2];
            }
            return Some(());
        }
        mask.fill(0);
        for (i, (dst, &pixel)) in colors.chunks_exact_mut(4).zip(pixels).enumerate() {
            dst.copy_from_slice(&pixel.to_le_bytes());
            if pixel != CLEAR || self.reference(i).1 == 0 {
                mask[i / 8] |= 1 << (i % 8);
            }
        }
        Some(())
    }

    pub(super) fn textured(self) -> bool {
        self.texels.is_some()
    }

    pub fn shaded(self) -> bool {
        self.planes.is_some() || self.words.is_some()
    }

    pub fn new(tile: u8, faces: &'a [[u16; 8]]) -> Option<Self> {
        if tile >= 4 {
            return None;
        }
        Self::validate(Some(tile), faces)
    }

    pub fn canvas(faces: &'a [[u16; 8]]) -> Option<Self> {
        Self::validate(None, faces)
    }

    fn validate(tile: Option<u8>, faces: &'a [[u16; 8]]) -> Option<Self> {
        if !(1..=LIMIT).contains(&faces.len()) {
            return None;
        }
        for f in faces {
            if f[7] > 0x1ff
                || f[..6].iter().any(|&v| !(1..512).contains(&v))
                || edge(f, 0, i32::from(f[4]), i32::from(f[5])) <= 0
                || (0..3).any(|i| edge(f, i, 4, 4) % 8 == 0)
            {
                return None;
            }
        }
        Some(Self {
            tile,
            faces,
            raster: None,
            planes: None,
            keep_alpha: false,
            truncate: false,
            words: None,
            texels: None,
        })
    }

    pub(super) fn side(self) -> usize {
        if self.tile.is_some() { SIDE } else { SIDE * 2 }
    }

    fn origin(self) -> (i32, i32) {
        let tile = self.tile.unwrap_or(0);
        (i32::from(tile & 1) * 32, i32::from(tile >> 1) * 32)
    }

    // SNB PRM vol. 2 part 1 §6.3.5. Translate the virtual canvas into
    // the same clipped 32x32 rectangle for both color and depth.
    pub(super) fn offset(self) -> u32 {
        let (x, y) = self.origin();
        u32::from(-x as u16) | (u32::from(-y as u16) << 16)
    }

    pub(super) fn reference(self, pixel: usize) -> (u32, usize) {
        self.sample(pixel, 0)
    }

    pub(super) fn for_each_reference<E>(
        self,
        mut visit: impl FnMut(usize, u32, usize) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(points) = self.raster {
            let mut row_e = [0i64; 3];
            let mut de_dx = [0i64; 3];
            let mut de_dy = [0i64; 3];
            let mut min_e = [0i64; 3];
            for i in 0..3 {
                let a = points[i];
                let b = points[(i + 1) % 3];
                row_e[i] = cross(a, b, [128, 128]);
                de_dx[i] = -i64::from(b[1] - a[1]) * 256;
                de_dy[i] = i64::from(b[0] - a[0]) * 256;
                min_e[i] = if b[1] < a[1] || (b[1] == a[1] && b[0] > a[0]) {
                    0
                } else {
                    1
                };
            }
            if let Some(map) = self.words {
                for y in 0..64usize {
                    let mut e = row_e;
                    let base = y * 64;
                    for x in 0..64usize {
                        let pixel = base + x;
                        if e[0] >= min_e[0] && e[1] >= min_e[1] && e[2] >= min_e[2] {
                            visit(pixel, map.apply(pixel), 0)?;
                        } else {
                            visit(pixel, CLEAR, 2)?;
                        }
                        e[0] += de_dx[0];
                        e[1] += de_dx[1];
                        e[2] += de_dx[2];
                    }
                    row_e[0] += de_dy[0];
                    row_e[1] += de_dy[1];
                    row_e[2] += de_dy[2];
                }
                return Ok(());
            }
            if let Some(planes) = self.planes {
                let [p0, p1, p2] = *planes;
                let mut row_p = [p0[2], p1[2], p2[2]];
                if let Some((texture, linear)) = self.texels {
                    let alpha_mask = if self.keep_alpha { u32::MAX } else { 0xffffff };
                    let truncate = self.truncate;
                    for y in 0..64usize {
                        let mut e = row_e;
                        let mut p = row_p;
                        let base = y * 64;
                        for x in 0..64usize {
                            if e[0] >= min_e[0] && e[1] >= min_e[1] && e[2] >= min_e[2] {
                                let [u, v, q] = p;
                                let bgra = if q > 0 && linear {
                                    let bias = if truncate { 0 } else { q / 2 };
                                    let q64 = i64::from(q);
                                    let b64 = i64::from(bias);
                                    let uq = ((i64::from(u.clamp(0, 16 * q)) * 256 + b64) / q64)
                                        as i32
                                        * 256;
                                    let vq = ((i64::from(v.clamp(0, 16 * q)) * 256 + b64) / q64)
                                        as i32
                                        * 256;
                                    sample_texels(texture, uq, vq, true)
                                } else if q > 0 {
                                    let ux = u.div_euclid(q).clamp(0, 15) as usize;
                                    let vy = v.div_euclid(q).clamp(0, 15) as usize;
                                    texture[vy * 16 + ux]
                                } else {
                                    sample_texels(texture, u, v, linear)
                                };
                                visit(base + x, bgra & alpha_mask, 0)?;
                            } else {
                                visit(base + x, CLEAR, 2)?;
                            }
                            e[0] += de_dx[0];
                            e[1] += de_dx[1];
                            e[2] += de_dx[2];
                            p[0] += p0[0];
                            p[1] += p1[0];
                            p[2] += p2[0];
                        }
                        row_e[0] += de_dy[0];
                        row_e[1] += de_dy[1];
                        row_e[2] += de_dy[2];
                        row_p[0] += p0[1];
                        row_p[1] += p1[1];
                        row_p[2] += p2[1];
                    }
                    return Ok(());
                }
                for y in 0..64usize {
                    let mut e = row_e;
                    let mut p = row_p;
                    let base = y * 64;
                    for x in 0..64usize {
                        if e[0] >= min_e[0] && e[1] >= min_e[1] && e[2] >= min_e[2] {
                            let r = ((p[0].clamp(0, 65536) * 255 + 32768) >> 16) as u32;
                            let g = ((p[1].clamp(0, 65536) * 255 + 32768) >> 16) as u32;
                            let b = ((p[2].clamp(0, 65536) * 255 + 32768) >> 16) as u32;
                            visit(base + x, (r << 16) | (g << 8) | b, 0)?;
                        } else {
                            visit(base + x, CLEAR, 2)?;
                        }
                        e[0] += de_dx[0];
                        e[1] += de_dx[1];
                        e[2] += de_dx[2];
                        p[0] += p0[0];
                        p[1] += p1[0];
                        p[2] += p2[0];
                    }
                    row_e[0] += de_dy[0];
                    row_e[1] += de_dy[1];
                    row_e[2] += de_dy[2];
                    row_p[0] += p0[1];
                    row_p[1] += p1[1];
                    row_p[2] += p2[1];
                }
                return Ok(());
            }
            for y in 0..64usize {
                let mut e = row_e;
                let base = y * 64;
                for x in 0..64usize {
                    if e[0] >= min_e[0] && e[1] >= min_e[1] && e[2] >= min_e[2] {
                        visit(base + x, 0xffff_0000, 0)?;
                    } else {
                        visit(base + x, CLEAR, 2)?;
                    }
                    e[0] += de_dx[0];
                    e[1] += de_dx[1];
                    e[2] += de_dx[2];
                }
                row_e[0] += de_dy[0];
                row_e[1] += de_dy[1];
                row_e[2] += de_dy[2];
            }
            return Ok(());
        }

        let side = self.side();
        let (ox, oy) = self.origin();
        let x0 = ox * 8 + 4;
        let y0 = oy * 8 + 4;
        let n = self.faces.len();
        let mut row_e = [[0i32; 3]; LIMIT];
        let mut ex = [[0i32; 3]; LIMIT];
        let mut ey = [[0i32; 3]; LIMIT];
        let mut colors = [0u32; LIMIT];
        let mut layers = [0usize; LIMIT];
        for (idx, f) in self.faces.iter().enumerate() {
            colors[idx] = 0xff00_0000 | (u32::from(f[6]) << 8) | u32::from(f[7] & 255);
            layers[idx] = usize::from(f[7] >> 8);
            for i in 0..3 {
                let j = (i + 1) % 3;
                let ax = i32::from(f[2 * i]);
                let ay = i32::from(f[2 * i + 1]);
                let bx = i32::from(f[2 * j]);
                let by = i32::from(f[2 * j + 1]);
                row_e[idx][i] = (bx - ax) * (y0 - ay) - (by - ay) * (x0 - ax);
                ex[idx][i] = -(by - ay) * 8;
                ey[idx][i] = (bx - ax) * 8;
            }
        }
        for y in 0..side {
            let mut cur_e = row_e;
            let base = y * side;
            for x in 0..side {
                let mut best_color = CLEAR;
                let mut best_layer = 2usize;
                for idx in 0..n {
                    let e = cur_e[idx];
                    cur_e[idx][0] = e[0] + ex[idx][0];
                    cur_e[idx][1] = e[1] + ex[idx][1];
                    cur_e[idx][2] = e[2] + ex[idx][2];
                    let layer = layers[idx];
                    if layer < best_layer && e[0] > 0 && e[1] > 0 && e[2] > 0 {
                        best_color = colors[idx];
                        best_layer = layer;
                    }
                }
                visit(base + x, best_color, best_layer)?;
            }
            for idx in 0..n {
                row_e[idx][0] += ey[idx][0];
                row_e[idx][1] += ey[idx][1];
                row_e[idx][2] += ey[idx][2];
            }
        }
        Ok(())
    }

    pub(super) fn far_color(self, pixel: usize) -> Option<u32> {
        let (rgba, layer) = self.sample(pixel, 1);
        (layer == 1).then_some(rgba)
    }

    fn sample(self, pixel: usize, first_layer: usize) -> (u32, usize) {
        if let Some(points) = self.raster {
            let center = [
                (pixel % 64) as i32 * 256 + 128,
                (pixel / 64) as i32 * 256 + 128,
            ];
            // Pixel centers on a shared edge belong to exactly one face.
            return if first_layer == 0
                && (0..3).all(|i| {
                    let a = points[i];
                    let b = points[(i + 1) % 3];
                    let e = cross(a, b, center);
                    e > 0 || e == 0 && (b[1] < a[1] || b[1] == a[1] && b[0] > a[0])
                }) {
                if let Some(map) = self.words {
                    return (map.apply(pixel), 0);
                }
                let color = if let Some(planes) = self.planes {
                    if let Some((texture, linear)) = self.texels {
                        let [u, v, q] = planes.map(|[dx, dy, k]| {
                            k + dx * (pixel % 64) as i32 + dy * (pixel / 64) as i32
                        });
                        let bgra = if q > 0 && linear {
                            // Exact rational division for the independent readback
                            // check. Clamp before multiplying to stay within i32.
                            let coord = |n: i32| {
                                let bias = if self.truncate { 0 } else { q / 2 };
                                let scaled = i64::from(n.clamp(0, 16 * q)) * 256 + i64::from(bias);
                                (scaled / i64::from(q)) as i32 * 256
                            };
                            sample_texels(texture, coord(u), coord(v), true)
                        } else if q > 0 {
                            let coord = |n: i32| n.div_euclid(q).clamp(0, 15) as usize;
                            texture[coord(v) * 16 + coord(u)]
                        } else {
                            sample_texels(texture, u, v, linear)
                        };
                        return (
                            if self.keep_alpha {
                                bgra
                            } else {
                                bgra & 0xffffff
                            },
                            0,
                        );
                    }
                    let [r, g, b] = planes.map(|[dx, dy, bias]| {
                        let value = bias + dx * (pixel % 64) as i32 + dy * (pixel / 64) as i32;
                        ((value.clamp(0, 65536) * 255 + 32768) >> 16) as u8
                    });
                    u32::from_be_bytes([0, r, g, b])
                } else {
                    0xffff_0000
                };
                (color, 0)
            } else {
                (CLEAR, 2)
            };
        }
        let (ox, oy) = self.origin();
        let x = (ox + (pixel % self.side()) as i32) * 8 + 4;
        let y = (oy + (pixel / self.side()) as i32) * 8 + 4;
        let mut result = (CLEAR, 2);
        for f in self.faces {
            let layer = usize::from(f[7] >> 8);
            if layer >= first_layer && layer < result.1 && (0..3).all(|i| edge(f, i, x, y) > 0) {
                result = (
                    0xff00_0000 | (u32::from(f[6]) << 8) | u32::from(f[7] & 255),
                    layer,
                );
                if layer == first_layer {
                    break;
                }
            }
        }
        result
    }

    pub(super) fn setup(self, probe: &mut Probe) {
        if let Some(points) = self.raster {
            for (i, &[x, y]) in points.iter().enumerate() {
                probe.data(
                    START + i as u32 * 16,
                    &[position(x), position(y), NEAR, ONE],
                );
            }
            if let Some((texels, linear)) = self.texels {
                // SNB PRM vol. 4 part 1, 2.11.3.1.1. OGL LOD preclamp,
                // no mipmapping, XYZ clamp and normalized coordinates. For
                // linear min/mag, bits 18:15 control rounding of U and V.
                let (filters, rounding) = if linear {
                    (
                        (1 << 14) | (1 << 17),
                        if self.truncate { 0 } else { 0b111100 << 13 },
                    )
                } else {
                    (0, 0)
                };
                probe.data(SAMPLER, &[(1 << 28) | filters, 0x92, 0, rounding]);
                probe.data(super::TABLE + 4, &[TEXTURE]);
                probe.data(
                    TEXTURE,
                    &[0x2300_0000, 0, (15 << 19) | (15 << 6), 63 << 3, 0, 0],
                );
                probe.patch(
                    super::Object::State,
                    (TEXTURE / 4 + 1) as usize,
                    super::Object::State,
                    TEXELS,
                );
                if self.words.is_none_or(|map| !map.paired()) {
                    probe.data(TEXELS, texels);
                }
            }
            if let Some(map) = self.words {
                map.emit(probe);
            } else if let Some(planes) = self.planes {
                affine(probe, planes, self.textured(), self.keep_alpha);
            } else {
                probe.shader(PROGRAM, [ONE, 0, 0, ONE]);
            }
            return;
        }
        const XY: [u32; 512] = {
            let mut a = [0; 512];
            let mut i = 0;
            while i < a.len() {
                a[i] = (i as f32 / 8.).to_bits();
                i += 1;
            }
            a
        };
        for (i, f) in self.faces.iter().enumerate() {
            let z = if f[7] & 256 == 0 { NEAR } else { FAR };
            for v in 0..3 {
                probe.data(
                    START + (i * 3 + v) as u32 * 16,
                    &[XY[f[v * 2] as usize], XY[f[v * 2 + 1] as usize], z, ONE],
                );
            }
            let [r, g] = f[6].to_be_bytes();
            let b = f[7] as u8;
            probe.shader(
                PROGRAM + i as u32 * STRIDE,
                [r, g, b, 255].map(|c| UNORM[c as usize]),
            );
        }
    }

    pub(super) fn emit(self, probe: &mut Probe) {
        if self.raster.is_some() {
            probe.buffer(START, 1);
            let projected = self.textured() && self.planes.is_some_and(|p| p[2] != [0; 3]);
            probe.draw(
                if self.words.is_some() {
                    words::PROGRAM
                } else if projected {
                    PROJECT
                } else {
                    PROGRAM
                },
                0,
                self.textured(),
            );
            return;
        }
        probe.buffer(START, self.faces.len() as u32);
        // Opaque LESS, depth writes enabled. Draw near samples first to
        // avoid replacing far colors at overlaps. Preserve submission order
        // within each layer, including ties. Keep the original shader indices.
        let mut near = false;
        for layer in [0, 1] {
            for (i, face) in self.faces.iter().enumerate() {
                if face[7] >> 8 != layer {
                    continue;
                }
                if layer == 1 && near {
                    // SNB PRM vol. 2 part 1, 1.7.4.2.3. Stall once between
                    // the layers, separately from the end-of-batch flush.
                    probe.pipe(super::CS_STALL | super::SCOREBOARD);
                }
                near = layer == 0;
                probe.draw(PROGRAM + i as u32 * STRIDE, i as u32, false);
            }
        }
    }
}

// SNB PRM vol. 2 part 1, WM thread payload R1.2..R1.5, and
// vol. 4 part 2, align1 regioning, packed V immediates and SIMD16.
// Both programs have fixed instructions and bounded immediate floats.
fn positions(probe: &mut Probe, base: u32) {
    // Expand four 2x2 subspan origins to sixteen UW pixel positions.
    // The packed nibble offsets are repeated in the upper half.
    probe.data(base, &[0x0080_0040, 0x2040_6d29, 0x0048_0028, 0x1010_1010]);
    probe.data(
        base + 16,
        &[0x0080_0040, 0x2060_6d29, 0x0048_002a, 0x1100_1100],
    );
    // Convert coordinates to floats in GRFs 4:5 and 6:7.
    probe.data(base + 32, &[0x0080_0001, 0x2080_013d, 0x008d_0040, 0]);
    probe.data(base + 48, &[0x0080_0001, 0x20c0_013d, 0x008d_0060, 0]);
}
fn affine(probe: &mut Probe, planes: &[[i32; 3]; 3], texture: bool, keep_alpha: bool) {
    let projected = texture && planes[2] != [0; 3];
    let base = if projected { PROJECT } else { PROGRAM };
    positions(probe, base);
    let add = if texture { 0x0080_0040 } else { 0x8080_0040 };
    for (i, &[dx, dy, bias]) in planes
        .iter()
        .take(if texture && !projected { 2 } else { 3 })
        .enumerate()
    {
        let start = base + 64 + i as u32 * 64;
        // SNB PRM vol. 4 part 1, 2.12.1. Sample uses normalized
        // coordinates on a 2D surface. Divide the two texel planes
        // by 16 exactly. Leave reciprocal W and color unscaled.
        let fraction = if texture && i < 2 { 20 } else { 16 };
        probe.data(
            start,
            &[0x0080_0041, 0x2100_7fbd, 0x008d_0080, fixed(dx, fraction)],
        );
        probe.data(
            start + 16,
            &[0x0080_0041, 0x2140_7fbd, 0x008d_00c0, fixed(dy, fraction)],
        );
        probe.data(
            start + 32,
            &[0x0080_0040, 0x2100_77bd, 0x008d_0100, 0x008d_0140],
        );
        probe.data(
            start + 48,
            &[
                add,
                (if projected { 0x2280_7fbd } else { 0x2040_7fbe }) + ((i as u32) << 22),
                0x008d_0100,
                fixed(bias, fraction),
            ],
        );
    }
    let base = if projected {
        // SNB PRM vol. 4 part 2, MATH INV takes SIMD8 operands. Select
        // quarters 1Q/2Q, then multiply U/W and V/W by W in SIMD16.
        probe.data(
            base + 256,
            &[
                0x0160_0038,
                0x2340_73bd,
                0x008d_0300,
                0,
                0x0160_1038,
                0x2360_73bd,
                0x008d_0320,
                0,
                0x0080_0041,
                0x2040_77be,
                0x008d_0280,
                0x008d_0340,
                0x0080_0041,
                0x2080_77be,
                0x008d_02c0,
                0x008d_0340,
            ],
        );
        base + 128
    } else {
        base
    };
    if texture {
        // SNB PRM vol. 4 part 1, 2.12.1 and 2.12.2. SIMD16 sample
        // using m2:m5 for U,V, no header, BTI 1. RGBA returns in g12:g19.
        probe.data(base + 192, &[0x0280_0031, 0x2180_0cdd, 0x40, 0x0882_0001]);
        for i in 0..3 {
            probe.data(
                base + 208 + i * 16,
                &[
                    0x0080_0001,
                    0x2040_03be + (i << 22),
                    0x008d_0180 + i * 64,
                    0,
                ],
            );
        }
    }
    if keep_alpha {
        // Fourth sampler channel g18:g19 to RT alpha m8:m9.
        probe.data(base + 256, &[0x0080_0001, 0x2100_03be, 0x008d_0240, 0]);
    } else {
        // Older requests use zero alpha as their coverage marker.
        probe.data(base + 256, &[0x0080_0001, 0x2100_03fe, 0, 0]);
    }
    probe.data(base + 272, &[0x0580_0031, 0x2000_1cc8, 64, 0x9001_9000]);
    for i in 0..8 {
        probe.data(base + 288 + i * 16, &[0x7e, 0, 0, 0]);
    }
}

pub(super) const UNORM: [u32; 256] = {
    let mut a = [0; 256];
    let mut i = 0;
    while i < a.len() {
        a[i] = (i as f32 / 255.).to_bits();
        i += 1;
    }
    a
};
