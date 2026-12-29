//! Compare the D3D9 shader compiler, texture readbacks and binary32 math
//! against an independent pixel formula. Used by DevLink and packet replay.
use crate::provider::{D3D9, provider};
use core::ffi::CStr;

// ps_2_0 instruction tokens (d3d9types.h). Replay checks these against
// the SDK compiler's dual entry point, excluding the CTAB comment.
#[rustfmt::skip]
pub(crate) const DUAL: &[u32] = &[
    0xffff0200,
    0x0200001f, 0x80000000, 0xb0030000, // dcl t0.xy
    0x0200001f, 0x80000000, 0xb0030001, // dcl t1.xy
    0x0200001f, 0x90000000, 0xa00f0800, // dcl_2d s0
    0x0200001f, 0x90000000, 0xa00f080f, // dcl_2d s15
    0x03000042, 0x800f0000, 0xb0e40000, 0xa0e40800, // texld r0,t0,s0
    0x03000042, 0x800f0001, 0xb0e40001, 0xa0e4080f, // texld r1,t1,s15
    0x04000004, 0x800f0000, 0x80e40000, 0xa0e40003, 0x80e40001, // mad r0,r0,c3,r1
    0x02000001, 0x800f0800, 0x80e40000, // mov oC0,r0
    0xffff,
];

pub(crate) fn compare() -> Result<u32, &'static CStr> {
    let ps = crate::nine::Program::<false>::compile(DUAL.iter().copied())
        .map_err(|_| c"gen6-shaders invalid program")?;
    let mut device = provider::<D3D9>();
    let tri = [[0., 0.], [64., 0.], [0., 64.]];
    let reads = ps
        .reads
        .into_iter()
        .enumerate()
        .filter_map(|(i, r)| Some((i, r?)));
    let samples = device
        .sample_inputs(reads, |source, read| {
            let coords = match read.coord {
                0 => tri.map(|[x, y]| [x / 8., y / 8.]),
                1 => tri.map(|[x, y]| [y / 8., x / 8.]),
                _ => return None,
            };
            source.sample(tri, coords, |u, v| {
                let (u, v) = (u.rem_euclid(16) as u8, v.rem_euclid(16) as u8);
                u32::from_be_bytes(match read.slot {
                    0 => [80 + u, 70 + v, 90 + u, 100 + u + v],
                    15 => [24 + v, 21 + u, 44 + v, 47 + u + v],
                    _ => return 0,
                })
            })
        })
        .ok_or(c"gen6-shaders texture readback failed")?;
    let (count, sequence) = device.stats();
    if count != 2 || sequence < 2 {
        return Err(c"gen6-shaders invalid sample count");
    }
    for k in [[0.25, 0.125, 1., 0.5], [2., -0.5, 0., 1.5]] {
        let mut constants = crate::nine::PixelConstants::default();
        constants.float[3] = k;
        let start = device.stats();
        let colors = device
            .pixel_colors(Some(&samples), || ps.pixel_expression(&constants))
            .ok_or(c"gen6-shaders arithmetic readback failed")?;
        for y in 0..64 {
            for x in 0..64 {
                let expected = (x + y < 63).then(|| {
                    let (u, v) = ((x / 8) as u8, (y / 8) as u8);
                    let a = [70 + v, 90 + u, 100 + u + v, 80 + u];
                    let b = [21 + v, 44 + u, 47 + v + u, 24 + u];
                    core::array::from_fn(|i| f32::from(a[i]) / 255. * k[i] + f32::from(b[i]) / 255.)
                });
                if colors.color(x, y) != expected {
                    return Err(c"gen6-shaders pixel mismatch");
                }
            }
        }
        // 2016 covered samples, eight 256-lane blocks per component.
        if device.stats() != (start.0 + 32, start.1 + 32) {
            return Err(c"gen6-shaders interrupted sequence");
        }
    }
    Ok(device.stats().1)
}
