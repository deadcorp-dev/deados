//! CPU model of the fixed probe only. Decode the relocated addresses and
//! the fields that affect this scene. This cannot model GT caches or timing.
use super::{Backing, Error, ONE, PAGE, Page, Plan, START, TAIL, WORDS, y_word};
use Error::{Packet, Shader, State, Translation};

fn data(page: &Page, bytes: u32, alignment: u32, count: usize) -> Result<&[u32], Error> {
    if bytes % alignment != 0 {
        return Err(State);
    }
    let i = (bytes / 4) as usize;
    page.get(i..i + count).ok_or(State)
}

// Decode signed binary32 screen coordinates in 1/256 pixel units without FP.
fn coordinate(bits: u32) -> Result<i64, Error> {
    if bits == 0 {
        return Ok(0);
    }
    let exponent = (bits >> 23) & 255;
    if !(119..=139).contains(&exponent) {
        return Err(State);
    }
    let mantissa = (1 << 23) | (bits & 0x7f_ffff);
    let shift = 142 - exponent;
    let value = mantissa >> shift;
    if value > 4096 * 256 || value << shift != mantissa {
        return Err(State);
    }
    Ok(if bits >> 31 == 0 {
        i64::from(value)
    } else {
        -i64::from(value)
    })
}

fn solid(program: &[u32]) -> Result<u32, Error> {
    let mut rgba = 0;
    for (i, shift) in [16, 8, 0, 24].into_iter().enumerate() {
        let op = &program[i * 4..i * 4 + 4];
        if op[..3] != [0x0080_0001, 0x2040_03fe + ((i as u32) << 22), 0] {
            return Err(Shader);
        }
        let channel = super::super::batch::UNORM
            .binary_search(&op[3])
            .map_err(|_| Shader)?;
        rgba |= (channel as u32) << shift;
    }
    if program[16..] != [0x0580_0031, 0x2000_1cc8, 64, 0x9001_9000] {
        return Err(Shader);
    }
    Ok(rgba)
}

mod words;
enum Pixel<'a> {
    Words(words::Program<'a>),
    Project([[i64; 3]; 3], &'a [u32], bool, bool),
    Texture([[i64; 3]; 2], &'a [u32], bool, u32),
    Constant(u32),
    Affine([[i64; 3]; 3]),
}

impl<'a> Pixel<'a> {
    fn decode(
        state: &Page,
        offset: u32,
        texture: Option<(&'a [u32], bool)>,
    ) -> Result<Self, Error> {
        let p = data(state, offset, 64, 20)?;
        if p[0] != 0x0080_0040 {
            if texture.is_some() {
                return Err(Shader);
            }
            return solid(p).map(Self::Constant);
        }
        let projected = offset == 0x480;
        if projected && texture.is_none() {
            return Err(Shader);
        }
        let p = data(state, offset, 64, if projected { 104 } else { 72 })?;
        let tail = &p[if projected { 80 } else { 48 }..];
        // Validate the payload source, lane order, register regions, message
        // destination, saturation and EOT before simulating arithmetic.
        if p[..16]
            != [
                0x00800040, 0x20406d29, 0x00480028, 0x10101010, 0x00800040, 0x20606d29, 0x0048002a,
                0x11001100, 0x00800001, 0x2080013d, 0x008d0040, 0, 0x00800001, 0x20c0013d,
                0x008d0060, 0,
            ]
            || tail[20..] != [0x05800031, 0x20001cc8, 64, 0x90019000]
        {
            return Err(Shader);
        }
        let mask = match &tail[16..20] {
            [0x00800001, 0x210003fe, 0, 0] => 0x00ff_ffff,
            [0x00800001, 0x210003be, 0x008d0240, 0] if texture.is_some() => u32::MAX,
            _ => return Err(Shader),
        };
        let mut planes = [[0; 3]; 3];
        let add = if texture.is_some() {
            0x00800040
        } else {
            0x80800040
        };
        let count = if texture.is_some() && !projected {
            2
        } else {
            3
        };
        for (i, dst) in (if projected {
            [0x22807fbd, 0x22c07fbd, 0x23007fbd]
        } else {
            [0x20407fbe, 0x20807fbe, 0x20c07fbe]
        })
        .into_iter()
        .take(count)
        .enumerate()
        {
            let op = &p[16 + i * 16..];
            if op[..3] != [0x00800041, 0x21007fbd, 0x008d0080]
                || op[4..7] != [0x00800041, 0x21407fbd, 0x008d00c0]
                || op[8..15]
                    != [
                        0x00800040, 0x210077bd, 0x008d0100, 0x008d0140, add, dst, 0x008d0100,
                    ]
            {
                return Err(Shader);
            }
            // Recover texel units from normalized U,V for a 16x16 surface.
            let scale = if texture.is_some() && i < 2 { 4 } else { 0 };
            planes[i] = [
                coefficient(op[3], 1 << 16, scale)?,
                coefficient(op[7], 1 << 16, scale)?,
                coefficient(op[15], 1 << 22, scale)?,
            ];
        }
        if let Some((texels, linear)) = texture {
            if tail[..16]
                != [
                    0x02800031, 0x21800cdd, 0x40, 0x08820001, 0x00800001, 0x204003be, 0x008d0180,
                    0, 0x00800001, 0x208003be, 0x008d01c0, 0, 0x00800001, 0x20c003be, 0x008d0200,
                    0,
                ]
            {
                return Err(Shader);
            }
            if linear && !projected && planes.iter().flatten().any(|v| v % 256 != 0) {
                return Err(Shader);
            }
            if projected {
                if mask != u32::MAX
                    || p[64..80]
                        != [
                            0x01600038, 0x234073bd, 0x008d0300, 0, 0x01601038, 0x236073bd,
                            0x008d0320, 0, 0x00800041, 0x204077be, 0x008d0280, 0x008d0340,
                            0x00800041, 0x208077be, 0x008d02c0, 0x008d0340,
                        ]
                {
                    return Err(Shader);
                }
                let [a, b, k] = planes[2];
                if [k, k + 63 * a, k + 63 * b, k + 63 * (a + b)]
                    .iter()
                    .any(|q| !(256..=4194304).contains(q))
                {
                    return Err(Shader);
                }
                let round = data(state, 0x740, 32, 4)?[3] != 0;
                return Ok(Self::Project(planes, texels, linear, round));
            }
            return Ok(Self::Texture([planes[0], planes[1]], texels, linear, mask));
        }
        Ok(Self::Affine(planes))
    }

    fn color(&self, x: i64, y: i64) -> u32 {
        match self {
            Self::Constant(v) => *v,
            Self::Words(map) => map.run(x as u32, y as u32),
            Self::Project(planes, texels, linear, round) => {
                let [u, v, q] = planes.map(|[a, b, k]| (a * x + b * y + k) as f32 / 65536.);
                let w = 1. / q;
                if *linear {
                    // Simulate the EU reciprocal and multiplies before the
                    // sampler converts each coordinate to eight fractional bits.
                    let snap = |n: f32| {
                        ((n * w).clamp(0., 16.) * 256. + if *round { 0.5 } else { 0. }) as i64 * 256
                            - 32768
                    };
                    bilinear(texels, snap(u), snap(v))
                } else {
                    texels[(v * w).clamp(0., 15.) as usize * 16 + (u * w).clamp(0., 15.) as usize]
                }
            }
            Self::Texture(uv, texels, true, mask) => {
                // Independent four-tap reconstruction in signed Q16.
                let [u, v] = uv.map(|[a, b, c]| a * x + b * y + c - 32768);
                bilinear(texels, u, v) & *mask
            }
            Self::Texture(uv, texels, false, mask) => {
                let [u, v] =
                    uv.map(|[a, b, c]| (a * x + b * y + c).div_euclid(65536).clamp(0, 15) as usize);
                texels[16 * v + u] & *mask
            }
            Self::Affine(rgb) => rgb.iter().fold(0, |packed, &[dx, dy, k]| {
                let sum = x * dx + y * dy + k;
                let v = (sum.clamp(0, 65536) * 510 / 65536 + 1) / 2;
                (packed << 8) | v as u32
            }),
        }
    }
}

fn bilinear(texels: &[u32], u: i64, v: i64) -> u32 {
    let mut channels = [0i64; 4];
    for j in 0..2 {
        for i in 0..2 {
            let tap = |q: i64, offset: i64| {
                let index = q.div_euclid(65536) + offset;
                (
                    index.clamp(0, 15) as usize,
                    65536 - (index * 65536 - q).abs(),
                )
            };
            let (col, wx) = tap(u, i);
            let (row, wy) = tap(v, j);
            let [a, r, g, b] = texels[row * 16 + col].to_be_bytes();
            for (dst, c) in channels.iter_mut().zip([a, r, g, b]) {
                *dst += i64::from(c) * wx * wy;
            }
        }
    }
    channels
        .into_iter()
        .fold(0, |s, v| (s << 8) | ((v + (1 << 31)) >> 32) as u32)
}

fn coefficient(bits: u32, max: i64, scale: u32) -> Result<i64, Error> {
    if bits == 0 {
        return Ok(0);
    }
    let e = ((bits >> 23) & 255) + scale;
    if !(111..=133).contains(&e) {
        return Err(Shader);
    }
    let significand = i64::from((bits & 0x7fffff) | 0x800000);
    let unit = 1i64 << (134 - e);
    let q = significand / unit;
    if q > max || q * unit != significand {
        return Err(Shader);
    }
    Ok(if bits >> 31 == 0 { q } else { -q })
}

fn draw(
    vertices: &[u32],
    offset: [i32; 2],
    shader: Pixel<'_>,
    less: bool,
    color: &mut [u32],
    depth: &mut [u32],
) -> Result<(), Error> {
    let mut points = [(0, 0); 3];
    let z = vertices[2];
    for (point, v) in points.iter_mut().zip(vertices.chunks_exact(4)) {
        if v[3] != ONE || v[2] != z || z > ONE {
            return Err(State);
        }
        *point = (
            coordinate(v[0])? + i64::from(offset[0]) * 256,
            coordinate(v[1])? + i64::from(offset[1]) * 256,
        );
    }
    let side = if color.len() == WORDS { 32 } else { 64 };
    let side_i = side as i64;
    let min_x = points[0].0.min(points[1].0).min(points[2].0);
    let max_x = points[0].0.max(points[1].0).max(points[2].0);
    let min_y = points[0].1.min(points[1].1).min(points[2].1);
    let max_y = points[0].1.max(points[1].1).max(points[2].1);
    let x0 = ((min_x - 128).div_euclid(256)).clamp(0, side_i) as usize;
    let x1 = ((max_x - 128).div_euclid(256) + 1).clamp(0, side_i) as usize;
    let y0 = ((min_y - 128).div_euclid(256)).clamp(0, side_i) as usize;
    let y1 = ((max_y - 128).div_euclid(256) + 1).clamp(0, side_i) as usize;
    if x0 >= x1 || y0 >= y1 {
        return Ok(());
    }
    let sx0 = 256 * x0 as i64 + 128;
    let sy0 = 256 * y0 as i64 + 128;
    let mut row_e = [0i64; 3];
    let mut de_dx = [0i64; 3];
    let mut de_dy = [0i64; 3];
    for i in 0..3 {
        let (a, b) = points[i];
        let (c, d) = points[(i + 1) % 3];
        let bias = i64::from(d > b || d == b && c < a);
        row_e[i] = (sy0 - b) * (c - a) - (sx0 - a) * (d - b) - bias;
        de_dx[i] = -(d - b) * 256;
        de_dy[i] = (c - a) * 256;
    }
    for y in y0..y1 {
        let mut e = row_e;
        let row_base = y * side;
        for x in x0..x1 {
            if e[0] >= 0 && e[1] >= 0 && e[2] >= 0 {
                let pixel = row_base + x;
                // Positive finite float bits preserve depth order.
                let stored = &mut depth[y_word(pixel, side)];
                if !less || z < *stored {
                    color[pixel] = shader.color(x as i64, y as i64);
                    if less {
                        *stored = z;
                    }
                }
            }
            e[0] += de_dx[0];
            e[1] += de_dx[1];
            e[2] += de_dx[2];
        }
        row_e[0] += de_dy[0];
        row_e[1] += de_dy[1];
        row_e[2] += de_dy[2];
    }
    Ok(())
}

impl<const P: usize> Plan<P> {
    pub(in crate::graphics) fn replay<const N: usize>(
        &self,
        b: &mut Backing<N>,
        used: usize,
    ) -> Result<(), Error> {
        if N != Self::PIXELS {
            return Err(Translation);
        }
        // Decode the two permitted packet layouts independently of Probe.
        let pixels = match b.state[super::super::RT as usize / 4 + 2] {
            0x00f8_07c0 => WORDS,
            0x01f8_0fc0 if N == 4 * WORDS => N,
            _ => return Err(State),
        };
        let (pitch, dimensions, rectangle) = if pixels == WORDS {
            (0x7f, 0x00f8_07c0, 0x001f_001f)
        } else {
            (0xff, 0x01f8_0fc0, 0x003f_003f)
        };
        // Include all trailing pages and guards, even on a sparse draw.
        for group in 2..5 {
            for page in Self::OFFSETS[group]..Self::OFFSETS[group + 1] {
                let address = self.bases[group] + (page - Self::OFFSETS[group]) as u32 * PAGE;
                self.resolve(address, page)?;
            }
        }
        if used > WORDS
            || used % 2 != 0
            || b.ring[START] != super::BATCH_START
            || !super::all_equal(&b.ring[..START], 0)
            || !super::all_equal(&b.ring[TAIL as usize / 4..], 0)
        {
            return Err(Error::Ring);
        }
        let batch = b.ring[START + 1];
        if self.resolve(self.bases[0], 0)? != 0
            || self.resolve(self.bases[0] + PAGE, 1)? != 0
            || self.resolve(batch, 2)? != 0
            || self.resolve(batch + PAGE, 3)? != 0
        {
            return Err(Translation);
        }
        let mut stream = &b.batch[..used];
        let mut vertices = None;
        let mut offset = None;
        let mut count = 0;
        let mut seen = 0u32;
        let mut less = None;
        let mut shader = None;
        let mut draws = 0;
        let mut writes = 0;
        let mut base_set = false;
        let mut depth_set = false;
        let mut color_set = false;
        let mut integer = false;
        let mut texture_invalidated = false;
        let mut sampler = None;
        let mut binding = None;
        let mut flushed = false;
        while let Some(&h) = stream.first() {
            if h == super::super::END {
                return if matches!(stream.len(), 1 | 2)
                    && stream.get(1).is_none_or(|&v| v == 0)
                    && draws == count
                    && count != 0
                    && writes == 4
                    && flushed
                {
                    Ok(())
                } else {
                    Err(Packet)
                };
            }
            let n = if h == 0x6904_0000 {
                1
            } else {
                (h & 255) as usize + 2
            };
            let (p, rest) = stream.split_at_checked(n).ok_or(Packet)?;
            stream = rest;
            match h {
                0x7a00_0003 if p[1] == 1 << 14 => {
                    let offset = self.resolve(p[2], P - 2)?;
                    if writes >= 4 || offset != writes * 64 + 4 || (writes == 3 && !flushed) {
                        return Err(Packet);
                    }
                    let word = (offset - 4) / 4;
                    b.sync[word..word + 2].copy_from_slice(&p[3..5]);
                    writes += 1;
                }
                0x7a00_0003 => {
                    if !base_set && p[1] & (1 << 10) != 0 {
                        texture_invalidated = true;
                    }
                    if draws == count && count != 0 && writes == 3 && p[1] == 0x0010_1001 {
                        flushed = true;
                    }
                }
                0x6101_0008 => {
                    for i in [2, 3, 5] {
                        if self.resolve(p[i], 3)? != 1 {
                            return Err(Translation);
                        }
                    }
                    base_set = true;
                }
                0x7905_0005 => {
                    if self.resolve(p[2], Self::OFFSETS[3])? != 0
                        || p[1] != (0x2c04_0000 | pitch)
                        || p[3] != dimensions
                    {
                        return Err(State);
                    }
                    depth_set = true;
                }
                0x780e_0002 if base_set && p[2] & 1 == 1 => {
                    less = Some(match data(&b.state, p[2] & !1, 64, 3)? {
                        [0, 0, 0x9400_0000] => true,
                        [0, 0, 0] => false,
                        _ => return Err(State),
                    });
                }
                0x7801_1002 if base_set => {
                    let table = data(&b.state, p[3], 32, 2)?;
                    binding = Some(table[1]);
                    let rt = data(&b.state, table[0], 32, 6)?;
                    integer = rt[0] == 0x235c0000;
                    if self.resolve(rt[1], 4)? != 0
                        || !integer && rt[0] != 0x2300_0000
                        || rt[2..] != [dimensions, pitch << 3, 0, 0]
                    {
                        return Err(State);
                    }
                    color_set = true;
                }
                0x7900_0002 if p[1..3] == [0, rectangle] => {
                    let xy = [i32::from(p[3] as i16), i32::from((p[3] >> 16) as i16)];
                    if (pixels != WORDS && p[3] != 0) || xy.iter().any(|&v| !matches!(v, 0 | -32)) {
                        return Err(State);
                    }
                    offset = Some(xy);
                }
                0x7808_0003 if p[1] == 16 && vertices.is_none() => {
                    let start = self.resolve(p[2], 3)?;
                    let len = (self.resolve(p[3], 3)? + 1)
                        .checked_sub(start)
                        .ok_or(State)?;
                    count = len / 48;
                    if len % 48 != 0 || !(1..=20).contains(&count) {
                        return Err(State);
                    }
                    vertices = Some(data(&b.state, start as u32, 16, len / 4)?);
                }
                0x7802_1002 if base_set && p[1..3] == [0, 0] => sampler = Some(p[3]),
                0x7814_0007 if base_set && p[5] & 0x80007 == 0x80002 => {
                    let texels = match (p[2], sampler, binding) {
                        (0x00040000, Some(0), Some(0)) => None,
                        (0x08080000, Some(0x740), Some(0x780))
                            if texture_invalidated && pixels == 4096 =>
                        {
                            let linear = match data(&b.state, 0x740, 32, 4)? {
                                [0x10000000, 0x92, 0, 0] => false,
                                [0x10024000, 0x92, 0, 0x78000] => true,
                                [0x10024000, 0x92, 0, 0] if p[1] == 0x480 => true,
                                _ => return Err(State),
                            };
                            let t = data(&b.state, 0x780, 32, 6)?;
                            let width = match (integer, t[0], t[3]) {
                                (false, 0x23000000, 0x1f8) | (true, 0x235c0000, 0x1f8) => 256,
                                (true, 0x221c0000, 0x3f8) => 512,
                                _ => return Err(State),
                            };
                            if self.resolve(t[1], 3)? != 0x800
                                || t[2] != 0x007803c0
                                || t[4..] != [0, 0]
                            {
                                return Err(State);
                            }
                            Some((data(&b.state, 0x800, 64, width)?, linear))
                        }
                        _ => return Err(State),
                    };
                    shader = Some(if integer {
                        let Some((src, false)) = texels else {
                            return Err(State);
                        };
                        if p[1] != 0x300 {
                            return Err(Shader);
                        }
                        Pixel::Words(words::Program::decode(
                            data(&b.state, 0x300, 64, 67 * 4)?,
                            src,
                        )?)
                    } else {
                        Pixel::decode(&b.state, p[1], texels)?
                    });
                }
                0x7b00_1004 if depth_set && color_set && draws < count && writes == 2 => {
                    let face = p[2] / 3;
                    if p[1] != 3
                        || p[2] % 3 != 0
                        || face as usize >= count
                        || seen & (1 << face) != 0
                        || p[3..] != [1, 0, 0]
                    {
                        return Err(Packet);
                    }
                    seen |= 1 << face;
                    let start = p[2] as usize * 4;
                    draw(
                        &vertices.ok_or(State)?[start..start + 12],
                        offset.ok_or(State)?,
                        shader.take().ok_or(Shader)?,
                        less.ok_or(State)?,
                        &mut b.color[..pixels],
                        &mut b.depth[..pixels],
                    )?;
                    draws += 1;
                }
                // Fixed state outside this model, with the expected packet lengths.
                0x6904_0000 | 0x790d_0001 | 0x7818_0000 | 0x6102_0000 | 0x7805_0001
                | 0x780d_1002 | 0x7815_0003 | 0x7816_0003 | 0x7817_0003 | 0x7810_0004
                | 0x7811_0005 | 0x7812_0002 | 0x7910_0000 | 0x7813_0012 | 0x7809_0003 => {}
                _ => return Err(Packet),
            }
        }
        Err(Packet)
    }
}
