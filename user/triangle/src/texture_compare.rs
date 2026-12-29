//! Same seven SDK binaries in replay and the private DevLink job.
//! The installed runtime can predate the checkout's shader compiler.
use crate::{
    dxbc, nine,
    provider::{D3D, D3D9, provider},
};
use deados_softgl::{CoverageSource, PixelExpr, SampleTiles};

const TRI: [[f32; 2]; 3] = [[0., 0.], [64., 0.], [0., 64.]];
const SCALE: [f32; 4] = [0.5, 1.5, 0.25, 2.];

const WEIGHT: [f32; 4] = [1.5, 0.125, 0.75, 0.5];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Formula {
    Reorder,
    Split,
    Weighted,
}

fn texel(detail: bool, u: i32, v: i32) -> u32 {
    let (u, v) = (u.rem_euclid(16) as u8, v.rem_euclid(16) as u8);
    u32::from_be_bytes(if detail {
        [20 + v, 30 + u, 40 + v, 50 + u + v]
    } else {
        [120 + u, 130 + v, 140 + u, 150 + v]
    })
}

fn check(
    device: &mut CoverageSource,
    tiles: &SampleTiles,
    expression: PixelExpr,
    formula: Formula,
) -> Option<u32> {
    let (count, first) = device.stats();
    if count != 2 {
        return None;
    }
    let pixels = device.pixel_colors(Some(tiles), || Some(expression))?;
    for y in 0..64 {
        for x in 0..64 {
            let expected = (x + y < 63).then(|| {
                let (u, v) = ((x / 8) as u8, (y / 8) as u8);
                if formula == Formula::Weighted {
                    let a = [130 + v, 140 + u, 150 + v, 120 + u];
                    let b = [30 + v, 40 + u, 50 + u + v, 20 + u];
                    return core::array::from_fn(|i| {
                        f32::from(a[i]) / 255. * SCALE[i] + f32::from(b[i]) / 255. * WEIGHT[i]
                    });
                }
                // First lookup is xy in BGRA order. The second uses
                // yx coordinates and contributes ARGB with per-channel signs.
                let a = [150 + v, 140 + u, 130 + v, 120 + u];
                let b = [20 + u, 30 + v, 40 + u, 50 + u + v];
                core::array::from_fn(|i| {
                    let k = if formula == Formula::Split && i % 2 == 1 {
                        1.
                    } else {
                        -1.
                    };
                    f32::from(a[i]) / 255. * SCALE[i] + k * f32::from(b[i]) / 255.
                })
            });
            if pixels.color(x, y) != expected {
                return None;
            }
        }
    }
    let arithmetic = if formula == Formula::Weighted { 64 } else { 32 };
    (device.stats() == (2 + u64::from(arithmetic), first + arithmetic))
        .then_some(first + arithmetic)
}

fn legacy(code: &[u8], formula: Formula) -> Option<u32> {
    let shader = nine::Program::<false>::compile(
        code.chunks_exact(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])),
    )
    .ok()?;
    let mut device = provider::<D3D9>();
    let reads = shader
        .reads
        .into_iter()
        .enumerate()
        .filter_map(|(i, r)| Some((i, r?)));
    let samples = device.sample_inputs(reads, |src, read| {
        let coords = TRI.map(|[x, y]| {
            if read.coord == 0 {
                [x / 8., y / 8.]
            } else {
                [y / 8., x / 8.]
            }
        });
        src.sample(TRI, coords, |u, v| texel(read.slot == 15, u, v))
    })?;
    let mut cb = nine::PixelConstants::default();
    cb.float[3] = SCALE;
    cb.float[4] = WEIGHT;
    check(
        &mut device,
        &samples,
        shader.pixel_expression(&cb)?,
        formula,
    )
}

fn modern(code: &[u8], level: u32, formula: Formula) -> Option<u32> {
    let shader = dxbc::Program::parse_for_level(code, 0, level)?;
    let vertices = TRI.map(|[x, y]| {
        let mut v = dxbc::ZERO;
        v[1] = [x / 8., y / 8., 0., 0.];
        v
    });
    let mut device = provider::<D3D>();
    let samples = device.sample_inputs(
        shader.sample_inputs(&vertices),
        |src, (slot, sampler, coords, offset)| {
            if offset != [0, 0] || !matches!((slot, sampler), (126, 15) | (127, 14)) {
                return None;
            }
            src.sample(TRI, coords, |u, v| texel(slot == 127, u, v))
        },
    )?;
    let mut cb = dxbc::ZERO;
    cb[0] = SCALE;
    cb[1] = WEIGHT;
    check(
        &mut device,
        &samples,
        shader.pixel_expression(&cb)?,
        formula,
    )
}

pub(crate) fn compare() -> Result<u32, &'static str> {
    use Formula::*;
    let mut last = legacy(include_bytes!(env!("DEADOS_REORDER9")), Reorder).ok_or("ps_2_0")?;
    for (code, level, formula, name) in [
        (
            include_bytes!(env!("DEADOS_REORDER40")).as_slice(),
            0xa000,
            Reorder,
            "ps_4_0",
        ),
        (
            include_bytes!(env!("DEADOS_REORDER41")).as_slice(),
            0xa100,
            Reorder,
            "ps_4_1",
        ),
        (
            include_bytes!(env!("DEADOS_SPLIT_CHANNELS")).as_slice(),
            0xa100,
            Split,
            "ps_4_1 masked",
        ),
        (
            include_bytes!(env!("DEADOS_WEIGHTED9")).as_slice(),
            0,
            Weighted,
            "ps_2_0 weighted",
        ),
        (
            include_bytes!(env!("DEADOS_WEIGHTED40")).as_slice(),
            0xa000,
            Weighted,
            "ps_4_0 weighted",
        ),
        (
            include_bytes!(env!("DEADOS_WEIGHTED41")).as_slice(),
            0xa100,
            Weighted,
            "ps_4_1 weighted",
        ),
    ] {
        let next = if level == 0 {
            legacy(code, formula)
        } else {
            modern(code, level, formula)
        }
        .ok_or(name)?;
        if next != last + if formula == Weighted { 66 } else { 34 } {
            return Err("interrupted texture sequence");
        }
        last = next;
    }
    for (expression, requests) in [
        ("(texture(a,uv).bgra*tint-texture(b,vu).argb).gbar", 24u32),
        ("texture(a,uv)*tint+texture(b,vu)*tint.bgra", 40),
    ] {
        let cpu = crate::texture_gl::draw(expression, false).ok_or("GL software")?;
        let gpu = crate::texture_gl::draw(expression, true).ok_or("GL device")?;
        if gpu.pixels() != cpu.pixels() || gpu.rgba(0, 0) == gpu.rgba(15, 15) {
            return Err("GL pixels");
        }
        last += requests;
        if gpu.coverage_stats() != (u64::from(requests), last) {
            return Err("interrupted texture sequence");
        }
    }
    use crate::texture_gl::DepthCase;
    for case in [
        DepthCase::Raw,
        DepthCase::Shadow,
        DepthCase::Projected,
        DepthCase::Stencil,
    ] {
        let cpu = case.draw(false).ok_or("GL software depth")?;
        if !case.matches(&cpu) {
            return Err("GL depth reference");
        }
        let gpu = case.draw(true).ok_or("GL device depth")?;
        last += 2;
        if gpu.coverage_stats() != (2, last) || !case.matches(&gpu) || gpu.pixels() != cpu.pixels()
        {
            return Err("GL depth readback");
        }
    }
    Ok(last)
}
