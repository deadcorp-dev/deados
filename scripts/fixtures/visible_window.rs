//! Exercise the actual window batch loop with the Gen6 packet model.
#![allow(non_snake_case)]
use super::intel_3d::{Batch, Case, ring};
use crate::{batch, mesh};
use deados_abi::{
    LAB_BATCH_SCENE, LAB_BATCH_TAG, LAB_CANVAS_SCENE, LAB_CANVAS_TAG, LAB_RENDER_SCENE,
    LabRenderCanvas, LabRenderScene,
};
use deados_softgl::{Context, Coverage, Surface};
use std::cell::{Cell, RefCell};

const DMA: u64 = 0x0800_0000;
thread_local! {
    static RING: RefCell<(ring::Plan, ring::Backing)> = RefCell::new((
        ring::Plan::new(DMA, core::array::from_fn(|i| 0x1000_0000 + i as u32 * 0x4000)).unwrap(),
        ring::tests::blank(),
    ));
    static CANVAS: RefCell<(ring::Plan<{ring::CANVAS_PAGES}>, ring::Canvas)> = RefCell::new((
        ring::Plan::layout(DMA, core::array::from_fn(|i| 0x1000_0000 + i as u32 * 0x8000)).unwrap(),
        ring::tests::blank_target(),
    ));
    static SEQUENCE: Cell<u32> = const { Cell::new(0) };
    static CLOCK: Cell<i64> = const { Cell::new(0) };
    static FACES: Cell<usize> = const { Cell::new(0) };
    static SHADE_CALLS: Cell<u32> = const { Cell::new(0) };
    static FAIL_WORD: Cell<Option<u32>> = const { Cell::new(None) };
    static FAIL_SECOND: Cell<bool> = const { Cell::new(false) };
    static FAULT: Cell<bool> = const { Cell::new(false) };
    static BAD_CLOCK: Cell<bool> = const { Cell::new(false) };
    static MESSAGE: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn coverage(_: [[u16; 2]; 3]) -> Option<Coverage> {
    panic!("Unexpected per-face GPU request")
}

// Simulated clocks test the measurements, not real elapsed time.
pub unsafe fn QueryPerformanceCounter(t: &mut i64) -> i32 {
    CLOCK.set(CLOCK.get() + 1);
    *t = CLOCK.get();
    1
}

pub unsafe fn QueryPerformanceFrequency(t: &mut i64) -> i32 {
    *t = 1000;
    1
}

pub unsafe fn OutputDebugStringA(message: *const u8) {
    // SAFETY: the window passes a live NUL-terminated message for this call.
    let text = unsafe { std::ffi::CStr::from_ptr(message.cast()) };
    MESSAGE.replace(text.to_str().unwrap().to_owned());
}

pub unsafe fn DeadosLabRead(op: u32, cursor: u64, out: *mut u8, size: u32) -> u64 {
    use deados_abi as abi;
    if matches!(cursor, abi::LAB_WORDS_TAG | abi::LAB_PAIR_TAG) {
        if FAIL_WORD.get() == Some(SEQUENCE.get() + 1) {
            FAIL_WORD.set(None);
            return 0;
        }
        assert_eq!(size as usize, size_of::<abi::LabShadedCanvas>());
        assert_eq!(op, LAB_RENDER_SCENE as u32);
        // SAFETY: the provider lends an aligned initialized in/out record.
        let f = unsafe { &mut *out.cast::<abi::LabShadedCanvas>() };
        // SAFETY: LabWords has only integer fields, fits the payload and
        // has a checked byte layout. Snapshot input before overwriting it.
        let input = unsafe { f.rgb.as_ptr().cast::<abi::LabWords>().read_unaligned() };
        let second;
        let case = Case::Batch(
            if cursor == abi::LAB_PAIR_TAG {
                // SAFETY: LabWordPair fits the same initialized payload and has
                // no invalid field representations. Read the second array by value.
                second = unsafe {
                    f.rgb
                        .as_ptr()
                        .add(core::mem::offset_of!(abi::LabWordPair, second))
                        .cast::<[u32; 256]>()
                        .read_unaligned()
                };
                Batch::word_pair(input.base, &input.operations, &input.values, &second)
            } else {
                Batch::words(input.base, &input.operations, &input.values)
            }
            .unwrap(),
        );
        CANVAS.with_borrow_mut(|(plan, memory)| {
            plan.advance(DMA).unwrap();
            let n = plan.stage(memory, case).unwrap();
            plan.replay(memory, n).unwrap();
            plan.check_device(memory, case).unwrap();
            for (bytes, word) in f.rgb.chunks_exact_mut(4).zip(memory.colors()) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
        });
        f.scene = if cursor == abi::LAB_PAIR_TAG {
            abi::LAB_PAIR_SCENE
        } else {
            abi::LAB_WORDS_SCENE
        };
        SEQUENCE.set(SEQUENCE.get() + 1);
        f.sequence = SEQUENCE.get();
        return size as u64;
    }
    if size as usize == size_of::<abi::LabRgbaCanvas>()
        || size as usize == size_of::<abi::LabShadedCanvas>()
    {
        assert_eq!(op, LAB_RENDER_SCENE as u32);
        let rgba = cursor != abi::LAB_SHADE_TAG;
        let (rgb, scene, sequence): (&mut [u8], _, _) = if rgba {
            assert_eq!(size as usize, size_of::<abi::LabRgbaCanvas>());
            assert!(matches!(
                cursor,
                abi::LAB_RGBA_TAG
                    | abi::LAB_RGBA_LINEAR_TAG
                    | abi::LAB_PROJECT_TAG
                    | abi::LAB_PROJECT_LINEAR_TAG
                    | abi::LAB_PROJECT_TRUNC_TAG
            ));
            // SAFETY: the provider passes an initialized record of the checked size.
            let f = unsafe { &mut *out.cast::<abi::LabRgbaCanvas>() };
            (&mut f.rgb, &mut f.scene, &mut f.sequence)
        } else {
            assert_eq!(size as usize, size_of::<abi::LabShadedCanvas>());
            // SAFETY: as above for the smaller tagged record.
            let f = unsafe { &mut *out.cast::<abi::LabShadedCanvas>() };
            (&mut f.rgb, &mut f.scene, &mut f.sequence)
        };
        let mut points = [[0; 2]; 3];
        let mut planes = [[0; 3]; 3];
        for (v, bytes) in points
            .iter_mut()
            .flatten()
            .chain(planes.iter_mut().flatten())
            .zip(rgb.chunks_exact(4))
        {
            *v = i32::from_le_bytes(bytes.try_into().unwrap());
        }
        let mut texels = [0; 256];
        let batch = if rgba {
            let at = core::mem::offset_of!(abi::LabTexture, texels);
            for (dst, bytes) in texels.iter_mut().zip(rgb[at..].chunks_exact(4)) {
                *dst = u32::from_le_bytes(bytes.try_into().unwrap());
            }
            let linear = cursor == abi::LAB_RGBA_LINEAR_TAG;
            *scene = if cursor == abi::LAB_PROJECT_TRUNC_TAG {
                abi::LAB_PROJECT_TRUNC_SCENE
            } else if cursor == abi::LAB_PROJECT_LINEAR_TAG {
                abi::LAB_PROJECT_LINEAR_SCENE
            } else if cursor == abi::LAB_PROJECT_TAG {
                abi::LAB_PROJECT_SCENE
            } else if linear {
                abi::LAB_RGBA_LINEAR_SCENE
            } else {
                abi::LAB_RGBA_SCENE
            };
            if matches!(
                cursor,
                abi::LAB_PROJECT_LINEAR_TAG | abi::LAB_PROJECT_TRUNC_TAG
            ) {
                Batch::projected_linear(
                    &points,
                    &planes,
                    &texels,
                    cursor == abi::LAB_PROJECT_TRUNC_TAG,
                )
            } else if cursor == abi::LAB_PROJECT_TAG {
                Batch::projected(&points, &planes, &texels)
            } else {
                Batch::rgba(&points, &planes, &texels, linear)
            }
            .unwrap()
        } else {
            *scene = abi::LAB_SHADE_SCENE;
            Batch::shade(&points, &planes).unwrap()
        };
        let case = Case::Batch(batch);
        CANVAS.with_borrow_mut(|(plan, memory)| {
            plan.advance(DMA).unwrap();
            let n = plan.stage(memory, case).unwrap();
            plan.replay(memory, n).unwrap();
            plan.check_device(memory, case).unwrap();
            if rgba {
                batch.copy_rgba(memory.colors(), rgb).unwrap();
            } else {
                for (dst, pixel) in rgb.chunks_exact_mut(4).zip(memory.colors()) {
                    dst.copy_from_slice(&pixel.to_le_bytes());
                }
            }
        });
        SHADE_CALLS.set(SHADE_CALLS.get() + 1);
        if FAIL_SECOND.get() && SEQUENCE.get() == 1 {
            if rgba {
                rgb[16384 + 511] &= 0x7f;
            }
            rgb[16383] = 7;
        }
        SEQUENCE.set(SEQUENCE.get() + 1);
        *sequence = SEQUENCE.get();
        return size as u64;
    }
    if size as usize == size_of::<LabRenderCanvas>() {
        assert_eq!(op, LAB_RENDER_SCENE as u32);
        // SAFETY: the window lends a complete initialized in/out record.
        let frame = unsafe { &mut *out.cast::<LabRenderCanvas>() };
        let mut faces = [[0u16; 8]; 20];
        let mut points = [[0i32; 2]; 3];
        let case = if cursor == deados_abi::LAB_RASTER_TAG {
            for (v, bytes) in points.iter_mut().flatten().zip(frame.rgb.chunks_exact(4)) {
                *v = i32::from_le_bytes(bytes.try_into().unwrap());
            }
            frame.scene = deados_abi::LAB_RASTER_SCENE;
            Case::Batch(Batch::raster(&points).unwrap())
        } else {
            assert_eq!(cursor & !255, LAB_CANVAS_TAG);
            let count = usize::from(cursor as u8);
            assert!((1..=20).contains(&count));
            for (word, pair) in faces.iter_mut().flatten().zip(frame.rgb.chunks_exact(2)) {
                *word = u16::from_le_bytes([pair[0], pair[1]]);
            }
            frame.scene = LAB_CANVAS_SCENE;
            FACES.set(FACES.get() + count);
            Case::Batch(Batch::canvas(&faces[..count]).unwrap())
        };
        CANVAS.with_borrow_mut(|(plan, memory)| {
            frame.sequence = plan.advance(DMA).unwrap();
            let n = plan.stage(memory, case).unwrap();
            plan.replay(memory, n).unwrap();
            plan.check_device(memory, case).unwrap();
            for (dst, pixel) in frame.rgb.chunks_exact_mut(3).zip(memory.colors()) {
                dst.copy_from_slice(&pixel.to_be_bytes()[1..]);
            }
        });
        frame.frequency = 10_000_000;
        frame.ticks = 1000 + u64::from(frame.sequence - 1);
        if FAULT.get() || (FAIL_SECOND.get() && SEQUENCE.get() == 1) {
            frame.rgb[12287] ^= 1;
        }
        SEQUENCE.set(SEQUENCE.get() + 1);
        frame.sequence = SEQUENCE.get();
        return size as u64;
    }
    assert_eq!(size as usize, size_of::<LabRenderScene>());
    assert_eq!(op, LAB_RENDER_SCENE as u32);
    #[cfg(feature = "gen6-coverage")]
    if cursor >> 48 == deados_abi::LAB_TRIANGLE_TAG >> 48 {
        let bytes = cursor.to_le_bytes();
        let points = core::array::from_fn(|i| [bytes[2 * i], bytes[2 * i + 1]]);
        let case = Case::Moving(super::intel_3d::Triangle::new(points).unwrap());
        // SAFETY: the provider passes an initialized tile, checked above.
        let frame = unsafe { &mut *out.cast::<LabRenderScene>() };
        RING.with_borrow_mut(|(plan, memory)| {
            plan.advance(DMA).unwrap();
            let n = plan.stage(memory, case).unwrap();
            plan.replay(memory, n).unwrap();
            plan.check_device(memory, case).unwrap();
            for (dst, pixel) in frame.rgb.chunks_exact_mut(3).zip(memory.colors()) {
                dst.copy_from_slice(&pixel.to_be_bytes()[1..]);
            }
        });
        frame.scene = deados_abi::LAB_TRIANGLE_SCENE;
        SEQUENCE.set(SEQUENCE.get() + 1);
        frame.sequence = SEQUENCE.get();
        return size as u64;
    }
    let tile = ((cursor >> 8) & 3) as u8;
    let count = (cursor & 255) as usize;
    assert_eq!(
        cursor,
        LAB_BATCH_TAG | (u64::from(tile) << 8) | count as u64
    );
    assert!((1..=20).contains(&count));
    // SAFETY: the batch loop lends the entire aligned request exclusively.
    let frame = unsafe { &mut *out.cast::<LabRenderScene>() };
    let mut faces = [[0u16; 8]; 20];
    for (word, pair) in faces.iter_mut().flatten().zip(frame.rgb.chunks_exact(2)) {
        *word = u16::from_le_bytes([pair[0], pair[1]]);
    }
    FACES.set(FACES.get() + count);
    let case = Case::Batch(Batch::new(tile, &faces[..count]).unwrap());
    RING.with_borrow_mut(|(plan, memory)| {
        frame.sequence = plan.advance(DMA).unwrap();
        assert_eq!((frame.sequence - 1) % 4, u32::from(tile));
        let n = plan.stage(memory, case).unwrap();
        plan.replay(memory, n).unwrap();
        plan.check_device(memory, case).unwrap();
        for (dst, pixel) in frame.rgb.chunks_exact_mut(3).zip(memory.colors()) {
            dst.copy_from_slice(&pixel.to_be_bytes()[1..]);
        }
    });
    frame.scene = LAB_BATCH_SCENE;
    frame.frequency = 10_000_000 + u64::from(BAD_CLOCK.get() && frame.sequence == 2);
    let pose = u64::from(frame.sequence - 1) / 4;
    frame.ticks = if pose < 8 { 50_000 } else { 1000 + pose };
    if FAULT.get() && frame.sequence == 10 {
        frame.rgb[3 * 0x106..3 * 0x107].copy_from_slice(&[0x2d, 0x94, 0xc2]);
    }
    SEQUENCE.set(SEQUENCE.get() + 1);
    frame.sequence = SEQUENCE.get();
    u64::from(size)
}

#[test]
fn automated_comparison_uses_one_contiguous_sequence() {
    assert_eq!(
        batch::compare().unwrap().trim(),
        "gen6-compare-v1 128 120 1 640 10000000 1000 1000 106 1000 1000 427"
    );
    assert_eq!(FACES.get(), 1278 + 2672);
}

#[test]
fn automated_comparison_stops_at_first_bad_pixel() {
    FAULT.set(true);
    assert!(batch::compare().is_none());
    assert_eq!(SEQUENCE.get(), 1);
}

#[test]
fn one_canvas_submission_per_pose_and_repeat() {
    let mut ctx = Context::new(mesh::SIDE, mesh::SIDE);
    let mut surface = Surface::default();
    let mut window = batch::Comparison::new(&mut surface, batch::Mode::Canvas);
    for step in 0..128 {
        let (pixels, sequence) = window.render(&mut ctx, &mut surface, step).unwrap();
        assert_eq!(sequence as usize, step + 1);
        assert_eq!(pixels, surface.pixels());
    }
    assert_eq!(FACES.get(), 1278);
    MESSAGE.with_borrow(|s| {
        assert!(
            s.contains("canvas matched=128") && s.ends_with("driver=106"),
            "{s}"
        )
    });
    let (pixels, seq) = window.render(&mut ctx, &mut surface, 2).unwrap();
    assert_eq!(seq, 129);
    assert!(mesh::draw(&mut ctx, &mut surface, 2));
    assert_eq!(pixels, surface.pixels());
}

#[test]
fn corrupt_last_canvas_pixel_stops_window() {
    FAULT.set(true);
    let mut ctx = Context::new(mesh::SIDE, mesh::SIDE);
    let mut surface = Surface::default();
    let mut window = batch::Comparison::new(&mut surface, batch::Mode::Canvas);
    assert!(window.render(&mut ctx, &mut surface, 0).is_none());
}

#[test]
fn four_draws_per_pose_and_repeat() {
    let mut ctx = Context::new(mesh::SIDE, mesh::SIDE);
    let mut surface = Surface::default();
    let mut window = batch::Comparison::new(&mut surface, batch::Mode::Visible);
    for step in 0..128 {
        let (pixels, sequence) = window.render(&mut ctx, &mut surface, step).unwrap();
        assert_eq!(sequence as usize, 4 * (step + 1));
        assert_eq!(pixels, surface.pixels());
    }
    assert_eq!(FACES.get(), 2672);
    // Median of four calls per pose, averaged over poses 67 and 68.
    MESSAGE.with_borrow(|s| assert!(s.ends_with("driver=427"), "{s}"));
    let (pixels, seq) = window.render(&mut ctx, &mut surface, 2).unwrap();
    assert_eq!(seq, 516);
    assert!(mesh::draw(&mut ctx, &mut surface, 2));
    assert_eq!(pixels, surface.pixels());
}

#[test]
fn clock_change_rejects_the_frame() {
    BAD_CLOCK.set(true);
    let mut ctx = Context::new(mesh::SIDE, mesh::SIDE);
    let mut surface = Surface::default();
    let mut window = batch::Comparison::new(&mut surface, batch::Mode::Visible);
    assert!(window.render(&mut ctx, &mut surface, 0).is_none());
    MESSAGE.with_borrow(|s| assert!(s.contains("rejected step=0 tile=1")));
}

#[test]
fn wrong_overlap_color_stops_window() {
    FAULT.set(true);
    let mut ctx = Context::new(mesh::SIDE, mesh::SIDE);
    let mut surface = Surface::default();
    let mut window = batch::Comparison::new(&mut surface, batch::Mode::Visible);
    for step in 0..=2 {
        assert_eq!(
            window.render(&mut ctx, &mut surface, step).is_some(),
            step < 2
        );
    }
}

#[test]
fn spans_match_scalar_coverage_across_tiles_and_layers() {
    // Sample all the way to x=0 and x=63, including horizontal edges,
    // vertical edges, single-pixel slivers, and overlapping layers.
    let mut seed = 41u32;
    let mut coord = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) % 511 + 1) as u16
    };
    for pass in 0..256 {
        let mut faces = Vec::new();
        if pass == 0 {
            faces.push([1, 1, 511, 1, 1, 509, 0, 0x100]);
            faces.push([509, 3, 509, 511, 3, 3, 0, 0]);
        }
        while faces.len() < 1 + pass % 20 {
            let f = [
                coord(),
                coord(),
                coord(),
                coord(),
                coord(),
                coord(),
                0,
                coord(),
            ];
            if Batch::new(0, &[f]).is_some() {
                faces.push(f);
            }
        }
        assert!(Batch::new(0, &faces).is_some());
        let mut expected = [0u32; 4];
        for y in 0..64 {
            for x in 0..64 {
                let mut best = 2;
                let mut winner = 0;
                for (i, face) in faces.iter().enumerate() {
                    let [a, b, c, d, e, f, _, layer] = face.map(i32::from);
                    let inside = |u, v, s, t| (s - u) * (8 * y + 4 - v) > (t - v) * (8 * x + 4 - u);
                    if layer >> 8 < best
                        && inside(a, b, c, d)
                        && inside(c, d, e, f)
                        && inside(e, f, a, b)
                    {
                        best = layer >> 8;
                        winner = 1 << i;
                    }
                }
                expected[(y / 32 * 2 + x / 32) as usize] |= winner;
            }
        }
        assert_eq!(
            crate::visibility::masks(&faces),
            Some(expected),
            "pass {pass}"
        );
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn shared_provider_replays_both_sizes_and_rejects_bad_readback() {
    use crate::provider::{GL, source};
    let mut device = deados_softgl::CoverageSource::new(source::<GL>());
    for (right, bottom) in [(253, 254), (509, 318), (253, 254), (509, 510)] {
        let tri = [[1, 8], [right, 9], [9, bottom]].map(|xy| xy.map(|v| v as f32 / 8.0));
        let mask = device.tile(tri).unwrap();
        for y in 0..64 {
            for x in 0..64 {
                let (u, v) = (8 * x + 4, 8 * y + 4);
                let covered = (right - 1) * (v - 8) > u - 1
                    && (9 - right) * (v - 9) > (bottom - 9) * (u - right)
                    && -8 * (v - bottom) > (8 - bottom) * (u - 9);
                assert_eq!(
                    mask.contains(x as usize, y as usize),
                    covered,
                    "{right} at {x},{y}"
                );
            }
        }
    }
    assert_eq!(device.stats(), (4, 4));
    FAULT.set(true);
    let tri = [[0.125, 1.], [63.625, 1.125], [1.125, 39.75]];
    assert!(device.tile(tri).is_none());
    assert!(device.tile(tri).is_none());
    assert_eq!(device.stats(), (4, 4));
    assert_eq!(SEQUENCE.get(), 5);
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn signed_tiles_share_exact_edges_across_rows_and_columns() {
    use crate::provider::{D3D9, provider};
    let mut device = provider::<D3D9>();
    let [a, b, c, d] = [[0., 0.], [193., 0.], [193., 193.], [0., 193.]];
    let upper = device.tile([a, b, c]).unwrap();
    let lower = device.tile([a, c, d]).unwrap();
    assert!(device.stats().0 >= 16);
    for y in 0..196 {
        assert_eq!(upper.span(y), (y < 193).then_some((y, 192)));
        assert_eq!(lower.span(y), (1..193).contains(&y).then(|| (0, y - 1)));
        for x in 0..196 {
            assert_eq!(upper.contains(x, y), x < 193 && y <= x);
            assert_eq!(lower.contains(x, y), y < 193 && x < y);
        }
    }
    assert!(!upper.contains(usize::MAX, usize::MAX));
    let offset = 1. / 256.;
    let shifted = device
        .tile([[0., offset], [193., 193. + offset], [0., 193.]])
        .unwrap();
    for y in 0..193 {
        assert!(!shifted.contains(y, y));
    }
    let clipped = device.tile([[-4095., -4095.], [1., 0.], [1., 1.]]).unwrap();
    assert!(clipped.contains(0, 0));
    assert!(!clipped.contains(1, 0));
    assert!(MESSAGE.take().contains("raster Gen6 readback"));
    FAULT.set(true);
    assert!(device.tile([a, c, d]).is_none());
    assert!(MESSAGE.take().contains("raster software fallback"));
    FAULT.set(false);
    assert!(device.tile([a, b, c]).is_none());
    assert!(
        device
            .tile([[0.125, 1.], [31.625, 1.125], [1.125, 31.75]])
            .is_some()
    );
}

#[test]
fn signed_raster_rejects_bad_vertices_before_setup() {
    let n = 4096 * 256;
    assert!(Batch::raster(&[[-n, -n], [n, -n], [-n, n]]).is_some());
    for x in [i32::MIN, -n - 1, n + 1, i32::MAX] {
        assert!(Batch::raster(&[[x, 0], [1, 1], [0, 1]]).is_none());
    }
    assert!(Batch::raster(&[[0, 0], [0, 1], [1, 1]]).is_none());
    assert!(Batch::raster(&[[0, 0], [1, 1], [2, 2]]).is_none());
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn flat_gl_draws_cross_tile_seams_and_recover_after_partial_readback() {
    use crate::provider::{GL, provider};
    use deados_softgl::{Command::*, Fixed as State};
    let draw = |use_provider, fail| {
        let mut c = Context::new(192, 192);
        let mut s = Surface::default();
        assert!(s.resize(192, 192));
        if use_provider {
            s.set_coverage_provider(provider::<GL>());
        }
        FAIL_SECOND.set(fail);
        c.submit(&mut s, Shade(0x1d00));
        c.submit(&mut s, Enable(0xc11, true));
        c.submit(&mut s, Fixed(State::Scissor([1, 3, 187, 182])));
        c.submit(&mut s, Enable(0xbe2, true));
        c.submit(&mut s, Fixed(State::Blend(1, 1)));
        let [a, b, d, e] = [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]];
        c.submit(&mut s, Begin(4));
        for (tri, color) in [([a, b, d], [0.25, 0., 0.]), ([a, d, e], [0., 0.25, 0.])] {
            c.submit(&mut s, Color(color));
            for v in tri {
                c.submit(&mut s, Vertex(v));
            }
        }
        c.submit(&mut s, End);
        assert_eq!(c.take_error(), 0);
        s
    };
    let reference = draw(false, false);
    assert_ne!(reference.rgba(4, 4), [0; 4]);
    assert_ne!(reference.rgba(4, 145), reference.rgba(145, 4));
    let recovered = draw(true, true);
    assert_eq!(SEQUENCE.get(), 2);
    assert_eq!(recovered.coverage_stats(), (1, 1));
    assert!(recovered.pixels() == reference.pixels());
    let complete = draw(true, false);
    assert_eq!(complete.coverage_stats(), (12, 14));
    assert!(complete.pixels() == reference.pixels());
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_two_textures_blend_after_replayed_arithmetic_or_late_rejection() {
    gl_texture_math("texture(a,uv)*tint+texture(b,vu)");
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_texture_channel_selection_and_subtraction() {
    gl_texture_math("(texture(a,uv).bgra*tint-texture(b,vu).argb).gbar");
    gl_texture_math("-texture(b,vu).rrrr+texture(a,uv)*tint");
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn weighted_pixels_use_four_fused_requests_and_discard_a_late_alpha_failure() {
    use crate::provider::{GL, provider};
    use deados_softgl::{PixelExpr, PixelOp};
    let tri = [[0., 0.], [24., 0.], [0., 24.]];
    let weighted = |i, weight| {
        PixelExpr::sample(i)
            .binary(PixelOp::Mul, PixelExpr::constant([weight; 4]))
            .unwrap()
    };
    for fail in [false, true] {
        let mut device = provider::<GL>().with_word_prefix(true);
        let samples = device
            .sample_inputs(
                [(1, 0xffff0000), (2, 0xff00ff00)].into_iter(),
                |src, color| src.sample(tri, [[0.; 2]; 3], |_, _| color),
            )
            .unwrap();
        let start = SEQUENCE.get();
        // 276 covered pixels. Reject the fourth channel of the short tile.
        FAIL_WORD.set(fail.then_some(start + 8));
        let result = device.pixel_colors(Some(&samples), || {
            weighted(1, 0.25).binary(PixelOp::Add, weighted(2, 0.5))
        });
        assert_eq!(FAIL_WORD.get(), None);
        if fail {
            assert!(result.is_none());
            assert_eq!(device.fused_tiles(), 7);
        } else {
            let colors = result.unwrap();
            assert_eq!(device.fused_tiles(), 8);
            assert_eq!(SEQUENCE.get() - start, 8);
            for y in 0..24 {
                for x in 0..24 {
                    assert_eq!(
                        colors.color(x, y),
                        (x + y < 23).then_some([0.25, 0.5, 0., 0.75])
                    );
                }
            }
        }
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn weighted_color_checks_the_entire_request_budget_before_starting() {
    use crate::provider::{GL, provider};
    use deados_softgl::{PixelExpr, PixelOp};
    let k = PixelExpr::constant([0.5; 4]);
    let side = |i| PixelExpr::sample(i).binary(PixelOp::Mul, k).unwrap();
    // 512*511/2 pixels fit. 513*512/2 would take 513 blocks at
    // eight requests each, exceeding the limit before a single word.
    for (width, fuse, fits) in [
        (512., false, true),
        (513., false, false),
        (513., true, true),
    ] {
        let mut device = provider::<GL>().with_word_prefix(fuse);
        let tri = [[0., 0.], [width, 0.], [0., width]];
        let samples = device
            .sample_inputs([(1, ()), (2, ())].into_iter(), |src, _| {
                src.sample(tri, [[0.; 2]; 3], |_, _| 0xffc04020)
            })
            .unwrap();
        let first = SEQUENCE.get() + 1;
        FAIL_WORD.set(Some(first));
        assert!(
            device
                .pixel_colors(Some(&samples), || side(1).binary(PixelOp::Add, side(2)))
                .is_none()
        );
        assert_eq!(FAIL_WORD.replace(None), (!fits).then_some(first));
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_depth_fetches_use_point_packets_and_recover_from_a_late_bad_mask() {
    use crate::texture_gl::DepthCase;
    for case in [
        DepthCase::Raw,
        DepthCase::Shadow,
        DepthCase::Projected,
        DepthCase::Stencil,
    ] {
        let reference = case.draw(false).unwrap();
        assert!(case.matches(&reference), "{case:?} reference");
        for bad in [false, true] {
            SEQUENCE.set(0);
            SHADE_CALLS.set(0);
            FAIL_SECOND.set(bad);
            let surface = case.draw(true).unwrap();
            FAIL_SECOND.set(false);
            assert_eq!(SHADE_CALLS.get(), 2, "{case:?} packets");
            assert!(case.matches(&surface), "{case:?} depth mask fault={bad}");
            assert_eq!(
                reference.pixels(),
                surface.pixels(),
                "{case:?} mask fault={bad}"
            );
        }
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_weights_both_samples_and_recovers_from_either_failed_stage() {
    for expression in [
        "texture(a,uv)*tint+texture(b,vu)*tint.bgra",
        "(texture(a,uv)+tint)*(texture(b,vu)*tint.bgra)",
    ] {
        let reference = crate::texture_gl::draw(expression, false).unwrap();
        for failure in [None, Some(9), Some(10)] {
            SEQUENCE.set(0);
            FAIL_WORD.set(failure);
            let surface = crate::texture_gl::draw(expression, true).unwrap();
            assert!(FAIL_WORD.get().is_none());
            assert_eq!(SEQUENCE.get(), failure.map_or(40, |n| n - 1 + 6));
            assert_eq!(reference.pixels(), surface.pixels());
        }
    }
}

#[cfg(feature = "gen6-coverage")]
fn gl_texture_math(expression: &str) {
    let draw = |gpu: bool, fail: bool| {
        SEQUENCE.set(0);
        // Two samples then four channels. Fail the first triangle's
        // alpha, after three successful arithmetic submissions.
        FAIL_WORD.set(fail.then_some(6));
        let s = crate::texture_gl::draw(expression, gpu).unwrap();
        assert!(FAIL_WORD.get().is_none());
        s
    };
    let reference = draw(false, false);
    assert_ne!(reference.rgba(0, 0), reference.rgba(15, 15));
    let accelerated = draw(true, false);
    assert_eq!(SEQUENCE.get(), 24);
    assert_eq!(reference.pixels(), accelerated.pixels());
    let recovered = draw(true, true);
    assert_eq!(SEQUENCE.get(), 11);
    assert_eq!(reference.pixels(), recovered.pixels());
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_block_color_terms_reach_the_gen6_pixel_program() {
    use crate::provider::{GL, provider};
    let mut c = Context::new(128, 128);
    let mut s = Surface::default();
    assert!(s.resize(128, 128));
    s.set_coverage_provider(provider::<GL>());
    let p = c.programs.create(None).unwrap();
    for (stage, src) in [
        (
            0x8b31,
            "#version 140\nin vec2 pos;out vec4 rgb; void main(){vec2 p=pos*0.5+0.5;rgb=vec4(p.x,p.y,1.0-p.x,1.0);gl_Position=vec4(pos,0.0,1.0);}",
        ),
        (
            0x8b30,
            "#version 140\nlayout(std140) uniform Tone { vec4 scale; vec4 bias; }; in vec4 rgb; out vec4 c; void main(){c=rgb*scale+bias;}",
        ),
    ] {
        let id = c.programs.create(Some(stage)).unwrap();
        c.programs.source(id, src.into()).unwrap();
        c.programs.compile(id).unwrap();
        c.programs.attach(p, id, true).unwrap();
        c.programs.delete(id, true).unwrap();
    }
    c.programs.bind_attrib(p, 0, "pos").unwrap();
    c.programs
        .feedback_varyings(p, 2, 0x8c8c, |i| Ok(["gl_Position", "rgb"][i]))
        .unwrap();
    c.programs.link(p).unwrap();
    c.programs.select(p).unwrap();
    c.programs.bind_block(p, 0, 7).unwrap();
    c.bind_buffer(0x8a11, 1);
    c.bind_indexed_buffer(0x8a11, 7, 1, None);
    let points = [[-1f32, -1.], [1., -1.], [1., 1.], [-1., 1.]];
    c.attrib_pointer(0, 2, 0x1406, false, 0, points.as_ptr().cast());
    c.enable_attrib(0, true);
    let first = SHADE_CALLS.get();
    // Capture the fan without rasterization. The resulting two independent
    // triangles become the vertex source of the second Intel draw.
    c.bind_buffer(0x8c8e, 2);
    c.buffer_data(0x8c8e, 192, 0x88e8, |b| b.fill(0));
    c.bind_indexed_buffer(0x8c8e, 0, 2, None);
    c.buffer_data(0x8a11, 32, 0x88e8, |b| b.fill(0));
    c.submit(&mut s, deados_softgl::Command::Enable(0x8c89, true));
    c.begin_feedback(4);
    // SAFETY: the four point pairs stay live throughout capture.
    unsafe {
        c.draw(&mut s, 6, 0, 4, None);
    }
    c.end_feedback();
    c.submit(&mut s, deados_softgl::Command::Enable(0x8c89, false));
    assert_eq!(c.take_error(), 0);
    assert_eq!(SHADE_CALLS.get(), first);
    assert_eq!(s.coverage_stats(), (0, 0));
    c.bind_indexed_buffer(0x8c8e, 0, 0, None);
    for pass in 0..2 {
        let mut terms = [1f32, 1., 1., 1., 0., 0., 0., 0.];
        terms[pass] = 0.5;
        terms[pass + 4] = 0.25;
        c.buffer_data(0x8a11, 32, 0x88e8, |b| {
            for (dst, k) in b.chunks_exact_mut(4).zip(terms) {
                dst.copy_from_slice(&k.to_le_bytes());
            }
        });
        if pass == 0 {
            // SAFETY: all four client vertex pairs remain live.
            unsafe {
                c.draw(&mut s, 6, 0, 4, None);
            }
        } else {
            c.bind_buffer(0x8892, 2);
            c.attrib_pointer(0, 2, 0x1406, false, 32, core::ptr::null());
            // SAFETY: buffer 2 contains six captured 32-byte records.
            unsafe {
                c.draw(&mut s, 4, 0, 6, None);
            }
        }
        assert_eq!(c.take_error(), 0);
        assert_eq!(SHADE_CALLS.get() - first, 6 * (pass + 1) as u32);
        for y in 0..128 {
            for x in 0..128 {
                let ramp = |i, k| {
                    let v = 2 * i + 1;
                    let level = if k == pass { v + 128 } else { 2 * v };
                    ((level * 255 + 256) / 512) as u8
                };
                assert_eq!(
                    s.rgba(x, y),
                    [ramp(x, 0), ramp(y, 1), ramp(127 - x, 2), 255]
                );
            }
        }
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_gradient_uses_replayed_pixel_shader_and_recovers_from_a_bad_tile() {
    use crate::provider::{GL, provider};
    use deados_softgl::Command::*;
    let draw = |gpu, fail| {
        let mut c = Context::new(128, 128);
        let mut s = Surface::default();
        assert!(s.resize(128, 128));
        if gpu {
            s.set_coverage_provider(provider::<GL>());
        }
        FAIL_SECOND.set(fail);
        c.submit(&mut s, Shade(0x1d01));
        c.submit(&mut s, Begin(6));
        for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
            c.submit(&mut s, Color([u, v, 1. - u]));
            c.submit(&mut s, Vertex([u * 2. - 1., v * 2. - 1., 0.]));
        }
        c.submit(&mut s, End);
        assert_eq!(c.take_error(), 0);
        s
    };
    let reference = draw(false, false);
    let fallback = draw(true, true);
    assert_eq!(SEQUENCE.get(), 8);
    assert_eq!(SHADE_CALLS.get(), 2);
    assert_eq!(fallback.coverage_stats(), (7, 8));
    assert!(fallback.pixels() == reference.pixels());
    let shaded = draw(true, false);
    assert_eq!(shaded.coverage_stats(), (6, 14));
    assert!(shaded.pixels() == reference.pixels());
    assert_eq!(SHADE_CALLS.get(), 8);
    for y in 0..128 {
        for x in 0..128 {
            let ramp = |i| (((2 * i + 1) * 255 + 128) / 256) as u8;
            assert_eq!(shaded.rgba(x, y), [ramp(x), ramp(y), ramp(127 - x), 255]);
        }
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn texture_windows_replay_negative_slope_alpha_reupload_and_failure() {
    use crate::provider::{D3D, provider};
    let tri = [[0., 0.], [128., 0.], [0., 128.]];
    let uv = [[0., 32.], [64., 32.], [0., 0.]];
    let mut device = provider::<D3D>();
    for blue in [7, 211] {
        let tile = device
            .sample(tri, uv, |x, y| {
                0x80000000 | ((x as u32 & 255) << 16) | ((y as u32 & 255) << 8) | blue
            })
            .unwrap();
        for y in 0..128 {
            for x in 0..128 {
                let actual = tile
                    .color(x, y)
                    .map(|c| c.map(|v| (v * 255.).round() as u8));
                let expected =
                    (x + y < 127).then_some([(x / 2) as u8, 31 - (y / 4) as u8, blue as u8, 128]);
                assert_eq!(actual, expected, "sample at {x},{y}");
            }
        }
    }
    SEQUENCE.set(0);
    FAIL_SECOND.set(true);
    let mut failing = provider::<D3D>();
    assert!(failing.sample(tri, uv, |_, _| 0xff123456).is_none());
    assert_eq!(SEQUENCE.get(), 2);
    assert!(
        failing
            .sample(tri, uv, |_, _| panic!("retired callback"))
            .is_none()
    );
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_mip_pair_replays_and_recovers_from_a_bad_second_level() {
    use crate::provider::{GL, provider};
    use deados_softgl::{Command::*, Fixed as State};
    let draw = |gpu, filter| {
        let mut c = Context::new(8, 8);
        let mut s = Surface::default();
        assert!(s.resize(8, 8));
        if gpu {
            s.set_coverage_provider(provider::<GL>());
        }
        const TEX: u32 = 0xde1;
        for i in 0..=4 {
            c.image(TEX, i, 4, [16 >> i; 2], 0, |x, y| {
                [
                    i as u8 * 50,
                    20 * (x % 8) as u8,
                    16 * (y % 8) as u8,
                    i as u8 * 60,
                ]
            });
        }
        for cmd in [
            Fixed(State::Parameter(TEX, 0x2801, filter)),
            Enable(TEX, true),
            Color([1.; 3]),
            Begin(6),
        ] {
            c.submit(&mut s, cmd);
        }
        // Both components move two base texels per pixel along X.
        // The squared footprint is 8, exactly halfway between levels 1 and 2.
        for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
            c.submit(&mut s, Tex([u, 1. - u, 0., 1.]));
            c.submit(&mut s, Vertex([u * 2. - 1., v * 2. - 1., 0.]));
        }
        c.submit(&mut s, End);
        assert_eq!(c.take_error(), 0);
        s
    };
    let frame = draw(true, 0x2702);
    assert_eq!(SHADE_CALLS.get(), 4);
    assert!(frame.pixels() == draw(false, 0x2702).pixels());
    for x in 0..8 {
        let y = 7 - x;
        assert_eq!(
            frame.rgba(x, 3),
            [75, (10 * (x + x / 2)) as u8, (8 * (y + y / 2)) as u8, 255]
        );
    }
    let tie = draw(true, 0x2700);
    assert_eq!(tie.rgba(0, 0)[0], 50);
    assert_eq!(SHADE_CALLS.get(), 6);
    // Fractional bilinear filtering requires unrounded intermediates.
    assert!(draw(true, 0x2703).pixels() == draw(false, 0x2703).pixels());
    assert_eq!(SHADE_CALLS.get(), 6);
    SEQUENCE.set(0);
    FAIL_SECOND.set(true);
    assert!(draw(true, 0x2702).pixels() == frame.pixels());
    assert_eq!(SHADE_CALLS.get(), 8);
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn gl_fixed_point_sampling_wraps_and_modulates_before_readback() {
    use crate::provider::{GL, provider};
    use deados_softgl::{Command::*, Fixed as State};
    let draw = |gpu, vary| {
        let mut c = Context::new(64, 64);
        let mut s = Surface::default();
        assert!(s.resize(64, 64));
        if gpu {
            s.set_coverage_provider(provider::<GL>());
        }
        const TEX: u32 = 0xde1;
        c.image(TEX, 0, 4, [2, 2], 0, |x, y| {
            [200 * x as u8, 160 * y as u8, 40, 255]
        });
        for cmd in [
            Fixed(State::Parameter(TEX, 0x2801, 0x2600)),
            Fixed(State::Parameter(TEX, 0x2800, 0x2600)),
            Enable(TEX, true),
            Shade(0x1d01),
            Begin(6),
        ] {
            c.submit(&mut s, cmd);
        }
        for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
            c.submit(&mut s, Color([if vary { u } else { 0.5 }, 0.25, 1.]));
            c.submit(&mut s, Tex([u * 2. - 0.5, 1. - v, 0., 1.]));
            c.submit(&mut s, Vertex([u * 2. - 1., v * 2. - 1., 0.]));
        }
        c.submit(&mut s, End);
        assert_eq!(c.take_error(), 0);
        s
    };
    let frame = draw(true, false);
    assert_eq!(SHADE_CALLS.get(), 2);
    assert!(frame.pixels() == draw(false, false).pixels());
    assert_eq!(frame.rgba(0, 0), [100, 40, 40, 255]);
    assert_eq!(frame.rgba(0, 63), [100, 0, 40, 255]);
    assert!(draw(true, true).pixels() == draw(false, true).pixels());
    assert_eq!(SHADE_CALLS.get(), 2);
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn compute_texels_use_all_four_channels_and_retire_partial_readbacks() {
    use crate::provider::{D3D, provider};
    let mut device = provider::<D3D>();
    let mut pixels = [0; 4096];
    let mut texels = core::array::from_fn(|i| (i as u32).wrapping_mul(0x87532101));
    texels[255] = 0xff112233;
    assert!(device.fetch(&texels, &mut pixels[..256]).is_none());
    assert_eq!(SHADE_CALLS.get(), 0);
    device.fetch(&texels, &mut pixels).unwrap();
    for y in 0..16 {
        assert_eq!(pixels[64 * y..64 * y + 16], texels[16 * y..16 * y + 16]);
    }
    assert_eq!(device.stats(), (1, 1));
    FAIL_SECOND.set(true);
    assert!(device.fetch(&texels, &mut pixels).is_none());
    assert!(!device.accepts_fetch());
    assert!(device.fetch(&texels, &mut pixels).is_none());
    assert_eq!(SHADE_CALLS.get(), 2);
    assert_eq!(device.stats(), (1, 1));
    let mut dst = [0; 64];
    device
        .reduce(
            [16, 16],
            &texels,
            &mut dst,
            deados_softgl::MipFilter::Linear,
        )
        .unwrap();
    assert_eq!(device.stats(), (2, 3));
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn mip_generation_filters_all_channels_and_restarts_after_a_failed_tile() {
    use crate::provider::{D3D, provider};
    use deados_softgl::MipFilter::*;
    let src: Vec<_> = (0..512u32)
        .map(|i| (i * 131).wrapping_mul(0x87532101))
        .collect();
    let mut device = provider::<D3D>();
    let mut dst = [0; 128];
    let mut expected = [0; 128];
    for filter in [Linear, LinearEven] {
        for (i, p) in expected.iter_mut().enumerate() {
            let at = (i / 16) * 64 + (i % 16) * 2;
            *p = u32::from_le_bytes(core::array::from_fn(|c| {
                let mean = [at, at + 1, at + 32, at + 33]
                    .iter()
                    .map(|&j| src[j].to_le_bytes()[c] as f32)
                    .sum::<f32>()
                    * 0.25;
                if filter == Linear {
                    mean.round() as u8
                } else {
                    mean.round_ties_even() as u8
                }
            }));
        }
        device.reduce([32, 16], &src, &mut dst, filter).unwrap();
        assert_eq!(dst, expected);
    }
    assert_eq!(device.stats(), (4, 4));
    let mut tail = [0; 2];
    device
        .reduce([1, 4], &[0, 1, 1, 2], &mut tail, LinearEven)
        .unwrap();
    assert_eq!(tail, [0, 2]);
    assert_eq!(device.stats(), (5, 5));
    device
        .reduce([5, 1], &[0, 4, 8, 12, 16], &mut tail, Linear)
        .unwrap();
    assert_eq!(tail, [3, 13]);
    device
        .reduce([4, 1], &[0, 1, 2, 3], &mut tail, Point)
        .unwrap();
    assert_eq!(tail, [1, 3]);
    assert!(
        device
            .reduce([4, 1], &[0, 1, 2], &mut tail, Linear)
            .is_none()
    );
    assert_eq!(tail, [1, 3]);
    assert_eq!(SHADE_CALLS.get(), 5);
    SEQUENCE.set(0);
    FAIL_SECOND.set(true);
    let mut failing = provider::<D3D>();
    for _ in 0..2 {
        dst.fill(0x55667788);
        failing
            .reduce([32, 16], &src, &mut dst, LinearEven)
            .unwrap();
        assert_eq!(dst, expected);
        assert_eq!(SHADE_CALLS.get(), 7);
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn filtered_windows_keep_all_four_taps_and_reject_a_partial_result() {
    use crate::provider::{GL, provider};
    let tri = [[0., 0.], [128., 0.], [0., 128.]];
    let uv = [[0., 16.], [64., 16.], [0., -16.]];
    let ramp = |x: i32, y: i32| {
        0x7f000033 | ((x.clamp(0, 31) as u32 * 8) << 16) | ((y.clamp(0, 15) as u32 * 16) << 8)
    };
    let mut device = provider::<GL>();
    let result = device.filtered(tri, uv, true, ramp).unwrap();
    assert!(SHADE_CALLS.get() > 4);
    for y in 0..128 {
        for x in 0..128 {
            let red = (4 * x as i32 - 2).clamp(0, 248) as u8;
            let green = (246 - 4 * y as i32).clamp(0, 240) as u8;
            let rgba = result
                .color(x, y)
                .map(|c| c.map(|v| (v * 255.).round() as u8));
            assert_eq!(
                rgba,
                (x + y < 127).then_some([red, green, 51, 127]),
                "({x},{y})"
            );
        }
    }
    SEQUENCE.set(0);
    FAIL_SECOND.set(true);
    let mut failing = provider::<GL>();
    assert!(failing.filtered(tri, uv, true, ramp).is_none());
    assert_eq!(SEQUENCE.get(), 2);
    assert!(
        failing
            .filtered(tri, uv, true, |_, _| panic!("retired linear path"))
            .is_none()
    );
    assert!(failing.sample(tri, uv, ramp).is_some());
}

#[cfg(feature = "gen6-coverage")]
#[test]
#[cfg(word_shaders)]
fn raw_range_updates_match_the_interpreter_across_the_tile_boundary() {
    use crate::provider::{D3D, provider};
    let p = crate::program::Compute::parse(include_bytes!(env!("DEADOS_RAWMAP"))).unwrap();
    let mut device = provider::<D3D>();
    let a: [u32; 1046] = core::array::from_fn(|i| (i as u32 + 3).wrapping_mul(0xf923abcd));
    let mut expected = [0x12345678; 1104];
    let mut actual = expected;
    let views = [&a[..], &[], &[], &[]];
    for cb in [[0, 5, 0, 0], [24, 0x7fffffff, 0, 0]] {
        // End the view after the first word of the final Store2.
        p.dispatch([17, 1], &[&cb], views, &mut expected[16..1098])
            .unwrap();
        let start = SEQUENCE.get();
        p.map_words(
            [17, 1],
            &[&cb],
            views,
            &mut actual[16..1098],
            |base, ops, values, second, result| {
                assert!(second.is_some());
                device.words(base, ops, values, second, result)
            },
        )
        .unwrap();
        assert_eq!(SEQUENCE.get() - start, 4);
        assert_eq!(actual, expected);
    }
    for skip in [2, 0xfffffff0] {
        let before = actual;
        assert!(
            p.map_words(
                [17, 1],
                &[&[skip, 1, 0, 0]],
                views,
                &mut actual,
                |_, _, _, _, _| panic!("unaligned or wrapping address")
            )
            .is_none()
        );
        assert_eq!(actual, before);
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
#[cfg(word_shaders)]
fn sampled_color_shader_replays_all_channels_and_tile_edges() {
    sampled_math(include_bytes!(env!("DEADOS_COMBINED")), false);
}

#[cfg(all(feature = "gen6-coverage", word_shaders))]
#[test]
fn sampled_color_reorders_and_subtracts_on_both_profiles() {
    sampled_math(include_bytes!(env!("DEADOS_REORDER40")), true);
    sampled_math(include_bytes!(env!("DEADOS_REORDER41")), true);
}

#[cfg(all(feature = "gen6-coverage", word_shaders))]
fn sampled_math(code: &[u8], reorder: bool) {
    use crate::program::{Program, ZERO};
    use crate::provider::{D3D, provider};
    let ps = Program::parse(code, 0).unwrap();
    let mut device = provider::<D3D>();
    let tri = [[3., 7.], [98., 7.], [3., 55.]];
    let mut vertices = [ZERO; 3];
    for (v, [x, y]) in vertices.iter_mut().zip(tri) {
        v[1] = [(x - 3.) / 8., (y - 7.) / 8., 0., 0.];
    }
    let samples = device
        .sample_inputs(
            ps.sample_inputs(&vertices),
            |source, (slot, sampler, coords, offset)| {
                assert_eq!(offset, [0, 0]);
                source.sample(tri, coords, |x, y| {
                    let (x, y) = (x.rem_euclid(16) as u8, y.rem_euclid(16) as u8);
                    u32::from_be_bytes(match (slot, sampler) {
                        (126, 15) => [128 + x, 100 + 3 * x, 11 + y, 50 + x + y],
                        (127, 14) => [220 - y, 3 + y, 110 + x, 140 - y],
                        _ => panic!(),
                    })
                })
            },
        )
        .unwrap();
    for factor in [[0.4, 0.75, -0.5, 1.], [2., 1., 0.5, 0.125]] {
        let mut cb = ZERO;
        cb[0] = factor;
        let start = SEQUENCE.get();
        let colors = device
            .pixel_colors(Some(&samples), || ps.pixel_expression(&cb))
            .unwrap();
        let mut n = 0u32;
        for y in 0..60 {
            for x in 0..104 {
                let inside = x >= 3
                    && y >= 7
                    && 48 * (2 * x + 1) + 95 * (2 * y + 1) < 2 * (48 * 98 + 95 * 7);
                let expected = inside.then(|| {
                    n += 1;
                    let (u, v) = (((x - 3) / 8) as u8, ((y - 7) / 8) as u8);
                    let a = [100 + 3 * u, 11 + v, 50 + u + v, 128 + u];
                    let b = [3 + u, 110 + v, 140 - u, 220 - u];
                    core::array::from_fn(|i| {
                        if reorder {
                            f32::from(a[[2, 1, 0, 3][i]]) / 255. * factor[i]
                                - f32::from(b[(i + 3) % 4]) / 255.
                        } else {
                            f32::from(a[i]) / 255. * factor[i] + f32::from(b[i]) / 255.
                        }
                    })
                });
                assert_eq!(colors.color(x, y), expected, "{x},{y}");
            }
        }
        assert!(n > 256 && n % 256 != 0);
        assert_eq!(SEQUENCE.get() - start, 4 * n.div_ceil(256));
    }
}

#[cfg(all(feature = "gen6-coverage", word_shaders))]
#[test]
fn linked_texture_workload_checks_all_thirteen_programs() {
    let start = SEQUENCE.get();
    assert_eq!(crate::texture_compare::compare(), Ok(start + 406));
    assert_eq!(SEQUENCE.get(), start + 406);
}

#[cfg(all(feature = "gen6-coverage", word_shaders))]
#[test]
fn nine_masked_mad_swizzles_and_negates_samples() {
    let code = include_bytes!(env!("DEADOS_REORDER9"));
    let ps = crate::nine::Program::<false>::compile(
        code.chunks_exact(4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap())),
    )
    .unwrap();
    let mut constants = crate::nine::PixelConstants::default();
    constants.float[3] = [0.5, 0.25, 1., 2.];
    assert!(ps.pixel_expression(&constants).is_some());
}

#[cfg(all(feature = "gen6-coverage", word_shaders))]
#[test]
fn nine_two_reads_replay_full_shader_and_alpha() {
    let words: Vec<_> = include_bytes!(env!("DEADOS_DUAL"))
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect();
    let code = crate::shader_compare::DUAL;
    assert_eq!(words[0], code[0]);
    assert_eq!(words[1] & 0xffff, 0xfffe);
    assert_eq!(words[2 + (words[1] >> 16) as usize..], code[1..]);
    let first = SEQUENCE.get();
    assert_eq!(crate::shader_compare::compare(), Ok(first + 66));
    assert_eq!(SEQUENCE.get(), first + 66);
}

#[test]
#[cfg(word_shaders)]
fn live_compute_cases_match_interpreter_and_gen6_packets() {
    use crate::provider::{D3D, provider};
    let mut device = provider::<D3D>();
    for case in crate::compute_cases::CASES {
        let program = crate::program::Compute::parse(case.code()).unwrap();
        let data = case.data();
        let views = [&data.a[..], &data.b[..], &[], &[]];
        let groups = case.groups();
        let mut actual = vec![crate::compute_cases::GUARD; data.expected.len()];
        let mut cpu = actual.clone();
        program
            .dispatch(groups, &[&data.cb], views, &mut cpu)
            .unwrap();
        assert_eq!(cpu, data.expected, "interpreter {}", case.name());
        let start = device.stats().0;
        program
            .map_words(
                groups,
                &[&data.cb],
                views,
                &mut actual,
                |base, ops, values, second, result| device.words(base, ops, values, second, result),
            )
            .unwrap();
        assert_eq!(
            device.stats().0 - start,
            case.requests(),
            "count {}",
            case.name()
        );
        assert_eq!(actual, data.expected, "device {}", case.name());
    }
}

#[test]
#[cfg(word_shaders)]
fn guarded_compute_clips_dispatch_ids_and_skips_empty_work() {
    use crate::compute_cases::{Case::*, GUARD};
    use crate::provider::{D3D, provider};
    for case in [Clip, Inside] {
        let p = crate::program::Compute::parse(case.code()).unwrap();
        let data = case.data();
        let mut device = provider::<D3D>();
        let inputs = [&data.a[..]];
        for (width, height) in [
            (0, 7),
            (3, 0),
            (1, 16),
            (21, 1),
            (16, 16),
            (19, 15),
            (28, 19),
        ] {
            let cb = [width, height, 0x24681357, 0];
            let mut cpu = vec![GUARD; data.expected.len()];
            let mut gpu = cpu.clone();
            p.dispatch(case.groups(), &[&cb], inputs, &mut cpu).unwrap();
            let start = device.stats().0;
            let done = p.map_words(
                case.groups(),
                &[&cb],
                inputs,
                &mut gpu,
                |base, ops, values, second, result| device.words(base, ops, values, second, result),
            );
            let active = width.min(24) * height.min(16);
            assert_eq!(done.is_some(), active != 0);
            assert_eq!(device.stats().0 - start, u64::from(active.div_ceil(256)));
            assert_eq!(cpu, gpu, "{} {width} {height}", case.name());
            for (i, &v) in gpu.iter().enumerate() {
                if width == 0 || i as u32 % width >= 24 || i as u32 / width >= height.min(16) {
                    assert_eq!(v, GUARD);
                }
            }
        }
    }
}

#[test]
#[cfg(word_shaders)]
fn grid_compute_proves_disjoint_output_before_the_first_request() {
    use crate::compute_cases::{Case::*, GUARD};
    for (case, field, invalid) in [
        (Matrix40, 2, 23),           // adjacent rows overlap
        (Matrix41, 3, u32::MAX - 3), // first record plus row offset wraps
        (Matrix41, 0, 0x80000000),   // input row address wraps
        (RawTile, 1, 15 * 16),       // transposed writes collide
        (RawTile, 0, 401),           // unaligned source pitch
        (RawTile, 1, 0x40000000),    // raw byte address wraps
        (RowId, 0, 0),               // every row writes the same words
        (Pack40, 2, 3),              // next group row overlaps last group
        (Pack41, 3, 23),             // adjacent 24-thread blocks collide
        (Pack41, 3, 0x40000000),     // group index calculation wraps
        (Unpack, 1, 433),            // misaligned raw group stride
        (Broadcast, 2, 24),          // first index outside this group
        (Broadcast, 2, u32::MAX),
        (GroupColor, 1, 23), // reconstructed global rows overlap
    ] {
        let p = crate::program::Compute::parse(case.code()).unwrap();
        let mut data = case.data();
        data.cb[field] = invalid;
        let mut output = vec![GUARD; data.expected.len()];
        assert!(
            p.map_words(
                case.groups(),
                &[&data.cb],
                [&data.a, &data.b],
                &mut output,
                |_, _, _, _, _| panic!("unsafe layout {}", case.name())
            )
            .is_none()
        );
        assert!(output.iter().all(|v| *v == GUARD));
    }
}

#[test]
#[cfg(word_shaders)]
fn clipped_groups_preserve_local_ids_across_tile_and_packet_boundaries() {
    use crate::compute_cases::{Case::*, GUARD};
    use crate::provider::{D3D, provider};
    for case in [Pack40, Pack41] {
        let shader = crate::program::Compute::parse(case.code()).unwrap();
        let data = case.data();
        let mut device = provider::<D3D>();
        for (w, h) in [
            (1, 1),
            (2, 10),
            (6, 4),
            (7, 5),
            (17, 15),
            (22, 14),
            (26, 18),
        ] {
            let cb = [w, h, 5, 29];
            let mut cpu = vec![GUARD; 600];
            let mut gpu = cpu.clone();
            let input = [&data.a[..]];
            shader
                .dispatch(case.groups(), &[&cb], input, &mut cpu)
                .unwrap();
            let width = w.min(24);
            let lanes = width * h.min(16);
            let mut calls = 0;
            let execute = |fail: bool,
                           calls: &mut u32,
                           gpu: &mut [u32],
                           device: &mut deados_softgl::CoverageSource| {
                shader.map_words(
                    case.groups(),
                    &[&cb],
                    input,
                    gpu,
                    |base, ops, values, second, result| {
                        assert_eq!(second.is_none(), lanes == 1);
                        assert_eq!(base, *calls * 256);
                        *calls += 1;
                        for i in 0..256 {
                            let j = base + i as u32;
                            if j < lanes {
                                let (x, y) = (j % width, j / width);
                                assert_eq!(second.map_or(j, |keys| keys[i]), (x % 6) * 4 + y % 4);
                                assert_eq!(values[i], data.a[(y * w + x) as usize]);
                            } else {
                                assert_eq!((second.map_or(0, |keys| keys[i]), values[i]), (0, 0));
                            }
                        }
                        if fail && base + 256 >= lanes {
                            result.fill(!GUARD);
                            return None;
                        }
                        device.words(base, ops, values, second, result)
                    },
                )
            };
            assert!(execute(true, &mut calls, &mut gpu, &mut device).is_none());
            assert!(gpu.iter().all(|&v| v == GUARD));
            calls = 0;
            execute(false, &mut calls, &mut gpu, &mut device).unwrap();
            assert_eq!(calls, lanes.div_ceil(256));
            assert_eq!(cpu, gpu, "{} {w} {h}", case.name());
        }
    }
}

#[test]
#[cfg(word_shaders)]
fn shared_broadcast_reads_the_selected_writer_even_across_packet_boundaries() {
    use crate::compute_cases::{Case::Broadcast, GUARD};
    use crate::provider::{D3D, provider};
    let p = crate::program::Compute::parse(Broadcast.code()).unwrap();
    let data = Broadcast.data();
    let mut device = provider::<D3D>();
    for leader in [0, 5, 6, 18, 23] {
        let mut cb = data.cb;
        cb[2] = leader;
        let mut expected = vec![GUARD; data.expected.len()];
        let mut actual = expected.clone();
        let inputs = [&data.a[4..1468]];
        p.dispatch(Broadcast.groups(), &[&cb], inputs, &mut expected)
            .unwrap();
        p.map_words(
            Broadcast.groups(),
            &[&cb],
            inputs,
            &mut actual,
            |base, ops, values, second, result| {
                for (i, &v) in values.iter().enumerate() {
                    let j = base as usize + i;
                    let x = j % 24 / 6 * 6 + leader as usize % 6;
                    let y = j / 24 / 4 * 4 + leader as usize / 6;
                    let source = inputs[0].get((y * 25 + x) * 4).copied().unwrap_or(0);
                    assert_eq!(v, source, "leader {leader} lane {j}");
                }
                device.words(base, ops, values, second, result)
            },
        )
        .unwrap();
        assert_eq!(actual, expected);
    }
}

#[test]
#[cfg(word_shaders)]
fn grid_compute_checks_tails_and_preserves_partial_views_on_failure() {
    use crate::compute_cases::{Case::*, GUARD};
    use crate::provider::{D3D, provider};
    for case in [Matrix40, Matrix41, RawTile, RowId] {
        let shader = crate::program::Compute::parse(case.code()).unwrap();
        let data = case.data();
        let mut device = provider::<D3D>();
        let inputs = [&data.a[..data.a.len() / 2], &data.b[..data.b.len() / 3]];
        let mut expected = vec![GUARD; data.expected.len()];
        let end = if case == RowId { 313 } else { 1102 };
        shader
            .dispatch(case.groups(), &[&data.cb], inputs, &mut expected[3..end])
            .unwrap();
        for fail in [true, false] {
            let mut output = vec![GUARD; expected.len()];
            let mut calls = 0;
            let done = shader.map_words(
                case.groups(),
                &[&data.cb],
                inputs,
                &mut output[3..end],
                |base, ops, values, second, result| {
                    let active = if case == RowId { end - 3 } else { 384 };
                    assert_eq!(base, if calls % 2 == 0 { 0 } else { 256 });
                    let n = (active - base as usize).min(256);
                    for src in [Some(values), second].into_iter().flatten() {
                        assert!(src[n..].iter().all(|&v| v == 0));
                    }
                    if case == RawTile {
                        // This packet crosses row boundaries inside the tile.
                        for (i, &v) in second.unwrap()[..n].iter().enumerate() {
                            assert_eq!(v, (base + i as u32) / 24);
                        }
                    } else if case == RowId {
                        assert!(second.is_none());
                        assert_eq!(ops[1], [87 | 256, 0]);
                    }
                    calls += 1;
                    if fail && calls == case.requests() {
                        result.fill(!GUARD);
                        return None;
                    }
                    device.words(base, ops, values, second, result)
                },
            );
            assert_eq!(calls, case.requests(), "{}", case.name());
            if fail {
                assert!(done.is_none());
                assert!(output.iter().all(|&v| v == GUARD));
            } else {
                assert!(done.is_some());
                assert_eq!(output, expected, "{}", case.name());
            }
        }
    }
}

#[test]
#[cfg(word_shaders)]
fn two_stage_compute_rejects_late_failure_without_partial_stores() {
    use crate::compute_cases::{Case, GUARD};
    use crate::provider::{D3D, provider};
    for case in [
        Case::Weighted40,
        Case::Weighted41,
        Case::MixBits,
        Case::RawMix,
        Case::SharedTile,
        Case::SharedRow,
    ] {
        let shader = crate::program::Compute::parse(case.code()).unwrap();
        let data = case.data();
        let requests = case.requests();
        for failure in [requests - 1, requests] {
            let mut device = provider::<D3D>();
            let mut calls = 0;
            let mut output = vec![GUARD; data.expected.len()];
            let result = shader.map_words(
                case.groups(),
                &[&data.cb],
                [&data.a, &data.b],
                &mut output,
                |base, ops, values, second, result| {
                    assert_eq!(base, if calls % 4 < 2 { 0 } else { 256 });
                    assert_eq!(second.is_some(), calls % 2 == 1);
                    if base == 256 {
                        let tail = if case.groups()[1] == 1 { 16 } else { 128 };
                        assert!(values[tail..].iter().all(|v| *v == 0));
                        if let Some(b) = second {
                            assert!(b[tail..].iter().all(|v| *v == 0));
                        }
                    }
                    calls += 1;
                    if calls == failure {
                        result.fill(!GUARD);
                        return None;
                    }
                    device.words(base, ops, values, second, result)
                },
            );
            assert_eq!(calls, failure, "{}", case.name());
            assert_eq!(result, None);
            assert!(output.iter().all(|v| *v == GUARD));
        }
    }
}

#[test]
#[cfg(word_shaders)]
fn compute_modifiers_preserve_signed_zero_and_roll_back_late_failures() {
    use crate::compute_cases::{Case, GUARD};
    use crate::provider::{D3D, provider};
    let case = Case::Magnitude;
    let shader = crate::program::Compute::parse(case.code()).unwrap();
    let mut device = provider::<D3D>();
    let mut data = case.data();
    data.a[1] = 0;
    data.b[3] = 0;
    data.expected[0] = (-0.0f32).to_bits();
    let mut output = vec![GUARD; data.expected.len()];
    let tail = 4 * 260 + 1;
    let normal = data.a[tail];
    // The short tile of the first component sees the bad input only
    // after a valid full tile has already been submitted.
    for (bits, fail_at, expected_calls) in [
        (1, None, 1),
        (f32::NAN.to_bits(), None, 1),
        (normal, Some(8), 8),
        (normal, None, 8),
    ] {
        data.a[tail] = bits;
        let mut calls = 0;
        let result = shader.map_words(
            case.groups(),
            &[&data.cb],
            [&data.a[..], &data.b[..]],
            &mut output,
            |base, ops, values, second, result| {
                calls += 1;
                if Some(calls) == fail_at {
                    return None;
                }
                device.words(base, ops, values, second, result)
            },
        );
        assert_eq!(calls, expected_calls);
        if bits == normal && fail_at.is_none() {
            assert_eq!(result, Some(()));
            assert_eq!(output, data.expected);
        } else {
            assert_eq!(result, None);
            assert!(output.iter().all(|&word| word == GUARD));
        }
    }
}

#[test]
#[cfg(word_shaders)]
fn float_compute_replays_across_tiles_and_swapped_inputs() {
    use crate::provider::{D3D, provider};
    let mut device = provider::<D3D>();
    let a: [u32; 1096] = core::array::from_fn(|i| ((i as f32 - 552.) / 17.).to_bits());
    let b: [u32; 1088] = core::array::from_fn(|i| ((i as f32 - 63.) / 131.).to_bits());
    let cb = [1.5f32, -2.5, 0.125, -0.0625].map(f32::to_bits);
    let mut expected = [0x12345678; 1104];
    let mut actual = expected;
    use crate::compute_cases::Case;
    for case in [
        Case::Float41,
        Case::Float40,
        Case::Weighted41,
        Case::Weighted40,
    ] {
        let weighted = matches!(case, Case::Weighted40 | Case::Weighted41);
        let p = crate::program::Compute::parse(case.code()).unwrap();
        for (groups, left, right) in [
            (17, &a[4..], &b[8..]),
            (7, &b[8..], &a[4..]),
            (18, &a[4..], &[][..]),
        ] {
            let views = [left, right, &[], &[]];
            expected.fill(0x12345678);
            actual.fill(0x12345678);
            p.dispatch([groups, 1], &[&cb], views, &mut expected[16..1100])
                .unwrap();
            let start = SEQUENCE.get();
            p.map_words(
                [groups, 1],
                &[&cb],
                views,
                &mut actual[16..1100],
                |base, ops, values, second, result| {
                    if weighted {
                        let paired = (SEQUENCE.get() - start) % 2 == 1;
                        assert_eq!(second.is_some(), paired);
                        assert_eq!(ops[0][0], 184);
                        assert_eq!(ops[1], if paired { [640, 0] } else { [0, 0] });
                    } else {
                        assert!(second.is_some());
                        assert_eq!(ops[0], [696, 0]);
                    }
                    device.words(base, ops, values, second, result)
                },
            )
            .unwrap();
            let blocks = if groups == 7 { 4 } else { 8 };
            assert_eq!(
                SEQUENCE.get() - start,
                blocks * if weighted { 2 } else { 1 }
            );
            assert_eq!(actual, expected, "{}", case.name());
            if weighted {
                actual.fill(0x12345678);
                let start = SEQUENCE.get();
                p.map_word_stages(
                    [groups, 1],
                    &[&cb],
                    views,
                    &mut actual[16..1100],
                    true,
                    |base, ops, values, second, result| {
                        assert!(second.is_some());
                        assert_eq!(ops[0][0], 184 | deados_abi::WORD_WRITE_SECOND);
                        assert_eq!(ops[1][0], 184);
                        assert_eq!(ops[2], [640, 0]);
                        device.words(base, ops, values, second, result)
                    },
                )
                .unwrap();
                assert_eq!(SEQUENCE.get() - start, blocks);
                assert_eq!(actual, expected, "fused {}", case.name());
            }
        }
    }
}

#[test]
#[cfg(word_shaders)]
fn paired_vector_shader_shares_the_sampler_with_scalar_dispatches() {
    use crate::provider::{D3D, provider};
    let p = crate::program::Compute::parse(include_bytes!(env!("DEADOS_PAIR"))).unwrap();
    let mut device = provider::<D3D>();
    let a: [u32; 1096] = core::array::from_fn(|i| (i as u32 + 3).wrapping_mul(0xf923abcd));
    let b: [u32; 1040] = core::array::from_fn(|i| (i as u32 + 17).wrapping_mul(0x0307ffff));
    let cb = [1, 0xdeadbeef, 0xffffffff, 0x80000000];
    let mut expected = [0x12345678; 1104];
    let mut actual = expected;
    for (groups, left, right) in [
        (17, &a[4..], &b[8..]),
        (7, &b[8..], &a[4..]),
        (18, &a[4..], &[][..]),
    ] {
        let views = [left, right, &[], &[]];
        p.dispatch([groups, 1], &[&cb], views, &mut expected[16..1100])
            .unwrap();
        let first = SEQUENCE.get();
        p.map_words(
            [groups, 1],
            &[&cb],
            views,
            &mut actual[16..1100],
            |base, ops, values, second, result| {
                assert!(second.is_some());
                device.words(base, ops, values, second, result)
            },
        )
        .unwrap();
        assert_eq!(SEQUENCE.get() - first, if groups == 7 { 4 } else { 8 });
        assert_eq!(actual, expected);
    }
    let fields = crate::program::Compute::parse(include_bytes!(env!("DEADOS_FIELDS"))).unwrap();
    let views = [&a[..], &b[..], &[], &[]];
    fields
        .dispatch([17, 1], &[], views, &mut expected[16..1100])
        .unwrap();
    let start = SEQUENCE.get();
    fields
        .map_words(
            [17, 1],
            &[],
            views,
            &mut actual[16..1100],
            |base, ops, values, second, result| {
                assert!(second.is_some());
                device.words(base, ops, values, second, result)
            },
        )
        .unwrap();
    assert_eq!(SEQUENCE.get() - start, 4);
    assert_eq!(actual, expected);
    let before = actual;
    let first = SEQUENCE.get();
    assert!(
        p.map_words(
            [17, 1],
            &[&cb],
            [&a, &b, &[], &[]],
            &mut actual[16..1100],
            |base, ops, values, second, result| {
                if SEQUENCE.get() == first + 7 {
                    return None;
                }
                device.words(base, ops, values, second, result)
            }
        )
        .is_none()
    );
    assert_eq!(SEQUENCE.get(), first + 7);
    assert_eq!(actual, before);
    let mut result = [0; 256];
    let mut ops = [[0; 2]; 8];
    ops[0] = [30, 1];
    device.words(0, &ops, &[7; 256], None, &mut result).unwrap();
    assert_eq!(result, [8; 256]);
}

#[cfg(all(feature = "gen6-coverage", word_shaders))]
#[test]
fn streamed_geometry_reaches_the_gen6_pixel_program() {
    use crate::packing::{Declaration, Entry, Writer};
    use crate::program::{Program, ZERO};
    use crate::provider::{D3D, provider};
    let gs = Program::parse(include_bytes!(env!("DEADOS_GS")), 2).unwrap();
    let vs = Program::parse(include_bytes!(env!("DEADOS_VS")), 1).unwrap();
    let ps = Program::parse(include_bytes!(env!("DEADOS_PS")), 0).unwrap();
    let field = |name: *const u8, count| Entry {
        stream: 0,
        name,
        index: 0,
        start: 0,
        count,
        slot: 0,
    };
    // A one-word hole between attributes and another at the end.
    let entries = [
        field(c"sv_position".as_ptr().cast(), 4),
        field(core::ptr::null(), 1),
        field(c"COLOR".as_ptr().cast(), 4),
    ];
    // SAFETY: entries point to static terminated strings or describe a gap.
    let decl = unsafe { Declaration::resolve(&gs.outputs, &entries, &[40], false) }.unwrap();
    let mut buffer = [0x5a; 336];
    let mut filled = 16;
    let mut input = [ZERO; 3];
    for (i, v) in input.iter_mut().enumerate() {
        v[0] = [
            if i == 1 { 1. } else { -1. },
            if i == 2 { -1. } else { 1. },
            0.,
            1.,
        ];
        v[1][i] = 1.;
        v[1][3] = 1.;
    }
    let mut constants = ZERO;
    constants[0] = [0.5, 0.5, 1., 1.];
    constants[1] = [-0.5, 0.5, 0., 0.];
    let mut writer = Writer {
        decl: &decl,
        targets: [Some((&mut buffer, &mut filled)), None, None, None],
    };
    // The second invocation has room for only two vertices. Neither
    // triangle can be appended and all padding must survive.
    for invocation in 0..2 {
        gs.triangles(&input, invocation, &constants, |tri| {
            assert_eq!(writer.primitive(&tri), invocation == 0);
            Some(())
        })
        .unwrap();
    }
    assert_eq!(filled, 256);
    for (i, b) in buffer.iter().enumerate() {
        if !(16..256).contains(&i) || matches!((i-16)%40,16..=19|36..=39) {
            assert_eq!(*b, 0x5a);
        }
    }
    let mut device = provider::<D3D>();
    let start = SHADE_CALLS.get();
    for j in 0..2 {
        let vertices = core::array::from_fn(|i| {
            let at = 16 + (j * 3 + i) * 40;
            let load = |offset: usize| {
                core::array::from_fn(|lane| {
                    let p = at + offset + lane * 4;
                    f32::from_le_bytes(buffer[p..p + 4].try_into().unwrap())
                })
            };
            let mut v = ZERO;
            v[0] = load(0);
            v[1] = load(20);
            vs.run_vertex(
                &v,
                &[[1.; 4], ZERO[0], ZERO[0], ZERO[0]],
                &[],
                |_, _| panic!(),
            )
        });
        let colors = ps
            .affine(&vertices, &[[0.5, 1., 1., 1.], ZERO[0], ZERO[0], ZERO[0]])
            .unwrap();
        let screen = vertices.map(|v| [8. + 16. * (1. + v[0][0]), 8. + 16. * (1. - v[0][1])]);
        let tile = device.shade(screen, colors).unwrap();
        let origin = 8 + j * 16;
        for y in 0..48 {
            for x in 0..64 {
                let expected = (x >= origin && y >= origin && x + y < 2 * origin + 15).then(|| {
                    let a = 2 * (x - origin) + 1;
                    let b = 2 * (y - origin) + 1;
                    [
                        ((b * 255 + 32) / 64) as u8,
                        ((a * 255 + 16) / 32) as u8,
                        (((32 - a - b) * 255 + 16) / 32) as u8,
                        255,
                    ]
                });
                assert_eq!(
                    tile.color(x, y)
                        .map(|p| p.map(|v| (v * 255.).round() as u8)),
                    expected,
                    "{j}: {x},{y}"
                );
            }
        }
    }
    assert_eq!(SHADE_CALLS.get() - start, 2);
}

#[cfg(all(feature = "gen6-coverage", word_shaders))]
#[test]
fn sdk_compute_shaders_match_the_interpreter_through_gen6_packets() {
    use crate::provider::{D3D, provider};
    let mut device = provider::<D3D>();
    let input: [u32; 528] = core::array::from_fn(|i| (i as u32 + 1).wrapping_mul(0xf0000007));
    let views = [&input[3..523], &[], &[], &[]];
    let mut expected = [0xbadbeef; 528];
    let mut actual = expected;
    for code in [
        include_bytes!(env!("DEADOS_CS")).as_slice(),
        include_bytes!(env!("DEADOS_COMPUTE40")).as_slice(),
        include_bytes!(env!("DEADOS_BITS")).as_slice(),
    ] {
        let p = crate::program::Compute::parse(code).unwrap();
        for (groups, factor, bias) in [
            (65, 17, 91),
            (35, 0xfffffff1, 37),
            (66, 0xdeadbeef, 0xffffffff),
        ] {
            let cb = [factor, bias, 0, 0];
            p.dispatch([groups, 1], &[&cb], views, &mut expected[5..525])
                .unwrap();
            let start = SEQUENCE.get();
            p.map_words(
                [groups, 1],
                &[&cb],
                views,
                &mut actual[5..525],
                |base, ops, values, second, result| device.words(base, ops, values, second, result),
            )
            .unwrap();
            assert_eq!(SEQUENCE.get() - start, if groups == 35 { 2 } else { 3 });
            assert_eq!(actual, expected);
        }
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn older_word_provider_preserves_integer_routes_after_float_rejection() {
    let mut device = deados_softgl::CoverageSource::default().with_words(|_, ops, _, _, _| {
        if ops[0][0] & 128 != 0 {
            return None;
        }
        SEQUENCE.set(SEQUENCE.get() + 1);
        Some(SEQUENCE.get())
    });
    let values = [0; 256];
    let mut out = [0; 256];
    for second in [None, Some(&values)] {
        let flag = if second.is_some() { 512 } else { 0 };
        assert!(
            device
                .words(0, &[[128 | flag, 0]; 8], &values, second, &mut out)
                .is_none()
        );
        assert!(
            device
                .words(0, &[[30 | flag, 0]; 8], &values, second, &mut out)
                .is_some()
        );
    }
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn word_tiles_share_sequence_with_textures_and_preserve_every_bit() {
    use crate::provider::{D3D, provider};
    let mut device = provider::<D3D>();
    let ops = [
        [82, 17],
        [30, 91],
        [343, 0],
        [0; 2],
        [0; 2],
        [0; 2],
        [0; 2],
        [0; 2],
    ];
    let values = core::array::from_fn(|i| (i as u32 + 1).wrapping_mul(0xf0000007));
    let mut result = [0; 256];
    let tri = [[0., 0.], [64., 0.], [0., 64.]];
    let uv = [[0., 0.], [4., 0.], [0., 4.]];
    for base in [0, 256, 512] {
        device
            .words(base, &ops, &values, None, &mut result)
            .unwrap();
        for (i, &word) in values.iter().enumerate() {
            assert_eq!(
                result[i],
                word.wrapping_mul(17).wrapping_add(91) ^ (base + i as u32)
            );
        }
        assert!(device.sample(tri, uv, |_, _| 0x44332211).is_some());
    }
    SEQUENCE.set(0);
    assert!(device.words(0, &ops, &values, None, &mut result).is_none());
    assert!(!device.accepts_words());
    assert!(device.sample(tri, uv, |_, _| panic!("stale")).is_none());
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn perspective_bilinear_windows_keep_both_taps_and_recover() {
    use crate::provider::{D3D, GL, provider};
    let tri = [[0., 0.], [64., 0.], [0., 64.]];
    let uv = [[31., 0.], [-1., 0.], [31., 8.]];
    let inv = [1., 0.5, 1.];
    let texel = |x: i32, y: i32| {
        let x = x.rem_euclid(32) as u32;
        let y = y.clamp(0, 7) as u32;
        (8 * x << 24) | (32 * y << 16) | ((x * y) << 8) | 127
    };
    for (mut device, truncate) in [(provider::<GL>(), false), (provider::<D3D>(), true)] {
        let start = SHADE_CALLS.get();
        let result = device
            .mapped(tri, uv, inv, true, texel)
            .unwrap_or_else(|| panic!("truncate {truncate} calls {}", SHADE_CALLS.get() - start));
        assert!(SHADE_CALLS.get() > start + 1);
        for y in 0..64 {
            for x in 0..64 {
                let actual = result
                    .color(x, y)
                    .map(|p| p.map(|c| (255. * c).round() as u8));
                let expected = (x + y < 63).then(|| {
                    let d = (255 - 2 * x) as f64;
                    let u = 30.5 - 32. * (2 * x + 1) as f64 / d;
                    let v = 16. * (2 * y + 1) as f64 / d - 0.5;
                    let weight = |k: f64| {
                        let scaled = (k - k.floor()) * 256.;
                        (if truncate {
                            scaled.floor()
                        } else {
                            scaled.round()
                        }) / 256.
                    };
                    let (s, t) = (weight(u), weight(v));
                    let a = u.floor() as i32;
                    let b = v.floor() as i32;
                    [16, 8, 0, 24].map(|shift: u32| {
                        let c = |i, j| ((texel(a + i, b + j) >> shift) & 255) as f64;
                        ((1. - s) * (1. - t) * c(0, 0)
                            + s * (1. - t) * c(1, 0)
                            + (1. - s) * t * c(0, 1)
                            + s * t * c(1, 1))
                        .round() as u8
                    })
                });
                assert_eq!(actual, expected, "({x},{y})");
            }
        }
    }
    SEQUENCE.set(0);
    FAIL_SECOND.set(true);
    let mut failing = provider::<D3D>();
    assert!(failing.mapped(tri, uv, inv, true, texel).is_none());
    assert_eq!(SEQUENCE.get(), 2);
    assert!(
        failing
            .mapped(tri, uv, inv, true, |_, _| panic!("retired"))
            .is_none()
    );
    assert!(failing.mapped(tri, uv, inv, false, texel).is_some());
    assert!(failing.filtered(tri, uv, true, texel).is_some());
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn perspective_windows_replay_both_halves_and_recover_after_partial_failure() {
    use crate::provider::{GL, provider};
    let tri = [[0., 0.], [64., 0.], [0., 64.]];
    let uv = [[0., 0.], [32., 0.], [0., 0.]];
    let inverse = [1., 0.5, 1.];
    let ramp = |x: i32, _: i32| ((x.clamp(0, 31) as u32 * 8) << 24) | 0x112233;
    let mut device = provider::<GL>();
    let result = device.mapped(tri, uv, inverse, false, ramp).unwrap();
    assert!(SHADE_CALLS.get() > 1);
    for y in 0..64 {
        for x in 0..64 {
            let index = 32 * (2 * x + 1) / (255 - 2 * x);
            let actual = result
                .color(x, y)
                .map(|p| p.map(|v| (v * 255.).round() as u8));
            assert_eq!(
                actual,
                (x + y < 63).then_some([17, 34, 51, (index * 8) as u8]),
                "({x},{y})"
            );
        }
    }
    SEQUENCE.set(0);
    FAIL_SECOND.set(true);
    let mut failing = provider::<GL>();
    assert!(failing.mapped(tri, uv, inverse, false, ramp).is_none());
    assert_eq!(SEQUENCE.get(), 2);
    assert!(
        failing
            .mapped(tri, uv, inverse, false, |_, _| panic!("retired"))
            .is_none()
    );
    assert!(failing.sample(tri, uv, ramp).is_some());
}

#[cfg(feature = "gen6-coverage")]
#[test]
fn rgba_masks_cross_windows_without_dropping_transparent_or_clear_texels() {
    use crate::provider::{GL, provider};
    let tri = [[0., 0.], [128., 0.], [0., 128.]];
    let uv = [[0., 0.], [64., 0.], [0., 32.]];
    let mut device = provider::<GL>();
    for linear in [false, true] {
        let surface = device
            .filtered(tri, uv, linear, |x, _| {
                let alpha = if x >= 32 {
                    255
                } else {
                    x.clamp(0, 31) as u32 * 8
                };
                (alpha << 24) | 0x112233
            })
            .unwrap();
        for y in 0..128 {
            for x in 0..128 {
                let alpha = if linear {
                    match x {
                        0 => 0,
                        1..=62 => (4 * x - 2) as u8,
                        63 => 250,
                        64 => 253,
                        _ => 255,
                    }
                } else if x >= 64 {
                    255
                } else {
                    (x / 2 * 8) as u8
                };
                let actual = surface
                    .color(x, y)
                    .map(|p| p.map(|v| (v * 255.).round() as u8));
                assert_eq!(
                    actual,
                    (x + y < 127).then_some([17, 34, 51, alpha]),
                    "{linear} at ({x},{y})"
                );
            }
        }
    }
}
