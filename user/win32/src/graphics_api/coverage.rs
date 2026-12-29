//! Optional synchronous offscreen work for graphics providers. The
//! standard x64 runtime uses the graphics service only on a ready driver.
use deados_softgl::Coverage;

#[path = "activity.rs"]
mod activity;
pub(crate) use activity::{report_batch, report_present};

#[cfg(all(
    target_arch = "x86_64",
    not(any(feature = "reference-coverage", feature = "gen6-coverage"))
))]
#[path = "window_cache.rs"]
mod window_cache;

pub(crate) const GL: u8 = 0;
pub(crate) const D3D9: u8 = 1;
pub(crate) const D3D: u8 = 2;

pub(crate) fn provider<const API: u8>() -> deados_softgl::CoverageSource {
    let Some(render) = source::<API>() else {
        return deados_softgl::CoverageSource::default();
    };
    let source = deados_softgl::CoverageSource::new(Some(render));
    #[cfg(target_arch = "x86_64")]
    let source = source
        .with_tiles(tiles::raster::<API>)
        .with_shader(tiles::shade::<API>)
        .with_reduction(tiles::block::<API, true>, tiles::report_reduction::<API>)
        .with_block_report(tiles::report_blocks::<API>)
        .with_pixel_report(tiles::report_pixel::<API>)
        .with_multi_report(tiles::report_multi::<API>)
        .with_depth_report(tiles::report_depth::<API>)
        .with_srgb_report(tiles::report_srgb::<API>)
        .with_fetch(tiles::block::<API, false>, tiles::report_fetch::<API>)
        .with_mip_samplers(tiles::mip::<API, false>, tiles::mip::<API, true>)
        .with_sampler(tiles::sample::<API, false>)
        .with_linear(tiles::sample::<API, true>)
        .with_projective(tiles::sample::<API, false>)
        .with_projective_linear(tiles::sample::<API, true>, API == D3D)
        .with_words(tiles::transform)
        .with_word_prefix(word_prefix());
    source
}

fn word_prefix() -> bool {
    #[cfg(any(feature = "reference-coverage", feature = "gen6-coverage"))]
    return false;
    #[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
    {
        use core::sync::atomic::{AtomicU8, Ordering};
        use deados_abi::{WORD_WRITE_SECOND, graphics::COMPUTE_WORDS};
        // Only the packet format is immutable. Device readiness may change.
        static FORMAT: AtomicU8 = AtomicU8::new(0);
        match FORMAT.load(Ordering::Relaxed) {
            0 => {
                let ok = crate::d3dkmt::call(COMPUTE_WORDS, &[WORD_WRITE_SECOND]) == Ok(1);
                FORMAT.store(1 + u8::from(ok), Ordering::Relaxed);
                ok
            }
            v => v == 2,
        }
    }
}

/// VirGL exposes compute independently of the Gen6 rasterizer. A local
/// source has its own completion sequence and cannot retire other paths.
pub(crate) fn compute_words() -> Option<deados_softgl::CoverageSource> {
    use deados_abi::graphics::COMPUTE_WORDS;
    if crate::d3dkmt::call(COMPUTE_WORDS, &[]) != Ok(1) {
        return None;
    }
    Some(
        deados_softgl::CoverageSource::default()
            .with_words(virgl_words)
            .with_stream(stream_call)
            .with_word_prefix(word_prefix()),
    )
}

use core::sync::atomic::AtomicU64;
static STREAM_POSTED: AtomicU64 = AtomicU64::new(0);
static STREAM_RETIRED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn stream_call(args: &[u32]) -> Option<u32> {
    use deados_abi::graphics as op;
    let result = crate::d3dkmt::call(op::WORD_STREAM, args).ok()?;
    if matches!(
        args[0],
        op::STREAM_RUN | op::STREAM_COPY | op::STREAM_PATCH | op::STREAM_DRAW | op::STREAM_IMAGE
    ) {
        posted();
    }
    Some(result)
}

pub(super) fn posted() {
    STREAM_POSTED.fetch_add(1, core::sync::atomic::Ordering::Release);
}

/// Only posted work can require a device fence. Software-only contexts
/// have no device transport. Completing an earlier capture cannot retire
/// a concurrent submission that came after it.
pub(crate) fn capture_fence() -> Result<Option<deados_softgl::stream::Fence>, ()> {
    use core::sync::atomic::Ordering;
    let posted = STREAM_POSTED.load(Ordering::Acquire);
    if STREAM_RETIRED.load(Ordering::Acquire) >= posted {
        return Ok(None);
    }
    let pending = deados_softgl::stream::Fence::capture(stream_call)?;
    if pending.is_none() {
        STREAM_RETIRED.fetch_max(posted, Ordering::Release);
    }
    Ok(pending)
}

/// Explicit finish also covers outputs whose last name disappeared.
pub(crate) fn finish_streams() -> bool {
    use core::sync::atomic::Ordering;
    let fence = STREAM_POSTED.load(Ordering::Acquire);
    if STREAM_RETIRED.load(Ordering::Acquire) >= fence {
        return true;
    }
    if stream_call(&[deados_abi::graphics::STREAM_WAIT]) != Some(1) {
        return false;
    }
    // Concurrent callers must never publish another thread's later work.
    STREAM_RETIRED.fetch_max(fence, Ordering::Release);
    true
}

fn virgl_words(
    base: u32,
    operations: &[[u32; 2]; 8],
    values: &[u32; 256],
    second: Option<&[u32; 256]>,
    result: &mut [u32; 256],
) -> Option<u32> {
    use deados_abi::{LabWordPair, LabWords, graphics::COMPUTE_WORDS};
    let floating = operations[0][0] & 128 != 0;
    let input = LabWordPair {
        first: LabWords {
            base,
            operations: *operations,
            values: *values,
        },
        second: second.copied().unwrap_or([0; 256]),
    };
    let src = &input as *const LabWordPair as u64;
    let dst = result.as_mut_ptr() as u64;
    crate::d3dkmt::call(
        COMPUTE_WORDS,
        &[
            src as u32,
            (src >> 32) as u32,
            dst as u32,
            (dst >> 32) as u32,
            u32::from(second.is_some()),
        ],
    )
    .ok()
    .filter(|&v| v != 0)
    // An overflow is a valid device completion. Discard the staged
    // transform and replay it without retiring the compute context.
    .filter(|_| {
        !floating
            || result
                .iter()
                .all(|&bits| bits & 0x7fff_ffff == 0 || f32::from_bits(bits).is_normal())
    })
}

/// Distinguish a fully committed transform from a successful first tile.
pub(crate) fn report_virgl_words(raw: bool, paired: bool, floating: bool, fused: bool) {
    use core::sync::atomic::{AtomicU32, Ordering};
    static REPORTED: AtomicU32 = AtomicU32::new(0);
    let kind = usize::from(raw) + 2 * usize::from(paired) + 4 * usize::from(floating);
    let labels: [&[u8]; 8] = [
        b"VirGL compute structured\0",
        b"VirGL compute raw\0",
        b"VirGL compute paired structured\0",
        b"VirGL compute paired raw\0",
        b"VirGL compute float structured\0",
        b"VirGL compute float raw\0",
        b"VirGL compute float paired structured\0",
        b"VirGL compute float paired raw\0",
    ];
    if REPORTED.fetch_or(1 << kind, Ordering::Relaxed) & (1 << kind) == 0 {
        unsafe { crate::OutputDebugStringA(labels[kind].as_ptr().cast()) }
    }
    if fused {
        let bit = 1 << (kind + 8);
        if REPORTED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            let labels: [&[u8]; 4] = [
                b"VirGL fused uint structured\0",
                b"VirGL fused uint raw\0",
                b"VirGL fused float structured\0",
                b"VirGL fused float raw\0",
            ];
            let index = 2 * usize::from(floating) + usize::from(raw);
            unsafe { crate::OutputDebugStringA(labels[index].as_ptr().cast()) }
        }
    }
}

/// Record a word dispatch only after every tile and sequence was checked.
pub(crate) fn report_words(_result: Option<()>, _paired: bool, _raw: bool, _floating: bool) {
    #[cfg(all(
        target_arch = "x86_64",
        any(feature = "gen6-coverage", feature = "reference-coverage")
    ))]
    let _ = tiles::report::<D3D, _>(
        _result,
        if _floating {
            20
        } else if _raw {
            11
        } else if _paired {
            10
        } else {
            9
        },
    );
}

pub(crate) fn report_block_fetch(_completed: bool) {
    #[cfg(all(
        target_arch = "x86_64",
        any(feature = "gen6-coverage", feature = "reference-coverage")
    ))]
    let _ = tiles::report::<D3D, _>(_completed.then_some(()), 17);
}

type Render = fn([[u16; 2]; 3]) -> Option<Coverage>;

pub(crate) fn source<const API: u8>() -> Option<Render> {
    #[cfg(target_arch = "x86_64")]
    {
        // Diagnostic builds exercise the rejection path even on VGA.
        #[cfg(not(any(feature = "gen6-coverage", feature = "reference-coverage")))]
        if !activity::available() {
            return None;
        }
        Some(tiles::render::<API>)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        None
    }
}

#[cfg(target_arch = "x86_64")]
mod tiles {
    use super::*;
    #[cfg(feature = "reference-coverage")]
    use core::sync::atomic::AtomicU32;
    #[cfg(any(feature = "gen6-coverage", feature = "reference-coverage"))]
    use core::sync::atomic::{AtomicU64, Ordering};

    #[cfg(not(feature = "reference-coverage"))]
    fn submit_frame<const N: usize>(tag: u64, frame: &mut deados_abi::LabRenderScene<N>) -> u64 {
        let bytes = core::mem::size_of_val(frame) as u32;
        // Only the standalone DevLink benchmark needs the old lab
        // transport on boots predating the graphics service operation.
        #[cfg(all(feature = "gen6-coverage", not(feature = "exports")))]
        {
            crate::iphlp::DeadosLabRead(
                deados_abi::LAB_RENDER_SCENE as u32,
                tag,
                (frame as *mut deados_abi::LabRenderScene<N>).cast(),
                bytes,
            )
        }
        #[cfg(any(not(feature = "gen6-coverage"), feature = "exports"))]
        {
            let ptr = frame as *mut deados_abi::LabRenderScene<N> as u64;
            let words = [
                tag as u32,
                (tag >> 32) as u32,
                ptr as u32,
                (ptr >> 32) as u32,
                bytes,
            ];
            crate::d3dkmt::call(deados_abi::graphics::RENDER_TILE, &words)
                .map(u64::from)
                .unwrap_or(u64::MAX)
        }
    }

    // Emit each diagnostic once per process and API. A reference image
    // must never claim a physical completion, even with both features.
    pub(super) fn render<const API: u8>(points: [[u16; 2]; 3]) -> Option<Coverage> {
        let wide = points.iter().flatten().any(|&v| v > 255);
        report::<API, _>(submit(points, wide), u32::from(wide))
    }

    pub(super) fn raster<const API: u8>(points: [[i32; 2]; 3]) -> Option<Coverage> {
        report::<API, _>(signed(points), 2)
    }

    #[cfg(not(any(feature = "gen6-coverage", feature = "reference-coverage")))]
    pub(super) fn report<const API: u8, T>(tile: Option<T>, _kind: u32) -> Option<T> {
        tile
    }

    #[cfg(any(feature = "gen6-coverage", feature = "reference-coverage"))]
    pub(super) fn report<const API: u8, T>(tile: Option<T>, kind: u32) -> Option<T> {
        static REPORTED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
        let bit = 1 << (2 * kind + u32::from(tile.is_some()));
        if REPORTED[API as usize].fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            macro_rules! marker {
                ($api:literal,$path:literal) => {{
                    if kind == 23 {
                        concat!("coverage ", $api, " shadow fetch ", $path, "\0")
                    } else if kind == 22 {
                        concat!("coverage ", $api, " depth fetch ", $path, "\0")
                    } else if kind == 21 {
                        concat!("coverage ", $api, " pixel ", $path, "\0")
                    } else if kind == 20 {
                        concat!("coverage ", $api, " float ", $path, "\0")
                    } else if kind == 19 {
                        concat!("coverage ", $api, " multi ", $path, "\0")
                    } else if kind == 18 {
                        concat!("coverage ", $api, " srgb ", $path, "\0")
                    } else if kind == 17 {
                        concat!("coverage ", $api, " block fetch ", $path, "\0")
                    } else if kind == 16 {
                        concat!("coverage ", $api, " blocks ", $path, "\0")
                    } else if kind == 15 {
                        concat!("coverage ", $api, " fetch ", $path, "\0")
                    } else if kind == 14 {
                        concat!("coverage ", $api, " reduce ", $path, "\0")
                    } else if kind == 13 {
                        concat!("coverage ", $api, " mip ", $path, "\0")
                    } else if kind == 12 {
                        concat!("coverage ", $api, " project linear ", $path, "\0")
                    } else if kind == 11 {
                        concat!("coverage ", $api, " raw ", $path, "\0")
                    } else if kind == 10 {
                        concat!("coverage ", $api, " pair ", $path, "\0")
                    } else if kind == 9 {
                        concat!("coverage ", $api, " words ", $path, "\0")
                    } else if kind == 8 {
                        concat!("coverage ", $api, " project ", $path, "\0")
                    } else if kind == 7 {
                        concat!("coverage ", $api, " linear alpha ", $path, "\0")
                    } else if kind == 6 {
                        concat!("coverage ", $api, " texture alpha ", $path, "\0")
                    } else if kind == 5 {
                        concat!("coverage ", $api, " linear ", $path, "\0")
                    } else if kind == 4 {
                        concat!("coverage ", $api, " texture ", $path, "\0")
                    } else if kind == 3 {
                        concat!("coverage ", $api, " affine ", $path, "\0")
                    } else if kind == 2 {
                        concat!("coverage ", $api, " raster ", $path, "\0")
                    } else if kind == 1 {
                        concat!("coverage ", $api, " canvas ", $path, "\0")
                    } else {
                        concat!("coverage ", $api, " ", $path, "\0")
                    }
                }};
            }
            let message = match (API, tile.is_some(), cfg!(feature = "reference-coverage")) {
                (D3D9, false, _) => marker!("D3D9", "software fallback"),
                (D3D9, true, true) => marker!("D3D9", "reference tile"),
                (D3D9, true, false) => marker!("D3D9", "Gen6 readback"),
                (D3D, false, _) => marker!("D3D", "software fallback"),
                (D3D, true, true) => marker!("D3D", "reference tile"),
                (D3D, true, false) => marker!("D3D", "Gen6 readback"),
                (GL, false, _) => marker!("GL", "software fallback"),
                (GL, true, true) => marker!("GL", "reference tile"),
                (GL, true, false) => marker!("GL", "Gen6 readback"),
                _ => unreachable!(),
            };
            unsafe { crate::OutputDebugStringA(message.as_ptr().cast()) }
        }
        tile
    }

    #[cfg(not(feature = "reference-coverage"))]
    fn submit(points: [[u16; 2]; 3], wide: bool) -> Option<Coverage> {
        use deados_abi::{LAB_CANVAS_SCENE, LAB_CANVAS_TAG, LAB_TRIANGLE_SCENE, LAB_TRIANGLE_TAG};
        let [[a, b], [c, d], [e, f]] = points;
        if wide {
            // One near red primitive. The input snapshot uses unsigned
            // eighth-pixels and RGB packed into the final two words.
            return readback::<12288>(
                LAB_CANVAS_TAG | 1,
                LAB_CANVAS_SCENE,
                64,
                &[a, b, c, d, e, f, 0xff00, 0],
            );
        }
        let bytes = [a, b, c, d, e, f, 0, 0].map(|v| v as u8);
        readback::<3072>(
            LAB_TRIANGLE_TAG | u64::from_le_bytes(bytes),
            LAB_TRIANGLE_SCENE,
            32,
            &[],
        )
    }

    #[cfg(not(feature = "reference-coverage"))]
    fn signed(points: deados_abi::LabRaster) -> Option<Coverage> {
        let mut words = [0; 12];
        for (pair, v) in words.chunks_exact_mut(2).zip(points.into_iter().flatten()) {
            pair.copy_from_slice(&[v as u16, (v >> 16) as u16]);
        }
        readback::<12288>(
            deados_abi::LAB_RASTER_TAG,
            deados_abi::LAB_RASTER_SCENE,
            64,
            &words,
        )
    }

    #[cfg(feature = "reference-coverage")]
    pub(super) fn transform(
        base: u32,
        ops: &[[u32; 2]; 8],
        values: &[u32; 256],
        second: Option<&[u32; 256]>,
        result: &mut [u32; 256],
    ) -> Option<u32> {
        for (lane, dst) in result.iter_mut().enumerate() {
            let mut value = values[lane];
            for &[kind, constant] in ops {
                let rhs = if kind & 512 != 0 {
                    second?[lane]
                } else if kind & 256 == 0 {
                    constant
                } else {
                    base + lane as u32
                };
                value = match kind & 255 {
                    0 => break,
                    1 => value & rhs,
                    30 => value.wrapping_add(rhs),
                    41 => value.wrapping_shl(rhs),
                    60 => value | rhs,
                    82 => value.wrapping_mul(rhs),
                    83 => value.max(rhs),
                    84 => value.min(rhs),
                    85 => value.wrapping_shr(rhs),
                    87 => value ^ rhs,
                    128 | 184 => {
                        let a = f32::from_bits(value);
                        let b = f32::from_bits(rhs);
                        let v = if kind & 255 == 128 { a + b } else { a * b };
                        if !(v.is_normal() || v == 0.)
                            || (kind & 255 == 184 && v == 0. && a != 0. && b != 0.)
                        {
                            return None;
                        }
                        v.to_bits()
                    }
                    _ => return None,
                };
            }
            *dst = value;
        }
        Some(SEQUENCE.fetch_add(1, Ordering::Relaxed))
    }

    #[cfg(not(feature = "reference-coverage"))]
    #[inline(never)]
    pub(super) fn transform(
        base: u32,
        ops: &[[u32; 2]; 8],
        values: &[u32; 256],
        second: Option<&[u32; 256]>,
        result: &mut [u32; 256],
    ) -> Option<u32> {
        use deados_abi as abi;
        let mut frame = abi::LabShadedCanvas {
            frequency: 0,
            ticks: 0,
            sequence: 0,
            scene: 0,
            rgb: [0; 16384],
        };
        let input = core::iter::once(base)
            .chain(ops.iter().flatten().copied())
            .chain(values.iter().copied())
            .chain(second.into_iter().flatten().copied());
        for (bytes, v) in frame.rgb.chunks_exact_mut(4).zip(input) {
            bytes.copy_from_slice(&v.to_le_bytes());
        }
        let size = size_of::<abi::LabShadedCanvas>();
        let (tag, scene) = if second.is_some() {
            (abi::LAB_PAIR_TAG, abi::LAB_PAIR_SCENE)
        } else {
            (abi::LAB_WORDS_TAG, abi::LAB_WORDS_SCENE)
        };
        let request = activity::hardware::Request::default();
        let n = submit_frame(tag, &mut frame);
        if n != size as u64 || frame.scene != scene || !(1..1 << 28).contains(&frame.sequence) {
            return None;
        }
        for (dst, row) in result.chunks_exact_mut(16).zip(frame.rgb.chunks_exact(256)) {
            for (word, bytes) in dst.iter_mut().zip(row.chunks_exact(4)) {
                *word = u32::from_le_bytes(bytes.try_into().ok()?);
            }
        }
        request.accepted();
        Some(frame.sequence)
    }

    pub(super) fn block<const API: u8, const LINEAR: bool>(
        points: [[i32; 2]; 3],
        planes: [[i32; 3]; 3],
        texels: &[u32; 256],
        out: &mut [u32],
    ) -> Option<Coverage> {
        if out.len() != 4096 {
            return None;
        }
        paint::<API>(points, planes, Some((texels, LINEAR)), out)
    }

    pub(super) fn report_pixel<const API: u8>(ok: bool) {
        let _ = report::<API, _>(ok.then_some(()), 21);
    }

    pub(super) fn report_multi<const API: u8>(ok: bool) {
        let _ = report::<API, _>(ok.then_some(()), 19);
    }

    pub(super) fn report_depth<const API: u8>(shadow: bool, ok: bool) {
        let _ = report::<API, _>(ok.then_some(()), if shadow { 23 } else { 22 });
    }

    pub(super) fn report_srgb<const API: u8>(ok: bool) {
        let _ = report::<API, _>(ok.then_some(()), 18);
    }

    pub(super) fn report_blocks<const API: u8>(ok: bool) {
        let _ = report::<API, _>(ok.then_some(()), 16);
    }

    pub(super) fn report_fetch<const API: u8>(ok: bool) {
        let _ = report::<API, _>(ok.then_some(()), 15);
    }

    pub(super) fn report_reduction<const API: u8>(ok: bool) {
        let _ = report::<API, _>(ok.then_some(()), 14);
    }

    pub(super) fn mip<const API: u8, const LINEAR: bool>(
        points: [[i32; 2]; 3],
        planes: [[i32; 3]; 3],
        texels: &[u32; 256],
        out: &mut [u32],
    ) -> Option<Coverage> {
        if out.len() != 4096 || planes[2] != [0; 3] {
            return None;
        }
        report::<API, _>(
            paint::<API>(points, planes, Some((texels, LINEAR)), out),
            13,
        )
    }

    pub(super) fn sample<const API: u8, const LINEAR: bool>(
        points: [[i32; 2]; 3],
        planes: [[i32; 3]; 3],
        texels: &[u32; 256],
        out: &mut [u32],
    ) -> Option<Coverage> {
        if out.len() != 4096 {
            return None;
        }
        let varying = texels.iter().any(|&v| (v ^ texels[0]) >> 24 != 0);
        let tile = paint::<API>(points, planes, Some((texels, LINEAR)), out);
        let kind = if planes[2] != [0; 3] {
            if LINEAR { 12 } else { 8 }
        } else if LINEAR {
            5
        } else {
            4
        };
        let tile = report::<API, _>(tile, kind);
        if varying && kind < 8 {
            report::<API, _>(tile, kind + 2)
        } else {
            tile
        }
    }

    pub(super) fn shade<const API: u8>(
        points: [[i32; 2]; 3],
        planes: [[i32; 3]; 3],
        out: &mut [u32],
    ) -> Option<u32> {
        if out.len() != 4096 {
            return None;
        }
        report::<API, _>(
            paint::<API>(points, planes, None, out).map(|t| t.sequence),
            3,
        )
    }

    #[cfg(feature = "reference-coverage")]
    fn paint<const API: u8>(
        points: [[i32; 2]; 3],
        planes: [[i32; 3]; 3],
        texels: Option<(&[u32; 256], bool)>,
        out: &mut [u32],
    ) -> Option<Coverage> {
        let tile = reference(points, 64)?;
        for (i, pixel) in out.iter_mut().enumerate() {
            let (x, y) = (i % 64, i / 64);
            if tile.rows[y] & (1 << x) != 0 {
                if let Some((texture, linear)) = texels {
                    let [u, v, q] =
                        planes.map(|[a, b, c]| (a * x as i32 + b * y as i32 + c) as f32 / 65536.);
                    let snap = |v: f32| {
                        ((v / q).clamp(0., 16.) * 256. + if API == D3D { 0. } else { 0.5 }) as i32
                            as f32
                            / 256.
                    };
                    *pixel = if q > 0. && !linear {
                        texture
                            [(v / q).clamp(0., 15.) as usize * 16 + (u / q).clamp(0., 15.) as usize]
                    } else if linear {
                        let (u, v) = if q > 0. { (snap(u), snap(v)) } else { (u, v) };
                        let axis = |v: f32| {
                            let q = (v - 0.5).clamp(0., 15.);
                            let l = q as usize;
                            (l, (l + 1).min(15), q - l as f32)
                        };
                        let (l, r, s) = axis(u);
                        let (t, b, f) = axis(v);
                        let channel = |shift: u32| {
                            let get = |j: usize| ((texture[j] >> shift) & 255) as f32;
                            let row = |y| get(16 * y + l) * (1. - s) + get(16 * y + r) * s;
                            (row(t) * (1. - f) + row(b) * f + 0.5) as u8
                        };
                        u32::from_be_bytes([channel(24), channel(16), channel(8), channel(0)])
                    } else {
                        texture[v.clamp(0., 15.) as usize * 16 + u.clamp(0., 15.) as usize]
                    };
                    continue;
                }
                let [r, g, b] = planes.map(|[dx, dy, k]| {
                    let value = (dx as f32 * x as f32 + dy as f32 * y as f32 + k as f32) / 65536.;
                    (value.clamp(0., 1.) * 255. + 0.5) as u8
                });
                *pixel = u32::from_be_bytes([0, r, g, b]);
            }
        }
        Some(tile)
    }

    #[cfg(not(feature = "reference-coverage"))]
    #[inline(never)]
    fn paint<const API: u8>(
        points: [[i32; 2]; 3],
        planes: [[i32; 3]; 3],
        texels: Option<(&[u32; 256], bool)>,
        out: &mut [u32],
    ) -> Option<Coverage> {
        use deados_abi as abi;
        if let Some((source, linear)) = texels {
            let (tag, scene) = if planes[2] != [0; 3] && linear {
                if API == D3D {
                    (abi::LAB_PROJECT_TRUNC_TAG, abi::LAB_PROJECT_TRUNC_SCENE)
                } else {
                    (abi::LAB_PROJECT_LINEAR_TAG, abi::LAB_PROJECT_LINEAR_SCENE)
                }
            } else if planes[2] != [0; 3] {
                (abi::LAB_PROJECT_TAG, abi::LAB_PROJECT_SCENE)
            } else if linear {
                (abi::LAB_RGBA_LINEAR_TAG, abi::LAB_RGBA_LINEAR_SCENE)
            } else {
                (abi::LAB_RGBA_TAG, abi::LAB_RGBA_SCENE)
            };
            pixels::<{ 16384 + 512 }>(points, planes, Some(source), tag, scene, out)
        } else {
            pixels::<16384>(
                points,
                planes,
                None,
                abi::LAB_SHADE_TAG,
                abi::LAB_SHADE_SCENE,
                out,
            )
        }
    }

    #[cfg(not(feature = "reference-coverage"))]
    #[inline(never)]
    fn pixels<const N: usize>(
        points: [[i32; 2]; 3],
        planes: [[i32; 3]; 3],
        texels: Option<&[u32; 256]>,
        tag: u64,
        scene: u32,
        out: &mut [u32],
    ) -> Option<Coverage> {
        use deados_abi::{LabRenderScene, LabTexture};
        let mut frame = LabRenderScene {
            frequency: 0,
            ticks: 0,
            sequence: 0,
            scene: 0,
            rgb: [0; N],
        };
        let params = points
            .into_iter()
            .flatten()
            .chain(planes.into_iter().flatten());
        for (dst, v) in frame.rgb.chunks_exact_mut(4).zip(params) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        let size = size_of::<LabRenderScene<N>>();
        let request = activity::hardware::Request::default();
        #[cfg(not(feature = "gen6-coverage"))]
        let cached = texels.and_then(|source| window_cache::submit(source, tag, &mut frame));
        #[cfg(feature = "gen6-coverage")]
        let cached: Option<u64> = None;
        let n = cached.unwrap_or_else(|| {
            if let Some(source) = texels {
                let at = core::mem::offset_of!(LabTexture, texels);
                for (dst, word) in frame.rgb[at..].chunks_exact_mut(4).zip(source) {
                    dst.copy_from_slice(&word.to_le_bytes());
                }
            }
            submit_frame(tag, &mut frame)
        });
        if n != size as u64 || frame.scene != scene || !(1..(1 << 28)).contains(&frame.sequence) {
            return None;
        }
        let mut rows = [0; 64];
        if texels.is_some() {
            for (row, bytes) in rows.iter_mut().zip(frame.rgb[16384..].chunks_exact(8)) {
                *row = u64::from_le_bytes(bytes.try_into().ok()?);
            }
        }
        for (i, (dst, bytes)) in out.iter_mut().zip(frame.rgb.chunks_exact(4)).enumerate() {
            let value = u32::from_le_bytes(bytes.try_into().ok()?);
            let uncovered = if texels.is_some() {
                rows[i / 64] & (1 << (i % 64)) == 0
            } else {
                value >> 24 != 0
            };
            if uncovered && value != 0xff112233 {
                return None;
            }
            *dst = value;
        }
        request.accepted();
        Some(Coverage {
            sequence: frame.sequence,
            rows,
        })
    }

    // Isolate the 12 KiB canvas from the ordinary tile's stack frame.
    #[inline(never)]
    #[cfg(not(feature = "reference-coverage"))]
    fn readback<const N: usize>(
        cursor: u64,
        scene: u32,
        side: usize,
        face: &[u16],
    ) -> Option<Coverage> {
        use deados_abi::LabRenderScene;
        let mut frame = LabRenderScene {
            frequency: 0,
            ticks: 0,
            sequence: 0,
            scene: 0,
            rgb: [0; N],
        };
        for (dst, word) in frame.rgb.chunks_exact_mut(2).zip(face) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        let size = size_of::<LabRenderScene<N>>();
        let request = activity::hardware::Request::default();
        let n = submit_frame(cursor, &mut frame);
        if n != size as u64 || frame.scene != scene || !(1..(1 << 28)).contains(&frame.sequence) {
            return None;
        }
        // The driver verifies each RGB sample against the input. Only the
        // small diagnostic scene contains a second, green primitive.
        let mut rows = [0; 64];
        for (i, p) in frame.rgb.chunks_exact(3).enumerate() {
            match p {
                [255, 0, 0] => rows[i / side] |= 1u64 << (i % side),
                [0, 255, 0] if side == 32 => (),
                [17, 34, 51] => (),
                _ => return None,
            }
        }
        request.accepted();
        Some(Coverage {
            sequence: frame.sequence,
            rows,
        })
    }

    #[cfg(feature = "reference-coverage")]
    fn submit(points: [[u16; 2]; 3], wide: bool) -> Option<Coverage> {
        reference(
            points.map(|v| v.map(|c| i32::from(c) * 32)),
            if wide { 64 } else { 32 },
        )
    }

    #[cfg(feature = "reference-coverage")]
    fn signed(points: [[i32; 2]; 3]) -> Option<Coverage> {
        reference(points, 64)
    }

    #[cfg(feature = "reference-coverage")]
    static SEQUENCE: AtomicU32 = AtomicU32::new(1);
    #[cfg(feature = "reference-coverage")]
    fn reference(points: [[i32; 2]; 3], side: usize) -> Option<Coverage> {
        let p = points.map(|v| v.map(i64::from));
        let mut rows = [0; 64];
        for (y, row) in rows[..side].iter_mut().enumerate() {
            for x in 0..side as i64 {
                if (0..3).all(|i| {
                    let [a, b] = p[i];
                    let [c, d] = p[(i + 1) % 3];
                    let edge = (c - a) * (256 * y as i64 + 128 - b) - (d - b) * (256 * x + 128 - a);
                    edge > 0 || edge == 0 && (b > d || b == d && c > a)
                }) {
                    *row |= 1 << x;
                }
            }
        }
        Some(Coverage {
            sequence: SEQUENCE.fetch_add(1, Ordering::Relaxed),
            rows,
        })
    }
}
