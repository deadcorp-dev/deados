//! D3D9 sRGB transfers. The byte combiner would lose dark texels before
//! the pixel shader or the final transfer. Keep BGRA floats through both.
use super::{Blend, Pixel, Stage, channel};
use deados_softgl::srgb;

type Color = [f32; 4];

pub(super) fn unpack(word: u32, encoded: bool) -> Color {
    let bytes = word.to_le_bytes();
    if encoded {
        // The transfer is identical for B, G and R, and alpha stays linear.
        srgb::rgba(bytes)
    } else {
        bytes.map(|b| f32::from(b) / 255.)
    }
}

pub(super) fn pack(color: Color, encoded: bool) -> u32 {
    u32::from_le_bytes(core::array::from_fn(|i| {
        if i < 3 && encoded {
            srgb::encode(color[i])
        } else {
            channel(color[i] * 255.) as u8
        }
    }))
}

pub(super) fn fixed(p: &Pixel, diffuse: Color, samples: [Color; 2]) -> Color {
    let first = cascade(p, [p.color, p.alpha], diffuse, diffuse, samples[0]);
    match p.second {
        Some(ops) => cascade(p, ops, diffuse, first, samples[1]),
        None => first,
    }
}

// Both operations read the previous stage before either writes CURRENT.
// Clamp each result, keeping the intermediate channels in linear light.
fn cascade(p: &Pixel, ops: [Stage; 2], diffuse: Color, current: Color, texel: Color) -> Color {
    let factor = p.factor.map(|v| v as f32 / 255.);
    let stage = |s: Stage, i: usize| {
        let argument = |arg: u32| {
            let v = match arg & 15 {
                0 => diffuse,
                1 => current,
                2 => texel,
                _ => factor,
            };
            let component = v[if arg & 0x20 != 0 { 3 } else { i }];
            if arg & 0x10 != 0 {
                1. - component
            } else {
                component
            }
        };
        let a = argument(s.a1);
        let b = argument(s.a2);
        match s.op {
            2 => a,
            3 => b,
            4 => a * b,
            5 => 2. * a * b,
            6 => 4. * a * b,
            7 => a + b,
            8 => a + b - 0.5,
            10 => a - b,
            11 => a + b - a * b,
            _ => {
                let t = match s.op {
                    13 => texel[3],
                    14 => factor[3],
                    16 => current[3],
                    _ => diffuse[3],
                };
                b + (a - b) * t
            }
        }
        .clamp(0., 1.)
    };
    core::array::from_fn(|i| stage(ops[usize::from(i == 3)], i))
}

fn blend(b: Blend, src: Color, dst: Color) -> Color {
    core::array::from_fn(|i| {
        let factor = |kind| match kind {
            1 => 0.,
            2 => 1.,
            3 => src[i],
            4 => 1. - src[i],
            5 => src[3],
            6 => 1. - src[3],
            7 => dst[3],
            8 => 1. - dst[3],
            9 => dst[i],
            _ => 1. - dst[i],
        };
        let (fs, fd, op) = if i == 3 {
            (b.src_alpha, b.dst_alpha, b.op_alpha)
        } else {
            (b.src, b.dst, b.op)
        };
        let s = src[i] * factor(fs);
        let d = dst[i] * factor(fd);
        match op {
            1 => s + d,
            2 => s - d,
            3 => d - s,
            4 => src[i].min(dst[i]),
            _ => src[i].max(dst[i]),
        }
    })
}

pub(super) fn merge(p: &Pixel, old: u32, src: Color) -> u32 {
    let result = match p.blend {
        Some(state) => blend(state, src, unpack(old, p.encode)),
        None => src,
    };
    pack(result, p.encode)
}
