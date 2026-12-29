//! Device frames through a recording transport. Every test holds SERIAL:
//! the frame stream is process-wide.
extern crate std;
use super::{target, triangle};
use crate::frame::{self, FrameApi, Present};
use crate::{Command::*, Fixed};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use deados_abi::graphics::frame as f;
use std::sync::{Mutex, MutexGuard};
use std::vec::Vec;

#[derive(Clone, Debug, PartialEq)]
enum Call {
    CreateSurface(u32, u32),
    CreateSurface16(u32, u32),
    CreateSurface24(u32, u32),
    ReleaseSurface(u32),
    Snapshot(u32, [u32; 4]),
    CreateTexture(u32, u32, u32, bool),
    Upload(u32, u32, usize),
    ReleaseTexture(u32),
    Submit(u32, Vec<u32>),
    Read(u32, u32),
    Write(u32, u32, usize),
    Present(u32, u32),
}

mod capture;
mod lighting;
mod outputs;

static SERIAL: Mutex<()> = Mutex::new(());
static LOG: Mutex<Vec<Call>> = Mutex::new(Vec::new());
static NEXT: AtomicU32 = AtomicU32::new(1);
static FAIL_OFFSCREEN: AtomicU32 = AtomicU32::new(0);
static NO_SRGB: AtomicBool = AtomicBool::new(false);
static FAIL: AtomicBool = AtomicBool::new(false);
/// 0 shows the frame, 1 is busy, anything else is unsupported.
static PRESENT: AtomicU32 = AtomicU32::new(0);

fn log(call: Call) {
    LOG.lock().unwrap().push(call);
}
fn next() -> Option<u32> {
    Some(NEXT.fetch_add(1, Relaxed))
}

static API: FrameApi = FrameApi {
    surface_sampling: || false,
    color_border: || true,
    color_product: || true,
    texture_pair: || true,
    tinted_pair: || true,
    sampler_pair: || true,
    mip_pair: || true,
    filtered_pair: || true,
    float_lighting: || true,
    address_modes: || f::MIRROR_ONCE | f::LEGACY_CLAMP | f::PAIR_ADDRESS,
    create_surface: |w, h, kind| {
        log(match kind {
            f::DepthFormat::Float32 => Call::CreateSurface(w, h),
            f::DepthFormat::Unorm16 => Call::CreateSurface16(w, h),
            f::DepthFormat::Unorm24Stencil8 => Call::CreateSurface24(w, h),
        });
        (FAIL_OFFSCREEN.load(Relaxed) != 1).then(next).flatten()
    },
    release_surface: |s| log(Call::ReleaseSurface(s)),
    snapshot: |_, _| Ok(None),
    create_texture: |w, h, n, format| {
        let srgb = format == f::TextureFormat::Srgba8;
        assert_eq!(format, f::TextureFormat::rgba8(srgb));
        log(Call::CreateTexture(w, h, n, srgb));
        if srgb && NO_SRGB.load(Relaxed) {
            return None;
        }
        next()
    },
    upload_texture: |t, level, pixels| {
        log(Call::Upload(t, level, pixels.len()));
        true
    },
    release_texture: |t| log(Call::ReleaseTexture(t)),
    submit: |s, words| {
        log(Call::Submit(s, words.to_vec()));
        !FAIL.load(Relaxed) && FAIL_OFFSCREEN.load(Relaxed) != 3
    },
    // Color reads back as BGRA 10 20 30, depth as 0.25.
    read: |s, plane, bytes| {
        log(Call::Read(s, plane));
        let texel = match plane {
            f::COLOR => [0x10, 0x20, 0x30, 0xff],
            _ => 0.25f32.to_le_bytes(),
        };
        for chunk in bytes.chunks_exact_mut(4) {
            chunk.copy_from_slice(&texel);
        }
        FAIL_OFFSCREEN.load(Relaxed) != 4
            && !(plane == f::DEPTH && FAIL_OFFSCREEN.load(Relaxed) == 6)
    },
    write: |s, plane, bytes| {
        log(Call::Write(s, plane, bytes.len()));
        FAIL_OFFSCREEN.load(Relaxed) != 2
            && !(plane == f::DEPTH && FAIL_OFFSCREEN.load(Relaxed) == 5)
    },
    present: |s, window| {
        log(Call::Present(s, window));
        match PRESENT.load(Relaxed) {
            0 => Present::Shown,
            1 => Present::Busy,
            _ => Present::Unsupported,
        }
    },
};

fn begin() -> MutexGuard<'static, ()> {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    frame::reset();
    FAIL.store(false, Relaxed);
    FAIL_OFFSCREEN.store(0, Relaxed);
    NO_SRGB.store(false, Relaxed);
    PRESENT.store(0, Relaxed);
    LOG.lock().unwrap().clear();
    guard
}

fn take() -> Vec<Call> {
    core::mem::take(&mut *LOG.lock().unwrap())
}

/// Split a stream into (opcode, payload) pairs.
fn commands(words: &[u32]) -> Vec<(u32, &[u32])> {
    let mut out = Vec::new();
    let mut rest = words;
    while let Some((&header, tail)) = rest.split_first() {
        let n = (header >> 8) as usize;
        out.push((header & 255, &tail[..n]));
        rest = &tail[n..];
    }
    out
}

#[test]
fn directional_commands_keep_normals_separate_and_count_only_accepted_draws() {
    let _serial = begin();
    frame::install(&API);
    let state = frame::StateWords::default();
    let mut constants = [0; f::DIRECTIONAL_WORDS];
    constants[15] = 1f32.to_bits();
    let mut data = [0; 3 * f::FLOAT_VERTEX_WORDS];
    for v in data.chunks_exact_mut(f::FLOAT_VERTEX_WORDS) {
        v[3] = 1f32.to_bits();
        v[6] = (-1f32).to_bits();
    }
    let plain = || frame::Triangle::new([[0.5; 4]; 3]).unwrap();
    assert!(frame::record_directional(8, &state, &constants, &[data]));
    frame::discard(8);
    assert!(frame::record_triangles(7, &state, &[plain()]));
    assert!(frame::record_directional(7, &state, &constants, &[data; 2]));
    assert!(frame::record_triangles(7, &state, &[plain()]));
    let huge: Vec<_> = (0..=f::MAX_WORDS / data.len()).map(|_| data).collect();
    assert!(!frame::record_directional(8, &state, &constants, &huge));
    assert!(take().is_empty());
    assert_eq!(frame::frame_stats().directional, 0);
    assert!(frame::flush_device());
    let calls = take();
    let [Call::Submit(7, words)] = &calls[..] else {
        panic!("{calls:?}")
    };
    let cmds = commands(words);
    assert_eq!(cmds.len(), 4);
    assert_eq!(cmds[0].0, f::STATE);
    assert_eq!(cmds[1].0, f::TRIANGLES_F32);
    assert_eq!(cmds[2].0, f::TRIANGLES_LIT);
    let (params, vertices) = cmds[2].1.split_at(constants.len());
    assert_eq!(params, constants);
    assert_eq!(vertices, [data; 2].as_flattened());
    assert_eq!(cmds[1], cmds[3]);
    assert_eq!(frame::frame_stats().directional, 2);
    FAIL.store(true, Relaxed);
    assert!(frame::record_directional(7, &state, &constants, &[data]));
    assert!(!frame::flush_device());
    assert_eq!(frame::frame_stats().directional, 2);
    assert!(!frame::record_directional(7, &state, &constants, &[data]));
}

#[test]
fn retained_groups_preserve_precision_and_reject_oversized_batches_atomically() {
    let _serial = begin();
    frame::install(&API);
    let state = frame::StateWords::default();
    let packed = || frame::Triangle::new([[1.; 4]; 3]).unwrap();
    let tint = [0.288, 0.061, 0.935, 0.5];
    let float = || frame::Triangle::new([tint; 3]).unwrap();
    assert!(frame::record_triangles(
        7,
        &state,
        &[packed(), float(), float(), packed()]
    ));
    let huge: Vec<_> = (0..=f::MAX_WORDS / (3 * f::FLOAT_VERTEX_WORDS))
        .map(|_| float())
        .collect();
    assert!(!frame::record_triangles(8, &state, &huge));
    assert!(take().is_empty());
    assert_eq!(frame::frame_stats().triangles, 4);
    assert!(frame::flush_device());
    let calls = take();
    let [Call::Submit(7, words)] = &calls[..] else {
        panic!("{calls:?}")
    };
    let cmds = commands(words);
    assert_eq!(cmds.len(), 4);
    assert_eq!(cmds[0], (f::STATE, &state[..f::STATE_WORDS]));
    assert_eq!(cmds[1].0, f::TRIANGLES);
    assert_eq!(cmds[2].0, f::TRIANGLES_F32);
    assert_eq!(cmds[2].1.len(), 6 * f::FLOAT_VERTEX_WORDS);
    for v in cmds[2].1.chunks_exact(f::FLOAT_VERTEX_WORDS) {
        assert_eq!(v[4..8], tint.map(f32::to_bits));
    }
    assert_eq!(cmds[3], cmds[1]);
    FAIL.store(true, Relaxed);
    assert!(frame::record_triangles(7, &state, &[float()]));
    assert!(!frame::flush_device());
    assert!(!frame::record_triangles(7, &state, &[packed()]));
    assert_eq!(take().len(), 1);
}

#[test]
fn fence_submits_before_publication_and_keeps_device_planes() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, Clear(0x4100));
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    assert!(matches!(take()[..], [Call::CreateSurface(16, 16)]));
    assert_eq!(c.fence_sync(0x9117, 1), 0);
    assert_eq!(c.take_error(), crate::INVALID_VALUE);
    assert!(take().is_empty());
    let first = c.fence_sync(0x9117, 0);
    assert!(c.is_sync(first));
    assert!(s.device_active());
    assert!(matches!(take()[..], [Call::Submit(_, ref words)] if commands(words).len() == 3));
    assert_eq!(c.client_wait_sync(first, 1, 0), 0x911a);
    assert_eq!(c.sync_value(first, 0x9114, 1), Some(0x9119));
    assert_eq!(c.sync_value(first, 0x9114, -1), None);
    assert_eq!(c.take_error(), crate::INVALID_VALUE);
    c.wait_sync(first, 0, u64::MAX);
    assert_eq!(c.take_error(), 0);
    assert!(take().is_empty());

    let (mut other, _) = target();
    assert!(!other.is_sync(first));
    assert_eq!(other.client_wait_sync(first, 0, 0), 0x911d);
    assert_eq!(other.take_error(), crate::INVALID_VALUE);
    let second = other.fence_sync(0x9117, 0);
    assert!(other.is_sync(second));
    assert!(!c.is_sync(second));
    c.delete_sync(first);
    let third = c.fence_sync(0x9117, 0);
    assert!(c.is_sync(third));
    assert!(!c.is_sync(first));
    c.delete_sync(first);
    assert_eq!(c.take_error(), crate::INVALID_VALUE);
    c.delete_sync(third);
    assert!(c.fences.is_empty());
    assert!(take().is_empty());
}

#[test]
fn asynchronous_fences_poll_timeout_retire_and_fail_closed() {
    use crate::stream::Fence;
    use deados_abi::graphics as op;
    let _serial = begin();
    fn driver(words: &[u32]) -> Option<u32> {
        match *words {
            [op::STREAM_FENCE] => Some(91),
            [op::STREAM_POLL, 91, 0, 0] => Some(0),
            [op::STREAM_POLL, 91, 3, 1] => Some(2),
            [op::STREAM_POLL, 91, 10, 0] => None,
            _ => panic!("unexpected fence request"),
        }
    }
    let (mut c, _) = target();
    let a = c.fence_sync_with(0x9117, 0, || Fence::capture(driver));
    assert_ne!(a, 0);
    assert_eq!(c.sync_value(a, 0x9114, 1), Some(0x9118));
    c.wait_sync(a, 0, u64::MAX);
    assert_eq!(c.client_wait_sync(a, 0, 0), 0x911b);
    assert_eq!(c.client_wait_sync(a, 1, (1 << 32) + 3), 0x911c);
    assert_eq!(c.sync_value(a, 0x9114, 1), Some(0x9119));
    assert_eq!(c.client_wait_sync(a, 0, 0), 0x911a);
    let b = c.fence_sync_with(0x9117, 0, || Fence::capture(driver));
    assert_eq!(c.client_wait_sync(b, 1, 10), 0x911d);
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    c.delete_sync(b);
    assert_eq!(c.fence_sync_with(0x9117, 0, || Err(())), 0);
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    c.delete_sync(a);
    assert!(c.fences.is_empty());
}

#[test]
fn completion_flushes_each_batch_and_rejects_a_failed_fence() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, Clear(0x4100));
    assert!(c.finish_commands());
    assert!(matches!(
        take()[..],
        [Call::CreateSurface(..), Call::Submit(..)]
    ));
    assert!(c.finish_commands());
    assert!(take().is_empty());
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    FAIL.store(true, Relaxed);
    assert_eq!(c.fence_sync(0x9117, 0), 0);
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    assert!(matches!(take()[..], [Call::Submit(..)]));
    assert!(c.fences.is_empty());
    assert!(frame::frame_stats().failed);
}

#[test]
fn full_clear_promotes_without_upload_and_present_reads_color() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, Clear(0x4100));
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    assert!(s.device_active());
    // Nothing reaches the CPU planes before a present.
    assert!(s.pixels().iter().all(|&p| p == 0));
    s.present_device(0);
    let calls = take();
    let surface = match calls[..] {
        [
            Call::CreateSurface(16, 16),
            Call::Submit(h, ref words),
            Call::Read(r, f::COLOR),
        ] if h == r => {
            let cmds = commands(words);
            assert_eq!(cmds.len(), 3);
            assert_eq!(
                cmds[0],
                (f::CLEAR, &[3, 0, 0, 0, 1f32.to_bits(), 0, 0x3ff0_0000][..])
            );
            assert_eq!(cmds[1].0, f::STATE);
            assert_eq!(cmds[1].1[0], 7 << f::COLOR_MASK_SHIFT);
            assert_eq!(cmds[2].0, f::TRIANGLES);
            let t = cmds[2].1;
            assert_eq!(t.len(), 27);
            // Window (0, 16) maps to clip (-1, 1) for y = -1 at the top.
            assert_eq!(&t[..4], &[-1f32, 1., 0., 1.].map(f32::to_bits));
            assert_eq!(t[4], 0xff00_00ff);
            h
        }
        _ => panic!("{calls:?}"),
    };
    assert_eq!(s.rgba(0, 0), [0x30, 0x20, 0x10, 255]);
    assert!(s.pixels().iter().all(|&p| p == 0x302010));
    // A present without new draws reads nothing.
    s.present_device(0);
    assert_eq!(take(), []);
    drop(s);
    assert_eq!(take(), [Call::ReleaseSurface(surface)]);
}

#[test]
fn fixed_state_translates_to_stream_state() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    for cmd in [
        Enable(0xb71, true),
        Fixed(Fixed::DepthFunc(0x203)),
        Enable(0xbc0, true),
        Fixed(Fixed::Alpha(0x204, 0.5)),
        Enable(0xc11, true),
        Fixed(Fixed::Scissor([2, 3, 4, 5])),
        Enable(0x8037, true),
        Fixed(Fixed::Offset(-1., -2.)),
        Fixed(Fixed::ColorMask([true, false, true, true])),
    ] {
        c.submit(&mut s, cmd);
    }
    triangle(&mut c, &mut s, 0., [1., 1., 1.]);
    assert!(crate::flush_device());
    let calls = take();
    let Some(Call::Submit(_, words)) = calls.iter().find(|c| matches!(c, Call::Submit(..))) else {
        panic!("{calls:?}");
    };
    let state = commands(words)[0];
    assert_eq!(state.0, f::STATE);
    let expected_flags = f::DEPTH_TEST
        | f::DEPTH_WRITE
        | 3 << f::DEPTH_FUNC_SHIFT
        | f::ALPHA_TEST
        | 4 << f::ALPHA_FUNC_SHIFT
        | f::SCISSOR
        | f::OFFSET
        | 5 << f::COLOR_MASK_SHIFT;
    assert_eq!(state.1[0], expected_flags);
    assert_eq!(state.1[2], 0.5f32.to_bits());
    // GL rows 3..8 from the bottom are rows 8..13 from the top.
    assert_eq!(state.1[3..5], [2 | 8 << 16, 6 | 13 << 16]);
    assert_eq!(state.1[5..7], [(-1f32).to_bits(), (-2f32).to_bits()]);
}

#[test]
fn lines_demote_and_promotion_waits_for_a_present() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, Enable(0xb71, true));
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    // Not a full clear of both planes: the CPU planes are uploaded.
    let surface = match take()[..] {
        [
            Call::CreateSurface(16, 16),
            Call::Write(h, f::COLOR, 1024),
            Call::Write(d, f::DEPTH, 1024),
        ] if h == d => h,
        ref calls => panic!("{calls:?}"),
    };
    // At the near plane, so it passes LESS against the read-back depth.
    for cmd in [Begin(1), Vertex([-1., 0., -1.]), Vertex([1., 0., -1.]), End] {
        c.submit(&mut s, cmd);
    }
    assert!(!s.device_active());
    assert!(matches!(
        take()[..],
        [Call::Submit(a, _), Call::Read(b, f::COLOR), Call::Read(c, f::DEPTH)]
            if a == surface && b == surface && c == surface
    ));
    assert_eq!(s.depth_at(0, 0), 0.25);
    // The line itself went to the CPU planes.
    assert!(s.pixels().contains(&0xff0000));
    assert!(s.pixels().contains(&0x302010));
    triangle(&mut c, &mut s, -0.5, [0., 1., 0.]);
    assert!(!s.device_active());
    s.present_device(0);
    assert_eq!(take(), []);
    triangle(&mut c, &mut s, -0.5, [0., 1., 0.]);
    assert!(s.device_active());
    assert!(matches!(
        take()[..],
        [
            Call::Write(_, f::COLOR, 1024),
            Call::Write(_, f::DEPTH, 1024)
        ]
    ));
    let stats = crate::frame_stats();
    assert_eq!(
        (stats.promotions, stats.demotions, stats.triangles),
        (2, 1, 2)
    );
}

#[test]
fn edited_textures_are_released_after_the_stream_that_samples_them() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.bind_texture(0xde1, 7);
    c.parameter(0xde1, 0x2801, 0x2601);
    c.image(0xde1, 0, 0x8058, [2, 2], 0, |_, _| [128; 4]);
    c.submit(&mut s, Enable(0xde1, true));
    c.submit(&mut s, Clear(0x4100));
    triangle(&mut c, &mut s, 0., [1., 1., 1.]);
    let texture = match take()[..] {
        [
            Call::CreateSurface(..),
            Call::CreateTexture(2, 2, 1, false),
            Call::Upload(t, 0, 4),
        ] => t,
        ref calls => panic!("{calls:?}"),
    };
    // Redefining the image retires the copy; the stream still samples it.
    c.image(0xde1, 0, 0x8058, [2, 2], 0, |_, _| [64; 4]);
    assert_eq!(take(), []);
    assert!(crate::flush_device());
    let calls = take();
    let [Call::Submit(_, words), Call::ReleaseTexture(t)] = &calls[..] else {
        panic!("{calls:?}");
    };
    assert_eq!(*t, texture);
    let state = commands(words)[1];
    assert_eq!(state.1[0] >> f::COMBINE_SHIFT & 15, f::COMBINE_MODULATE);
    assert_eq!(state.1[7], texture);
    assert_eq!(state.1[8], f::WRAP_REPEAT | f::MIN_LINEAR | f::MAG_LINEAR);
    // The next draw uploads the new texels under a new handle, and
    // deleting the object releases it at once with no stream pending.
    triangle(&mut c, &mut s, 0., [1., 1., 1.]);
    let calls = take();
    let [
        Call::CreateTexture(2, 2, 1, false),
        Call::Upload(fresh, 0, 4),
    ] = calls[..]
    else {
        panic!("{calls:?}");
    };
    assert!(crate::flush_device());
    take();
    c.delete_texture(7);
    assert_eq!(take(), [Call::ReleaseTexture(fresh)]);
}

#[test]
fn srgb_uploads_preserve_encoded_rgb_or_fall_back_to_software() {
    let _serial = begin();
    for supported in [true, false] {
        NO_SRGB.store(!supported, Relaxed);
        let (mut c, mut s) = target();
        s.enable_device(&API);
        c.bind_texture(0xde1, 7);
        c.parameter(0xde1, 0x2801, 0x2601);
        c.image(0xde1, 0, 0x8c43, [2, 2], 0, |_, _| [128, 0, 0, 255]);
        c.submit(&mut s, Enable(0xde1, true));
        c.submit(&mut s, Clear(0x4100));
        triangle(&mut c, &mut s, 0., [1.; 3]);
        assert!(crate::flush_device());
        let calls = take();
        assert!(calls.contains(&Call::CreateTexture(2, 2, 1, true)));
        assert_eq!(
            calls.iter().any(|c| matches!(c, Call::Upload(_, 0, 4))),
            supported
        );
        assert_eq!(s.device_active(), supported);
        if !supported {
            // 128 sRGB decodes to 55 in the linear color buffer.
            assert!(s.pixels().contains(&0x370000));
        }
        c.delete_texture(7);
        assert_eq!(matches!(take()[..], [Call::ReleaseTexture(_)]), supported);
    }
}

#[test]
fn signed_rgtc_uploads_float_pairs_and_releases_incomplete_chains() {
    static FAILURE: AtomicU32 = AtomicU32::new(0);
    static RGTC: FrameApi = FrameApi {
        create_texture: |w, h, n, fmt| {
            assert_eq!((w, h, n, fmt), (4, 4, 3, f::TextureFormat::Rg32Float));
            (FAILURE.load(Relaxed) != 1).then(next).flatten()
        },
        upload_texture: |id, level, words| {
            log(Call::Upload(id, level, words.len()));
            assert_eq!(words.len(), 2 * (16 >> (level * 2)));
            for pair in words.chunks_exact(2) {
                assert_eq!(f32::from_le_bytes(pair[0]), 1.);
                assert_eq!(f32::from_le_bytes(pair[1]), -1.);
            }
            level != 1 || FAILURE.load(Relaxed) != 2
        },
        ..API
    };
    let _serial = begin();
    for failure in 0..=2 {
        FAILURE.store(failure, Relaxed);
        let (mut c, mut s) = target();
        s.enable_device(&RGTC);
        c.bind_texture(0xde1, 7);
        c.parameter(0xde1, 0x2801, 0x2700);
        for (i, size) in [4, 2, 1].into_iter().enumerate() {
            c.compressed_image(0xde1, i as i32, 0x8dbe, [size; 2], 0, None, 16, |_, row| {
                row.fill(0);
                row[0] = 127;
                row[8] = 129;
            });
        }
        c.submit(&mut s, Enable(0xde1, true));
        c.submit(&mut s, Clear(0x4100));
        take();
        triangle(&mut c, &mut s, 0., [1.; 3]);
        assert!(crate::flush_device());
        assert_eq!(s.device_active(), failure == 0);
        if failure != 0 {
            assert!(s.pixels().contains(&0xff0000));
        }
        c.delete_texture(7);
        let calls = take();
        let texture: Vec<_> = calls
            .iter()
            .filter(|c| matches!(c, Call::Upload(..) | Call::ReleaseTexture(..)))
            .collect();
        match failure {
            0 => assert!(
                matches!(texture[..], [Call::Upload(a,0,32),Call::Upload(b,1,8),Call::Upload(c,2,2),Call::ReleaseTexture(d)] if a==b && b==c && c==d)
            ),
            1 => assert!(texture.is_empty()),
            _ => assert!(
                matches!(texture[..], [Call::Upload(a,0,32),Call::Upload(b,1,8),Call::ReleaseTexture(c)] if a==b && b==c)
            ),
        }
        assert_eq!(c.take_error(), 0);
    }
}

#[test]
fn a_failed_submit_returns_the_drawable_to_the_cpu() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, Clear(0x4100));
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    FAIL.store(true, Relaxed);
    s.present_device(0);
    assert!(!s.device_active());
    assert!(crate::frame_stats().failed);
    let surface = match take()[..] {
        [Call::CreateSurface(..), Call::Submit(h, _)] => h,
        ref calls => panic!("{calls:?}"),
    };
    // Later work stays on the CPU and never touches the transport.
    triangle(&mut c, &mut s, 0., [0., 0., 1.]);
    s.present_device(0);
    assert_eq!(s.rgba(8, 4), [0, 0, 255, 255]);
    assert_eq!(take(), []);
    drop(s);
    assert_eq!(take(), [Call::ReleaseSurface(surface)]);
}

#[test]
fn list_batches_keep_their_transport_until_the_device_is_active() {
    static SWAPS: AtomicU32 = AtomicU32::new(0);
    let _serial = begin();
    let (mut c, mut s) = target();
    for cap in [0xb44, 0xb50, 0x4000, 0xb71, 0xba1] {
        c.submit(&mut s, Enable(cap, true));
    }
    s.set_list_renderer(16, 36, |_, _, _, _, _, _| {
        SWAPS.fetch_add(1, Relaxed);
        true
    });
    s.set_list_buffers(|v, uv| Some(v.len() as u32 + uv.len() as u32), |_| {});
    s.enable_device(&API);
    c.new_list(1, 0x1300);
    for cmd in [
        Material(0x404, 0x1602, [1., 0., 0., 1.]),
        Shade(0x1d00),
        Normal([0., 0., 1.]),
        Begin(7),
        Vertex([-0.5, -0.5, 0.]),
        Vertex([0.5, -0.5, 0.]),
        Vertex([0.5, 0.5, 0.]),
        Vertex([-0.5, 0.5, 0.]),
        End,
    ] {
        c.submit(&mut s, cmd);
    }
    c.end_list();
    // An idle device leaves the clear and the batch to the list transport.
    c.submit(&mut s, Clear(0x4100));
    assert!(c.submit_grouped(&mut s, Call(1)));
    assert_eq!(take(), []);
    // A triangle outside any list resolves the batch, then promotes.
    triangle(&mut c, &mut s, 0., [1., 1., 1.]);
    assert_eq!(SWAPS.load(Relaxed), 1);
    assert!(s.device_active());
    assert!(matches!(
        take()[..],
        [
            Call::CreateSurface(..),
            Call::Write(_, f::COLOR, _),
            Call::Write(_, f::DEPTH, _)
        ]
    ));
    // With the device active, the list replays into the stream instead.
    assert!(!c.submit_grouped(&mut s, Call(1)));
    assert!(crate::flush_device());
    assert_eq!(SWAPS.load(Relaxed), 1);
    let calls = take();
    let [Call::Submit(_, words)] = &calls[..] else {
        panic!("{calls:?}");
    };
    // The standalone triangle and the replayed quad share the red
    // material, light and normal transform in the retained frame.
    let packets = commands(words);
    let [(f::STATE, _), (f::TRIANGLES_LIT, payload)] = packets[..] else {
        panic!("{packets:?}");
    };
    assert_eq!(
        payload.len(),
        f::DIRECTIONAL_WORDS + 9 * f::FLOAT_VERTEX_WORDS
    );
    assert_eq!(payload[3], 1f32.to_bits());
    assert_eq!(payload[7], 1f32.to_bits());
    assert_eq!(payload[20..23], [1f32.to_bits(), 0, 0]);
    assert_eq!(frame::frame_stats().directional, 3);
}

#[test]
fn direct_presents_skip_the_read_until_busy_or_unsupported() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, Clear(0x4100));
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    // Shown: the stream reaches the device first, and nothing is read.
    assert!(s.present_device(7));
    let surface = match take()[..] {
        [
            Call::CreateSurface(16, 16),
            Call::Submit(h, _),
            Call::Present(p, 7),
        ] if h == p => h,
        ref calls => panic!("{calls:?}"),
    };
    assert!(s.pixels().iter().all(|&p| p == 0));
    // Busy: the caller presents the color it reads back.
    PRESENT.store(1, Relaxed);
    triangle(&mut c, &mut s, 0., [0., 1., 0.]);
    assert!(!s.present_device(7));
    assert!(matches!(
        take()[..],
        [Call::Submit(..), Call::Present(_, 7), Call::Read(r, f::COLOR)] if r == surface
    ));
    // Unsupported: read now and never ask again.
    PRESENT.store(2, Relaxed);
    triangle(&mut c, &mut s, 0., [0., 0., 1.]);
    assert!(!s.present_device(7));
    assert!(matches!(
        take()[..],
        [Call::Submit(..), Call::Present(_, 7), Call::Read(..)]
    ));
    PRESENT.store(0, Relaxed);
    triangle(&mut c, &mut s, 0., [1., 1., 1.]);
    assert!(!s.present_device(7));
    assert!(matches!(take()[..], [Call::Submit(..), Call::Read(..)]));
    let stats = crate::frame_stats();
    assert_eq!((stats.presents, stats.direct), (4, 1));
}

const SPRITE_VERTEX: &str = r#"#version 120
attribute vec4 pos;
uniform vec4 tint;
uniform vec2 shape;
varying vec2 uv;
varying vec4 color;
varying vec2 flags;
void main() {
    gl_Position = pos;
    uv = pos.xy * 0.5 + 0.5;
    color = tint;
    flags = shape;
}"#;

/// A texture read behind a uniform switch, an optional alpha mask, a
/// fade that is nonlinear unless its width is zero, and a discard.
const SPRITE_FRAGMENT: &str = r#"#version 120
uniform sampler2D image;
uniform int planar;
varying vec2 uv;
varying vec4 color;
varying vec2 flags;
vec4 fetch(vec2 at) {
    if (planar == 0) return texture2D(image, at);
    return vec4(texture2D(image, at).r);
}
float fade(float x, float width) {
    float f = 1.0;
    if (width > 0.0) f = min(f, clamp(x / width, 0.0, 1.0));
    return f;
}
void main() {
    vec4 t = fetch(uv);
    vec4 c = t * color;
    if (flags.x > 0.5) c = vec4(color.rgb, t.a * color.a);
    c.a *= fade(uv.x, flags.y);
    if (c.a <= 1.0 / 256.0) discard;
    gl_FragColor = c;
}"#;

fn sprite_program(c: &mut crate::Context) -> u32 {
    sprite_fragment(c, SPRITE_FRAGMENT)
}

fn sprite_fragment(c: &mut crate::Context, fragment: &str) -> u32 {
    let p = &mut c.programs;
    let id = p.create(None).unwrap();
    for (t, src) in [(0x8b31, SPRITE_VERTEX), (0x8b30, fragment)] {
        let shader = p.create(Some(t)).unwrap();
        p.source(shader, src.into()).unwrap();
        p.compile(shader).unwrap();
        assert_eq!(p.query(shader, true, 0x8b81), Ok(1));
        p.attach(id, shader, true).unwrap();
    }
    p.bind_attrib(id, 0, "pos").unwrap();
    p.link(id).unwrap();
    p.select(id).unwrap();
    id
}

fn sprite(c: &mut crate::Context, s: &mut crate::Surface, tint: [f32; 4], shape: [f32; 2]) {
    let id = c.programs.current_id();
    let at = |c: &mut crate::Context, name| c.programs.location(id, name, true).unwrap();
    let (t, k) = (at(c, "tint"), at(c, "shape"));
    c.programs
        .uniform(t, 1, 0x8b52, false, |i| tint[i])
        .unwrap();
    c.programs
        .uniform(k, 1, 0x8b50, false, |i| shape[i])
        .unwrap();
    for cmd in [
        Begin(4),
        Vertex([-1., -1., 0.]),
        Vertex([1., -1., 0.]),
        Vertex([-1., 1., 0.]),
        End,
    ] {
        c.submit(s, cmd)
    }
}

/// The state and expected triangle layout of the submitted stream.
fn submitted(opcode: u32) -> (Vec<u32>, Vec<u32>) {
    assert!(crate::flush_device());
    let calls = take();
    let Some(Call::Submit(_, words)) = calls.iter().find(|c| matches!(c, Call::Submit(..))) else {
        panic!("{calls:?}");
    };
    let parts = commands(words);
    let state = parts.iter().rev().find(|p| p.0 == f::STATE).unwrap();
    let tris = parts.iter().rev().find(|p| p.0 == opcode).unwrap();
    (state.1.to_vec(), tris.1.to_vec())
}

const PRODUCT_FRAGMENT: &str = r#"#version 120
varying vec2 uv;
void main(){
    gl_FragColor=vec4(uv.x,uv.x,uv.y,1.)*vec4(uv.x,1.-uv.x,uv.x,1.);
}"#;

#[test]
fn offscreen_product_uses_the_borrowed_device_and_checks_support() {
    static OLD: FrameApi = FrameApi {
        color_product: || false,
        ..API
    };
    let _serial = begin();
    for (api, available) in [(&API, true), (&OLD, false)] {
        let (mut c, mut s) = target();
        s.enable_device(api);
        sprite_fragment(&mut c, PRODUCT_FRAGMENT);
        let xy = [[-1f32, -1.], [1., -1.], [-1., 1.], [1., 1.]];
        c.attrib_pointer(0, 2, 0x1406, false, 0, xy.as_ptr().cast());
        c.enable_attrib(0, true);
        offscreen_quad(&mut c, &mut s, 0x8058);
        c.enable_attrib(0, false);
        let calls = take();
        let product = calls.iter().any(|call| matches!(call, Call::Submit(_, words)
            if words[0] & 255 == f::STATE && words[1] >> f::COMBINE_SHIFT & 15 == f::COMBINE_PRODUCT));
        assert_eq!(product, available, "{calls:?}");
        if !available {
            c.read_surface(&mut s, |p| assert_eq!(&p.rgba(7, 7)[..2], &[56, 64]));
        }
        drop(s);
        take();
    }
}

#[test]
fn offscreen_texture_add_checks_the_alpha_function_before_submitting() {
    use crate::SamplerValue::Integer;
    let _serial = begin();
    for (alpha_op, device, expected, alpha) in [
        (0x104, true, Some(f::COMBINE_TEXTURE_ADD), 255),
        (0x2100, true, Some(f::COMBINE_TEXTURE_ADD_RGB), 64),
        (0x2100, false, None, 64),
        (0x1e01, true, None, 128),
    ] {
        let (mut c, mut s) = target();
        if device {
            s.enable_device(&API);
        }
        for (unit, texel) in [(0, [200, 0, 100, 128]), (3, [100, 64, 100, 128])] {
            c.active_texture(0x84c0 + unit);
            c.bind_texture(0xde1, 1 + unit);
            c.image(0xde1, 0, 4, [1, 1], 0, |_, _| texel);
            c.parameter(0xde1, 0x2801, 0x2600);
            c.parameter(0xde1, 0x2800, 0x2600);
            c.submit(&mut s, Enable(0xde1, true));
            c.environment(
                0x2300,
                0x2200,
                Integer(if unit == 0 { 0x1e01 } else { 0x8570 }),
            );
        }
        c.environment(0x2300, 0x8571, Integer(0x104));
        c.environment(0x2300, 0x8572, Integer(alpha_op));
        // Bind the attachment on a unit outside the fixed cascade.
        c.active_texture(0x84cf);
        take();
        offscreen_quad(&mut c, &mut s, 0x8058);
        let calls = take();
        let mode = calls.iter().find_map(|e| match e {
            Call::Submit(_, words) if words[0] & 255 == f::STATE => {
                Some(words[1] >> f::COMBINE_SHIFT & 15)
            }
            _ => None,
        });
        assert_eq!(mode, expected);
        if expected.is_none() {
            assert!(
                !calls
                    .iter()
                    .any(|e| matches!(e, Call::Submit(..) | Call::CreateTexture(..)))
            );
            c.read_surface(&mut s, |p| assert_eq!(p.rgba(7, 7), [255, 64, 200, alpha]));
        }
        assert_eq!(c.take_error(), 0);
        drop(c);
        drop(s);
        take();
    }
}

#[test]
fn independent_coordinates_and_borders_survive_state_reuse() {
    use frame::FrameSampler;
    static OLD: FrameApi = FrameApi {
        address_modes: || f::MIRROR_ONCE | f::LEGACY_CLAMP,
        ..API
    };
    let sampler = |word, border, axes| {
        FrameSampler::new(word, || border, || true)
            .unwrap()
            .limit_coords(axes, API.address_modes)
            .unwrap()
    };
    let filter = f::MIN_LINEAR | f::MAG_LINEAR | f::MIP_LINEAR << f::MIP_SHIFT;
    let word = f::WRAP_MIRROR | f::WRAP_BORDER << 2 | filter;
    let a = sampler(word | 4 << 16, [1.; 4], [true, false]);
    let b = sampler(word, [0.; 4], [false, true]);
    let plain = sampler(word, [1.; 4], [false; 2]);
    let mut state = frame::StateWords::default();
    let both = f::SEPARATE_SAMPLERS | f::SECOND_BORDER;
    let mut check = |x: FrameSampler, y: FrameSampler, flags, limits, opaque| {
        let pair = x.pair(y, &API).unwrap();
        pair.write(&mut state);
        assert_eq!(state[0], both | flags);
        assert_eq!(state[f::PAIR_LIMITS], limits);
        assert_eq!(frame::state_payload(&state).len(), f::MAX_STATE_WORDS);
        assert_eq!(pair.opaque_border(), opaque);
        assert!(x.pair(y, &OLD).is_none());
    };
    check(a, b, f::LIMIT_S | f::SECOND_LIMIT_T, 4, false);
    check(b, a, f::LIMIT_T | f::SECOND_LIMIT_S, 4 << 16, false);
    check(plain, b, f::SECOND_LIMIT_T, 0, false);
    let color = [0.25, 0.5, 0., 1.];
    check(plain, sampler(word, color, [false; 2]), 0, 0, true);
    assert_eq!(state[f::SECOND_BORDER_COLOR..], color.map(f32::to_bits));
    assert!(plain.pair(a, &OLD).is_none());
    assert!(a.pair(plain, &OLD).is_none());
    a.pair(a, &API).unwrap().write(&mut state);
    assert_eq!(
        state[0],
        f::LIMIT_S | f::SECOND_LIMIT_S | f::SEPARATE_SAMPLERS
    );
    assert_eq!(frame::state_payload(&state).len(), f::PAIR_LIMITS + 1);
    plain.pair(plain, &OLD).unwrap().write(&mut state);
    assert_eq!(state[0], f::SEPARATE_SAMPLERS);
    assert_eq!(frame::state_payload(&state).len(), f::STATE_WORDS);
    assert_eq!(state[f::SECOND_BORDER_COLOR..], [0; 4]);
    FrameSampler::default().write(&mut state);
    assert_eq!(state, frame::StateWords::default());
}

#[test]
fn sampler_pairs_require_compatible_borders_and_supported_mip_filters() {
    use frame::FrameSampler;
    let sampler = |word, color| FrameSampler::new(word, || [color; 4], || true).unwrap();
    let border = sampler(f::WRAP_BORDER, 0.5);
    let point = sampler(0, 0.);
    let linear = sampler(f::MAG_LINEAR, 0.);
    let mut state = frame::StateWords::default();
    for (a, b) in [(point, border), (border, point)] {
        let pair = a.pair(b, &API).unwrap();
        pair.write(&mut state);
        assert_eq!(state[0], f::SEPARATE_SAMPLERS);
        assert_eq!(state[8], a.word | b.word << 16);
        assert_eq!(
            state[f::BORDER_COLOR..f::STATE_WORDS],
            [0.5f32.to_bits(); 4]
        );
        assert!(!pair.opaque_border());
    }
    point.write(&mut state);
    assert_eq!(state[0], 0);
    assert_eq!(state[8], 0);
    assert_eq!(state[f::BORDER_COLOR..f::STATE_WORDS], [0; 4]);
    let nearest = sampler(
        f::MIP_NEAREST << f::MIP_SHIFT | 0xf8 << f::LOD_BIAS_SHIFT,
        0.,
    );
    static BASE: FrameApi = FrameApi {
        mip_pair: || false,
        ..API
    };
    static SHARED: FrameApi = FrameApi {
        sampler_pair: || false,
        ..API
    };
    for (a, b) in [(point, nearest), (nearest, linear), (nearest, nearest)] {
        a.pair(b, &API).unwrap().write(&mut state);
        assert_eq!(state[0], f::SEPARATE_SAMPLERS);
        assert_eq!(state[8], a.word | b.word << 16);
        assert!(a.pair(b, &BASE).is_none());
        assert!(a.pair(b, &SHARED).is_none());
    }
    static NEAREST_ONLY: FrameApi = FrameApi {
        filtered_pair: || false,
        ..API
    };
    let blend = sampler(f::MIP_LINEAR << f::MIP_SHIFT | 8 << f::LOD_BIAS_SHIFT, 0.);
    let ranged = sampler(blend.word | 4 << 16 | 9 << 24, 0.);
    let clamped = sampler(nearest.word | 12 << 16 | 21 << 24, 0.);
    for (a, b) in [
        (blend, nearest),
        (nearest, blend),
        (ranged, clamped),
        (clamped, ranged),
        (clamped, point),
        (ranged, ranged),
    ] {
        assert!(a.pair(b, &NEAREST_ONLY).is_none());
        assert!(a.pair(b, &SHARED).is_none());
        a.pair(b, &API).unwrap().write(&mut state);
        assert_eq!(state[0], f::SEPARATE_SAMPLERS);
        assert_eq!(state[8], a.word & 0xffff | b.word << 16);
        assert_eq!(state[f::PAIR_LIMITS], a.word >> 16 | b.word & 0xffff_0000);
        let extension = usize::from((a.word | b.word) >> 16 != 0);
        assert_eq!(
            frame::state_payload(&state).len(),
            f::STATE_WORDS + extension
        );
    }
    point.write(&mut state);
    assert_eq!(frame::state_payload(&state).len(), f::STATE_WORDS);
    for invalid in [
        sampler(f::MIP_LINEAR << f::MIP_SHIFT | 0xff << f::LOD_MIN_SHIFT, 0.),
        sampler(3 << f::MIP_SHIFT, 0.),
        sampler(1 << f::LOD_MIN_SHIFT, 0.),
        sampler(1 << f::LOD_MAX_SHIFT, 0.),
    ] {
        assert!(invalid.pair(linear, &API).is_none());
        assert!(linear.pair(invalid, &API).is_none());
    }
}

#[test]
fn sampled_pair_preserves_uvs_and_checks_independent_sampler_support() {
    static SHARED: FrameApi = FrameApi {
        sampler_pair: || false,
        ..API
    };
    static OLD: FrameApi = FrameApi {
        texture_pair: || false,
        ..API
    };
    let _serial = begin();
    for (api, different, swizzle) in [
        (&API, false, false),
        (&OLD, false, false),
        (&API, true, false),
        (&SHARED, false, false),
        (&SHARED, true, false),
        (&API, false, true),
    ] {
        let (mut c, mut s) = target();
        s.enable_device(api);
        let source = r#"#version 120
uniform sampler2D a;
uniform sampler2D b;
varying vec2 uv;
void main(){ gl_FragColor=texture2D(a,uv)+texture2D(b,uv.yx); }"#;
        let id = sprite_fragment(
            &mut c,
            &if swizzle {
                source.replace("uv.yx);", "uv.yx).bgra;")
            } else {
                source.into()
            },
        );
        let loc = c.programs.location(id, "b", true).unwrap();
        c.programs.uniform(loc, 1, 0x1404, false, |_| 1.).unwrap();
        for unit in 0..2 {
            c.active_texture(0x84c0 + unit);
            c.bind_texture(0xde1, 7 + unit);
            c.parameter(0xde1, 0x2801, 0x2600);
            c.parameter(
                0xde1,
                0x2800,
                if different && unit == 1 {
                    0x2601
                } else {
                    0x2600
                },
            );
            c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [64, 128, 255, 255]);
        }
        take();
        for cmd in [
            Begin(4),
            Vertex([-1., -1., 0.]),
            Vertex([1., -1., 0.]),
            Vertex([-1., 1., 0.]),
            End,
        ] {
            c.submit(&mut s, cmd);
        }
        let expected = (api.texture_pair)() && (!different || (api.sampler_pair)()) && !swizzle;
        assert_eq!(s.device_active(), expected);
        if expected {
            let (state, words) = submitted(f::TRIANGLES);
            assert_eq!(state[0] >> f::COMBINE_SHIFT & 15, f::COMBINE_TEXTURE_ADD);
            assert_eq!(state[0] & f::SEPARATE_SAMPLERS != 0, different);
            assert_eq!(state[8], if different { f::MAG_LINEAR << 16 } else { 0 });
            let handles = [state[7], state[f::SECOND_TEXTURE]];
            assert!(handles[0] != 0 && handles[1] != 0 && handles[0] != handles[1]);
            for (v, [x, y]) in
                words
                    .chunks_exact(f::VERTEX_WORDS)
                    .zip([[0f32, 0.], [1., 0.], [0., 1.]])
            {
                assert_eq!(v[5..], [x, y, y, x].map(f32::to_bits));
            }
        } else {
            assert!(
                !take()
                    .iter()
                    .any(|call| matches!(call, Call::CreateTexture(..)))
            );
        }
        assert_eq!(c.take_error(), 0);
        drop(c);
        drop(s);
        take();
    }
}

#[test]
fn queued_sampler_limits_do_not_shift_the_next_triangle_or_state() {
    let _serial = begin();
    frame::install(&API);
    let mut state = frame::StateWords::default();
    state[0] = f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT;
    state[7] = 9;
    state[f::SECOND_TEXTURE] = 11;
    let sampler = |range| {
        frame::FrameSampler::new(
            f::MIP_LINEAR << f::MIP_SHIFT | range << 16,
            || [0.; 4],
            || false,
        )
        .unwrap()
    };
    // Only the optional last word changes. The recorder must not
    // coalesce different clamps or carry either clamp into the last draw.
    let limits = [0u32, 4, 4 | 9 << 24, 9 << 24, 0];
    for (i, &range) in limits.iter().enumerate() {
        sampler(range & 0xffff)
            .pair(sampler(range >> 16), &API)
            .unwrap()
            .write(&mut state);
        assert!(frame::record(2, &state, &[[i as u32; frame::TRIANGLE]]));
    }
    assert!(frame::flush_device());
    let calls = take();
    let [Call::Submit(2, words)] = &calls[..] else {
        panic!("{calls:?}");
    };
    let stream = commands(words);
    assert_eq!(stream.len(), 2 * limits.len());
    for (i, pair) in stream.chunks_exact(2).enumerate() {
        let [(f::STATE, draw), (f::TRIANGLES, triangle)] = pair else {
            panic!("{pair:?}");
        };
        let extra = usize::from(limits[i] != 0);
        assert_eq!(draw.len(), f::STATE_WORDS + extra);
        assert_eq!(draw.get(f::PAIR_LIMITS).copied().unwrap_or(0), limits[i]);
        assert_eq!(*triangle, [i as u32; frame::TRIANGLE]);
    }
}

#[test]
fn paired_units_share_one_live_chain_for_either_mip_sampler() {
    use crate::SamplerValue::Integer;
    let _serial = begin();
    for mip in 0..2 {
        let (mut c, mut s) = target();
        s.enable_device(&API);
        let id = sprite_fragment(
            &mut c,
            r#"#version 120
uniform sampler2D a;
uniform sampler2D b;
varying vec2 uv;
void main(){ gl_FragColor=texture2D(a,uv)+texture2D(b,uv.yx); }"#,
        );
        let loc = c.programs.location(id, "b", true).unwrap();
        c.programs.uniform(loc, 1, 0x1404, false, |_| 1.).unwrap();
        let mut sampler = 0;
        c.gen_samplers(1, |_, name| sampler = name);
        c.sampler_parameter(sampler, 0x2801, Integer(0x2700));
        c.bind_sampler(mip, sampler);
        c.bind_texture(0xde1, 7);
        c.parameter(0xde1, 0x2801, 0x2600);
        c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [64, 128, 255, 255]);
        c.image(0xde1, 1, 4, [1, 1], 0, |_, _| [255; 4]);
        c.active_texture(0x84c1);
        c.bind_texture(0xde1, 7);
        take();
        for cmd in [
            Begin(4),
            Vertex([-1., -1., 0.]),
            Vertex([1., -1., 0.]),
            Vertex([-1., 1., 0.]),
            End,
        ] {
            c.submit(&mut s, cmd);
        }
        assert!(crate::flush_device());
        let calls = take();
        let uploads: Vec<_> = calls
            .iter()
            .filter(|call| {
                matches!(
                    call,
                    Call::CreateTexture(..) | Call::Upload(..) | Call::ReleaseTexture(..)
                )
            })
            .collect();
        let Some(Call::Submit(_, words)) =
            calls.iter().find(|call| matches!(call, Call::Submit(..)))
        else {
            panic!("{calls:?}");
        };
        let state = commands(words)
            .into_iter()
            .find(|p| p.0 == f::STATE)
            .unwrap()
            .1;
        let handle = state[7];
        assert_ne!(handle, 0);
        assert_eq!(state[f::SECOND_TEXTURE], handle);
        assert_eq!(
            uploads,
            [
                &Call::CreateTexture(2, 2, 2, false),
                &Call::Upload(handle, 0, 4),
                &Call::Upload(handle, 1, 1)
            ]
        );
        assert_eq!(c.take_error(), 0);
        drop(c);
        drop(s);
        assert_eq!(
            take()
                .iter()
                .filter(|call| **call == Call::ReleaseTexture(handle))
                .count(),
            1
        );
    }
}

#[test]
fn sampled_products_preserve_tint_order_and_reject_extra_factors() {
    let _serial = begin();
    for (expr, mode, swap) in [
        ("x*k*y", f::COMBINE_MODULATE_TEXTURE, false),
        ("x*(k*y)", f::COMBINE_MODULATE_TEXTURE, true),
        ("k*(x*y)", f::COMBINE_TEXTURE_MUL_COLOR, false),
        ("x*y*k", f::COMBINE_TEXTURE_MUL_COLOR, false),
        ("x*y.bgra*k", 0, false),
        ("x*y*(k+1.0)", 0, false),
        ("(x*k)*(y*k)", 0, false),
        ("(x+y)*k", 0, false),
    ] {
        let (mut c, mut s) = target();
        s.enable_device(&API);
        let source = r#"#version 120
uniform sampler2D a;
uniform sampler2D b;
varying vec2 uv;
void main(){
    vec4 x=texture2D(a,uv);
    vec4 y=texture2D(b,uv.yx);
    vec4 k=vec4(1.0,uv,0.5);
    gl_FragColor=EXPR;
}"#;
        let id = sprite_fragment(&mut c, &source.replace("EXPR", expr));
        let loc = c.programs.location(id, "b", true).unwrap();
        c.programs.uniform(loc, 1, 0x1404, false, |_| 1.).unwrap();
        for unit in 0..2 {
            c.active_texture(0x84c0 + unit);
            c.bind_texture(0xde1, 7 + unit);
            c.parameter(0xde1, 0x2801, 0x2600);
            c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [64, 128, 255, 255]);
        }
        take();
        for cmd in [
            Begin(4),
            Vertex([-1., -1., 0.]),
            Vertex([1., -1., 0.]),
            Vertex([-1., 1., 0.]),
            End,
        ] {
            c.submit(&mut s, cmd);
        }
        assert_eq!(s.device_active(), mode != 0, "{expr}");
        if mode != 0 {
            let (state, words) = submitted(f::TRIANGLES_F32);
            assert_eq!(state[0] >> f::COMBINE_SHIFT & 15, mode, "{expr}");
            for (v, [x, y]) in
                words
                    .chunks_exact(f::FLOAT_VERTEX_WORDS)
                    .zip([[0f32, 0.], [1., 0.], [0., 1.]])
            {
                assert_eq!(v[4..8], [1., x, y, 0.5].map(f32::to_bits));
                let st = if swap { [y, x, x, y] } else { [x, y, y, x] };
                assert_eq!(v[8..], st.map(f32::to_bits));
            }
        } else {
            assert!(!take().iter().any(|e| matches!(e, Call::CreateTexture(..))));
        }
        assert_eq!(c.take_error(), 0);
        drop(c);
        drop(s);
        take();
    }
}

#[test]
fn fixed_pairs_pack_distinct_units_and_decline_unrepresentable_combinations() {
    static SHARED: FrameApi = FrameApi {
        sampler_pair: || false,
        ..API
    };
    static UNTINTED: FrameApi = FrameApi {
        tinted_pair: || false,
        ..API
    };
    let _serial = begin();
    for (api, mode, format, color, q, accelerated) in [
        (&UNTINTED, 0x2100, 4, 0.5, 1., false),
        (&UNTINTED, 0x2100, 4, 1., 1., true),
        (&API, 0x1e01, 4, 0.5, 1., true),
        (&API, 0x1e01, 3, 0.5, 1., true),
        (&UNTINTED, 0x1e01, 3, 0.5, 1., false),
        (&API, 0x2100, 4, 1., 1., true),
        (&API, 0x2100, 4, 0.5, 1., true),
        (&API, 0x1e01, 4, 1., 2., false),
        (&SHARED, 0x1e01, 4, 1., 1., false),
    ] {
        let (mut c, mut s) = target();
        s.enable_device(api);
        for unit in [1, 7] {
            c.active_texture(0x84c0 + unit);
            c.bind_texture(0xde1, unit);
            c.parameter(0xde1, 0x2801, 0x2600);
            c.parameter(0xde1, 0x2800, if unit == 1 { 0x2600 } else { 0x2601 });
            let components = if unit == 1 { format } else { 4 };
            c.image(0xde1, 0, components, [1, 1], 0, |_, _| [255, 128, 255, 255]);
            c.submit(&mut s, Enable(0xde1, true));
            if unit == 1 {
                c.submit(
                    &mut s,
                    crate::Command::Fixed(Fixed::Environment(
                        0x2300,
                        0x2200,
                        crate::SamplerValue::Integer(mode),
                    )),
                );
            }
        }
        take();
        for cmd in [
            Rgba([color; 4]),
            Begin(4),
            MultiTex(0x84c1, [0.125, 0.25, 0., 1.]),
            MultiTex(0x84c7, [0.5, 0.75, 0., q]),
            Vertex([-1., -1., 0.]),
            Vertex([1., -1., 0.]),
            Vertex([-1., 1., 0.]),
            End,
        ] {
            c.submit(&mut s, cmd);
        }
        assert_eq!(s.device_active(), accelerated);
        if accelerated {
            let (opcode, stride) = if color == 1. {
                (f::TRIANGLES, f::VERTEX_WORDS)
            } else {
                (f::TRIANGLES_F32, f::FLOAT_VERTEX_WORDS)
            };
            let (state, words) = submitted(opcode);
            let expected = if (mode == 0x2100 || format == 3) && color != 1. {
                let rgb = if mode == 0x2100 { color } else { 1. };
                for v in words.chunks_exact(stride) {
                    assert_eq!(v[4..8], [rgb, rgb, rgb, color].map(f32::to_bits));
                }
                f::COMBINE_MODULATE_TEXTURE
            } else {
                f::COMBINE_TEXTURE_MUL
            };
            assert_eq!(state[0] >> f::COMBINE_SHIFT & 15, expected);
            assert_ne!(state[0] & f::SEPARATE_SAMPLERS, 0);
            assert_ne!(state[7], state[f::SECOND_TEXTURE]);
            for v in words.chunks_exact(stride) {
                assert_eq!(v[stride - 4..], [0.125, 0.25, 0.5, 0.75].map(f32::to_bits));
            }
        } else {
            assert!(!take().iter().any(|e| matches!(e, Call::CreateTexture(..))));
            assert_eq!(
                s.pixels()[12 * 16 + 2],
                if mode == 0x2100 { 0x802080 } else { 0xff40ff }
            );
        }
        assert_eq!(c.take_error(), 0);
        drop(c);
        drop(s);
        take();
    }
}

#[test]
fn varying_product_keeps_both_planes_until_the_fragment() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    sprite_fragment(&mut c, PRODUCT_FRAGMENT);
    let draw = |c: &mut crate::Context, s: &mut crate::Surface| {
        for cmd in [
            Begin(4),
            Vertex([-1., -1., 0.]),
            Vertex([1., -1., 0.]),
            Vertex([-1., 1., 0.]),
            End,
        ] {
            c.submit(s, cmd);
        }
    };
    draw(&mut c, &mut s);
    assert!(s.device_active());
    let (state, words) = submitted(f::TRIANGLES);
    assert_eq!(state[0] >> f::COMBINE_SHIFT & 15, f::COMBINE_PRODUCT);
    assert_eq!(state[7..9], [0, 0]);
    for (v, [x, y]) in words
        .chunks_exact(f::VERTEX_WORDS)
        .zip([[0f32, 0.], [1., 0.], [0., 1.]])
    {
        assert_eq!(v[4].to_le_bytes(), [x, x, y, 1.].map(|c| (c * 255.) as u8));
        assert_eq!(v[5..], [x, 1. - x, x, 1.].map(f32::to_bits));
    }
    // A third varying factor cannot share either interpolation plane.
    sprite_fragment(
        &mut c,
        &PRODUCT_FRAGMENT.replace("uv.x,1.);", "uv.x,1.)*uv.y;"),
    );
    draw(&mut c, &mut s);
    assert!(!s.device_active());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn program_triangles_specialize_to_device_combines() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    sprite_program(&mut c);
    c.bind_texture(0xde1, 5);
    c.parameter(0xde1, 0x2801, 0x2600);
    c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [255, 128, 0, 200]);
    // A zero tint alpha discards every fragment without a device draw.
    sprite(&mut c, &mut s, [1., 1., 1., 0.], [0., 0.]);
    assert_eq!(take(), []);
    assert!(!s.device_active());
    let base = f::ALPHA_TEST | 4 << f::ALPHA_FUNC_SHIFT | 7 << f::COLOR_MASK_SHIFT;
    let tint = [0.5, 1., 0.25, 0.75];
    sprite(&mut c, &mut s, tint, [0., 0.]);
    assert!(s.device_active());
    let (state, tris) = submitted(f::TRIANGLES_F32);
    assert_eq!(state[0], base | f::COMBINE_MODULATE << f::COMBINE_SHIFT);
    assert_eq!(state[2], (1f32 / 256.).to_bits());
    assert_ne!(state[7], 0);
    assert_eq!(tris.len(), 3 * f::FLOAT_VERTEX_WORDS);
    let strq = |s: f32, t: f32| [s, t, 0., 1.].map(f32::to_bits);
    for (v, st) in tris
        .chunks_exact(f::FLOAT_VERTEX_WORDS)
        .zip([[0., 0.], [1., 0.], [0., 1.]])
    {
        assert_eq!(v[4..8], tint.map(f32::to_bits));
        assert_eq!(v[8..], strq(st[0], st[1]));
    }
    // The mask keeps tint RGB and multiplies texel alpha.
    sprite(&mut c, &mut s, tint, [1., 0.]);
    let (state, _) = submitted(f::TRIANGLES_F32);
    assert_eq!(
        state[0],
        base | f::COMBINE_MODULATE_ALPHA << f::COMBINE_SHIFT
    );
    // A tint outside [0, 1] or a partial fade needs the CPU.
    for (tint, shape) in [([2., 1., 1., 1.], [0., 0.]), (tint, [0., 0.25])] {
        sprite(&mut c, &mut s, tint, shape);
        assert!(!s.device_active());
        s.present_device(0);
        s.present_device(0);
        take();
    }
    // The planar branch reads lane R into every channel.
    let planar = c
        .programs
        .location(c.programs.current_id(), "planar", true)
        .unwrap();
    c.programs
        .uniform(planar, 1, 0x1404, false, |_| 1.)
        .unwrap();
    sprite(&mut c, &mut s, [1.; 4], [0., 0.]);
    assert!(!s.device_active());
}

#[test]
fn sampler_lod_only_encodes_exact_visible_bounds() {
    let _serial = begin();
    let pack = frame::sampler_lod;
    let last = f::MAX_LEVELS - 1;
    let top = last as f32;
    assert_eq!(pack(0., -1000., 1000., last), Some(0));
    let decode = |word| (f::lod_bias(word), f::lod_min(word), f::lod_max(word));
    assert_eq!(
        decode(pack(-8., 0.0625, top - 0.0625, last).unwrap()),
        (-128, 1, f::LAST_LOD - 1)
    );
    assert_eq!(decode(pack(7.9375, -1., 0., last).unwrap()), (127, 0, 0));
    assert_eq!(decode(pack(0., 3.1, 4., 2).unwrap()), (0, 32, f::LAST_LOD));
    assert_eq!(decode(pack(0., -1., -0.5, 2).unwrap()), (0, 0, 0));
    for (bias, min, max) in [
        (0.01, 0., 1.),
        (-8.0625, 0., 1.),
        (8., 0., 1.),
        (0., 0.1, 1.),
        (0., 0., 0.99),
        (0., 2., 1.),
        (0., f32::NAN, 1.),
        (0., 0., f32::NAN),
    ] {
        assert_eq!(pack(bias, min, max, last), None);
    }
    assert_eq!(pack(0., 0., 1., f::MAX_LEVELS), None);
}

#[test]
fn sampler_limits_fold_forced_filters_and_reject_inexact_limits_before_upload() {
    use crate::SamplerValue::{Integer, Number};
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.bind_texture(0xde1, 7);
    c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [128; 4]);
    c.image(0xde1, 1, 4, [1, 1], 0, |_, _| [64; 4]);
    let mut name = 0;
    c.gen_samplers(1, |_, id| name = id);
    c.bind_sampler(0, name);
    c.sampler_parameter(name, 0x2801, Integer(0x2702));
    c.sampler_parameter(name, 0x813a, Number(0.75));
    c.sampler_parameter(name, 0x813b, Number(0.8));
    assert!(c.textures.sampler().unwrap().device_texture().is_none());
    assert!(take().iter().all(|c| !matches!(c, Call::CreateTexture(..))));
    c.sampler_parameter(name, 0x813b, Number(0.75));
    let (id, sampler) = c.textures.sampler().unwrap().device_texture().unwrap();
    assert_eq!(
        (f::lod_min(sampler.word), f::lod_max(sampler.word)),
        (12, 12)
    );
    let spatial = f::MIN_LINEAR | f::MAG_LINEAR;
    assert_eq!(sampler.word & spatial, 0);
    c.sampler_parameter(name, 0x813a, Number(0.));
    let (same, sampler) = c.textures.sampler().unwrap().device_texture().unwrap();
    assert_eq!((same, sampler.word & spatial), (id, f::MAG_LINEAR));
    c.sampler_parameter(name, 0x813b, Number(0.));
    let (same, sampler) = c.textures.sampler().unwrap().device_texture().unwrap();
    assert_eq!(
        (same, f::lod_min(sampler.word), f::lod_max(sampler.word)),
        (id, 0, 0)
    );
    assert_eq!(sampler.word & spatial, spatial);
    assert!(matches!(
        take()[..],
        [
            Call::CreateTexture(2, 2, 2, false),
            Call::Upload(_, 0, 4),
            Call::Upload(_, 1, 1)
        ]
    ));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn base_only_filter_reuses_a_chain_until_its_content_or_range_changes() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.bind_texture(0xde1, 7);
    c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [128; 4]);
    c.image(0xde1, 1, 4, [1, 1], 0, |_, _| [255; 4]);
    let sample = |c: &crate::Context| c.textures.sampler().unwrap().device_texture().unwrap();
    c.parameter(0xde1, 0x2801, 0x2703);
    let id = sample(&c).0;
    take();
    c.parameter(0xde1, 0x2801, 0x2601);
    let (handle, state) = sample(&c);
    assert_eq!(handle, id);
    assert_eq!(state.word >> f::MIP_SHIFT & 3, f::MIP_NONE);
    c.parameter(0xde1, 0x2801, 0x2703);
    assert_eq!(sample(&c).0, id);
    assert!(take().is_empty());

    c.sub_image(0xde1, 1, [0, 0], [1, 1], |_, _| [17; 4]);
    let edited = sample(&c).0;
    assert_ne!(edited, id);
    assert!(take().contains(&Call::ReleaseTexture(id)));
    c.parameter(0xde1, 0x813c, 1);
    assert_ne!(sample(&c).0, edited);
    let calls = take();
    assert!(calls.contains(&Call::ReleaseTexture(edited)));
    assert!(calls.contains(&Call::CreateTexture(1, 1, 1, false)));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn one_level_sampler_keeps_the_spatial_decision_and_bias() {
    let _serial = begin();
    let pack =
        |filters, bias, min, max| frame::sampler_filter(filters, f::MIP_NONE, bias, min, max, 0);
    for (filters, spatial) in [
        ([true, false], f::MIN_LINEAR),
        ([false, true], f::MAG_LINEAR),
    ] {
        let word = pack(filters, -0.25, 0., 4.).unwrap();
        assert_eq!(word, spatial | 0xfc << f::LOD_BIAS_SHIFT);
        let both = f::MIN_LINEAR | f::MAG_LINEAR;
        assert_eq!(
            pack(filters, 0., 0.25, 4.),
            Some(if filters[0] { both } else { 0 })
        );
        assert_eq!(
            pack(filters, 0., -1., 0.),
            Some(if filters[1] { both } else { 0 })
        );
        assert_eq!(pack(filters, 0., 0.25, 0.), None);
        assert_eq!(pack(filters, 0.1, 0., 4.), None);
    }
}

#[test]
fn color_border_needs_device_support_only_for_reachable_nonzero_taps() {
    let pack = |word, rgba| frame::FrameSampler::new(word, || rgba, || false);
    assert!(pack(f::WRAP_BORDER, [0., 0., 0., -0.]).is_some());
    assert!(pack(f::WRAP_EDGE, [1.; 4]).is_some());
    assert!(pack(f::WRAP_BORDER << 2, [1.; 4]).is_none());
    assert!(frame::FrameSampler::new(f::WRAP_BORDER, || [f32::INFINITY; 4], || true).is_none());
    let alpha = frame::FrameSampler::new(f::WRAP_BORDER, || [1., 1., 1., 0.], || true).unwrap();
    assert!(!alpha.opaque_border());
}

#[test]
fn coordinate_limits_are_device_specific_and_cleared_on_rebinding() {
    let both = f::MIN_LINEAR | f::MAG_LINEAR;
    let sampler = |word| frame::FrameSampler::new(word, || [0.; 4], || true).unwrap();
    let mirror = sampler(f::WRAP_MIRROR | (f::WRAP_MIRROR << 2));
    let limited = |axes| mirror.limit_coords(axes, || f::MIRROR_ONCE).unwrap();
    let mut state = frame::StateWords::default();
    state[0] = f::FOG;
    for (axes, expected) in [
        ([true, true], f::LIMIT_S | f::LIMIT_T),
        ([true, false], f::LIMIT_S),
        ([false, true], f::LIMIT_T),
        ([false, false], 0),
    ] {
        limited(axes).write(&mut state);
        assert_eq!(state[0], f::FOG | expected);
        assert_eq!(state[8], mirror.word);
    }
    assert!(mirror.limit_coords([true, true], || 0).is_none());
    assert!(
        sampler(f::WRAP_BORDER | both)
            .limit_coords([true, false], || f::MIRROR_ONCE)
            .is_none()
    );
    assert!(
        sampler(f::WRAP_EDGE)
            .limit_coords([false, false], || panic!())
            .is_some()
    );
}

#[test]
fn legacy_clamp_limits_coordinates_before_linear_border_taps() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.bind_texture(0xde1, 7);
    c.image(0xde1, 0, 4, [1, 1], 0, |_, _| [255, 0, 0, 255]);
    c.set_texture_value(0xde1, 0x1004, crate::SamplerValue::Color([0., 0., 1., 1.]));
    for (axis, uv, shift, limit) in [
        (0x2802, [-1., 0.5], 0, f::LIMIT_S),
        (0x2803, [0.5, 2.], 2, f::LIMIT_T),
    ] {
        c.parameter(0xde1, axis, 0x2900);
        for (min, mag) in [(0x2601, 0x2601), (0x2600, 0x2601), (0x2601, 0x2600)] {
            c.parameter(0xde1, 0x2801, min);
            c.parameter(0xde1, 0x2800, mag);
            let sampler = c.textures.sampler().unwrap();
            let rho2 = if mag == 0x2601 { 0. } else { 4. };
            assert_eq!(sampler.lookup(uv, rho2), [0.5, 0., 0.5, 1.]);
            if min == mag {
                let (_, state) = sampler.device_texture().unwrap();
                let mut words = frame::StateWords::default();
                state.write(&mut words);
                assert_eq!(words[0], limit);
                assert_eq!(words[8] & 15, f::WRAP_BORDER << shift);
            } else {
                assert!(sampler.device_texture().is_none());
            }
        }
        c.parameter(0xde1, 0x2801, 0x2600);
        c.parameter(0xde1, 0x2800, 0x2600);
        let sampler = c.textures.sampler().unwrap();
        assert_eq!(sampler.lookup(uv, 0.), [1., 0., 0., 1.]);
        let (_, state) = sampler.device_texture().unwrap();
        assert_eq!(state.word & 15, f::WRAP_EDGE << shift);
        c.parameter(0xde1, axis, 0x812d);
        c.parameter(0xde1, 0x2800, 0x2601);
        let sampler = c.textures.sampler().unwrap();
        assert_eq!(sampler.lookup(uv, 0.), [0., 0., 1., 1.]);
        assert!(sampler.device_texture().is_some());
        c.parameter(0xde1, axis, 0x2901);
    }
    assert_eq!(c.take_error(), 0);
}

#[test]
fn sampler_edits_keep_recorded_state_and_reuse_the_device_texture() {
    use crate::SamplerValue::Integer;
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.bind_texture(0xde1, 7);
    c.parameter(0xde1, 0x2801, 0x2601);
    c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [128; 4]);
    c.submit(&mut s, Enable(0xde1, true));
    c.submit(&mut s, Clear(0x4100));
    let mut name = 0;
    c.gen_samplers(1, |_, id| name = id);
    c.bind_sampler(0, name);
    c.sampler_parameter(name, 0x2801, Integer(0x2600));
    c.sampler_parameter(name, 0x2800, Integer(0x2600));
    triangle(&mut c, &mut s, 0., [1.; 3]);
    c.sampler_parameter(name, 0x2802, Integer(0x812f));
    c.sampler_parameter(name, 0x8501, crate::SamplerValue::Number(-1.25));
    triangle(&mut c, &mut s, 0., [1.; 3]);
    c.delete_sampler(name);
    triangle(&mut c, &mut s, 0., [1.; 3]);
    assert!(crate::flush_device());
    let calls = take();
    let [
        Call::CreateSurface(..),
        Call::CreateTexture(2, 2, 1, false),
        Call::Upload(handle, 0, 4),
        Call::Submit(_, words),
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    let states: Vec<_> = commands(words)
        .into_iter()
        .filter(|(op, _)| *op == f::STATE)
        .map(|(_, data)| (data[7], data[8]))
        .collect();
    let t = f::WRAP_REPEAT << 2;
    assert_eq!(
        states,
        [
            (*handle, t | f::WRAP_REPEAT),
            (*handle, t | f::WRAP_EDGE | (0xec << f::LOD_BIAS_SHIFT)),
            (*handle, t | f::WRAP_REPEAT | f::MIN_LINEAR | f::MAG_LINEAR)
        ]
    );
    // Inexact bias still forces software, even with color border support.
    c.gen_samplers(1, |_, id| name = id);
    c.bind_sampler(0, name);
    c.sampler_parameter(name, 0x2801, Integer(0x2600));
    c.sampler_parameter(name, 0x2802, Integer(0x812d));
    for bias in [0.01, 8., -8.25] {
        c.sampler_parameter(name, 0x8501, crate::SamplerValue::Number(bias));
        assert!(c.textures.sampler().unwrap().device_texture().is_none());
    }
    c.sampler_parameter(name, 0x8501, Integer(0));
    let (t, sampler) = c.textures.sampler().unwrap().device_texture().unwrap();
    assert_eq!((t, sampler.word & 3), (*handle, f::WRAP_BORDER));
    let colors = [[1., 0.25, 0., 1.], [1., 0.25, 0., 0.5], [0.; 4]];
    for color in colors {
        c.sampler_parameter(name, 0x1004, crate::SamplerValue::Color(color));
        triangle(&mut c, &mut s, 0., [1.; 3]);
    }
    assert!(s.device_active());
    assert!(crate::flush_device());
    let calls = take();
    let [Call::Submit(_, words)] = &calls[..] else {
        panic!("{calls:?}")
    };
    let borders: Vec<_> = commands(words)
        .into_iter()
        .filter(|(op, _)| *op == f::STATE)
        .map(|(_, data)| {
            assert_eq!(data[7], t);
            <[u32; 4]>::try_from(&data[f::BORDER_COLOR..]).unwrap()
        })
        .collect();
    assert_eq!(borders, colors.map(|c| c.map(f32::to_bits)));
    assert_eq!(crate::frame_stats().demotions, 0);
    assert_eq!(c.take_error(), 0);
}

fn offscreen_quad(c: &mut crate::Context, s: &mut crate::Surface, format: u32) {
    let mut name = 0;
    c.gen_framebuffers(1, |_, id| name = id);
    c.bind_framebuffer(0x8d40, name);
    c.bind_texture(0xde1, 21);
    c.image(0xde1, 0, format as i32, [16, 16], 0, |_, _| {
        [31, 47, 53, 61]
    });
    c.framebuffer_texture_2d(0x8d40, 0x8ce0, 0xde1, 21, 0);
    let xy = [[-1f32, -1.], [1., -1.], [-1., 1.], [1., 1.]];
    c.pointer(0x8074, 2, 0x1406, 0, xy.as_ptr().cast());
    c.client(0x8074, true);
    c.submit(s, Color([1., 0., 0.]));
    // SAFETY: all four two-component client positions are live for the draw.
    unsafe { c.draw(s, 5, 0, 4, None) }
    c.client(0x8074, false);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn offscreen_mip_pair_replays_both_limits_and_independent_borders() {
    use crate::SamplerValue::{Color as Border, Integer, Number};
    let _serial = begin();
    for (fail, borders) in [(0, false), (3, false), (0, true), (3, true)] {
        let (mut c, mut s) = target();
        s.enable_device(&API);
        for (unit, base, tail, min) in [
            (0, [0, 252, 252, 255], [252, 252, 0, 255], 0.25),
            (1, [255, 0, 255, 255], [255, 252, 255, 255], 0.5),
        ] {
            c.active_texture(0x84c0 + unit);
            c.bind_texture(0xde1, 1 + unit);
            c.image(0xde1, 0, 4, [2, 1], 0, |_, _| base);
            c.image(0xde1, 1, 4, [1, 1], 0, |_, _| tail);
            let mut sampler = 0;
            c.gen_samplers(1, |_, name| sampler = name);
            c.sampler_parameter(sampler, 0x2801, Integer(0x2703));
            c.sampler_parameter(sampler, 0x813a, Number(min));
            if borders {
                // Both lookups use half a border at every mip. The first
                // limits S, the second limits T.
                let (color, uv) = if unit == 0 {
                    ([0., 0., 1., 1.], [-2., 0.5, 0., 1.])
                } else {
                    ([0., 1., 0., 1.], [0.5, 2., 0., 1.])
                };
                c.sampler_parameter(sampler, 0x2802 + unit, Integer(0x2900));
                c.sampler_parameter(sampler, 0x1004, Border(color));
                c.submit(&mut s, MultiTex(0x84c0 + unit, uv));
            }
            c.bind_sampler(unit, sampler);
            c.submit(&mut s, Enable(0xde1, true));
            c.environment(
                0x2300,
                0x2200,
                Integer(if unit == 0 { 0x1e01 } else { 0x2100 }),
            );
        }
        c.active_texture(0x84cf);
        take();
        FAIL_OFFSCREEN.store(fail, Relaxed);
        offscreen_quad(&mut c, &mut s, 0x8058);
        let calls = take();
        let mut packets = calls.iter().filter_map(|call| match call {
            Call::Submit(_, words) => Some(commands(words)),
            _ => None,
        });
        let packet = packets.next().expect("paired offscreen draw");
        assert!(packets.next().is_none());
        let [(f::STATE, state), (f::TRIANGLES, vertices)] = &packet[..] else {
            panic!("{packet:?}");
        };
        assert_eq!(state[f::PAIR_LIMITS], 4 | 8 << 16);
        if borders {
            let flags = f::LIMIT_S | f::SECOND_LIMIT_T | f::SECOND_BORDER;
            assert_eq!(state[0] & flags, flags);
            assert_eq!(state.len(), f::MAX_STATE_WORDS);
            assert_eq!(
                state[f::SECOND_BORDER_COLOR..],
                [0., 1., 0., 1.].map(f32::to_bits)
            );
        }
        assert_eq!(vertices.len(), 6 * f::VERTEX_WORDS);
        c.read_surface(&mut s, |p| {
            let rgba = if fail == 0 {
                [0x30, 0x20, 0x10, 255]
            } else if borders {
                // (31.5, 126, 222) times (127.5, 190.5, 127.5).
                [16, 94, 111, 255]
            } else {
                // Both LOD floors apply to constant coordinates on replay.
                [63, 125, 189, 255]
            };
            assert_eq!(p.rgba(2, 2), rgba);
            assert_eq!(p.rgba(13, 13), rgba);
        });
    }
}

#[test]
fn offscreen_color_uses_one_transfer_per_draw_and_keeps_window_contents() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, Clear(0x4100));
    assert!(s.device_active());
    take();
    for (format, write, expected) in [
        (0x8058, 15, [0x30, 0x20, 0x10, 255]),
        (0x8051, 7, [0x30, 0x20, 0x10, 255]),
        (0x822b, 3, [0x30, 0x20, 0, 255]),
        (0x8229, 1, [0x30, 0, 0, 255]),
    ] {
        offscreen_quad(&mut c, &mut s, format);
        let calls = take();
        let data = calls
            .iter()
            .find_map(|call| match call {
                Call::Submit(_, words) if words[0] & 255 == f::STATE => Some(commands(words)),
                _ => None,
            })
            .expect("offscreen device draw");
        assert_eq!(data.len(), 2);
        assert_eq!((data[0].1[0] >> f::COLOR_MASK_SHIFT) & 15, write);
        assert_eq!(
            (data[1].0, data[1].1.len()),
            (f::TRIANGLES, 6 * f::VERTEX_WORDS)
        );
        assert_eq!(
            calls
                .iter()
                .filter(|v| matches!(v, Call::Write(_, f::COLOR, 1024)))
                .count(),
            1
        );
        assert_eq!(
            calls
                .iter()
                .filter(|v| matches!(v, Call::Read(_, f::COLOR)))
                .count(),
            1
        );
        c.read_surface(&mut s, |p| assert_eq!(p.rgba(2, 9), expected));
        assert!(s.device_active());
    }
    drop(s);
    assert_eq!(
        take()
            .iter()
            .filter(|v| matches!(v, Call::ReleaseSurface(_)))
            .count(),
        2
    );
}

#[test]
fn offscreen_color_replays_after_transport_failure() {
    let _serial = begin();
    for fail in [1, 2, 3, 4] {
        let (mut c, mut s) = target();
        s.enable_device(&API);
        FAIL_OFFSCREEN.store(fail, Relaxed);
        c.submit(&mut s, Fixed(Fixed::ColorMask([true, false, false, false])));
        offscreen_quad(&mut c, &mut s, 0x8058);
        c.read_surface(&mut s, |p| {
            for y in 0..16 {
                for x in 0..16 {
                    assert_eq!(p.rgba(x, y), [255, 47, 53, 61]);
                }
            }
        });
        drop(s);
        let calls = take();
        assert!(
            calls
                .iter()
                .any(|v| matches!(v, Call::CreateSurface(16, 16)))
        );
        assert_eq!(
            calls
                .iter()
                .filter(|v| matches!(v, Call::ReleaseSurface(_)))
                .count(),
            usize::from(fail != 1)
        );
        assert_eq!(frame::frame_stats().reads, 0);
        assert!(!frame::frame_stats().failed);
    }
    FAIL_OFFSCREEN.store(0, Relaxed);
}

#[test]
fn offscreen_depth_transfers_and_failed_reads_keep_both_original_planes() {
    let _serial = begin();
    for fail in [0, 5, 6] {
        let (mut c, mut s) = target();
        s.enable_device(&API);
        offscreen_quad(&mut c, &mut s, 0x8058);
        take();
        let mut rb = 0;
        c.gen_renderbuffers(1, |_, name| rb = name);
        c.bind_renderbuffer(0x8d41, rb);
        c.renderbuffer_storage(0x8d41, 0x81a5, 19, 17);
        c.framebuffer_renderbuffer(0x8d40, 0x8d00, 0x8d41, rb);
        c.submit(&mut s, Enable(0xb71, true));
        c.submit(&mut s, Clear(0x4100));
        c.submit(&mut s, Fixed(Fixed::ColorMask([true, false, false, false])));
        FAIL_OFFSCREEN.store(fail, Relaxed);
        triangle(&mut c, &mut s, 0., [1., 0., 0.]);
        FAIL_OFFSCREEN.store(0, Relaxed);
        let calls = take();
        assert!(
            matches!(
                calls[..],
                [
                    Call::ReleaseSurface(_),
                    Call::CreateSurface16(16, 16),
                    Call::Write(_, f::COLOR, 1024),
                    Call::Write(_, f::DEPTH, 512),
                    ..
                ]
            ),
            "{calls:?}"
        );
        if fail != 5 {
            assert!(matches!(
                calls[4..],
                [
                    Call::Submit(_, _),
                    Call::Read(_, f::COLOR),
                    Call::Read(_, f::DEPTH),
                    ..
                ]
            ));
        }
        c.read_surface(&mut s, |p| {
            if fail == 0 {
                assert_eq!(p.rgba(8, 8), [0x30, 0x20, 0x10, 255]);
                assert_eq!(p.depth_at(8, 8), 0.);
                assert_eq!(p.depth_at(9, 8), 0x3e80 as f32 / 65535.);
            } else {
                assert_eq!(p.rgba(8, 8), [255, 0, 0, 0]);
                assert_eq!(p.depth_at(8, 8), 32768. / 65535.);
                assert_eq!(p.depth_at(0, 15), 1.);
                assert!(matches!(calls.last(), Some(Call::ReleaseSurface(_))));
            }
        });
        assert_eq!(c.take_error(), 0);
        drop(s);
        take();
    }
}

#[test]
fn offscreen_stencil_replay_preserves_all_original_attachments() {
    let _serial = begin();
    for (format, point, fail) in [
        (0x88f0, 0x821a, 0),
        (0x88f0, 0x821a, 5),
        (0x88f0, 0x821a, 6),
        (0x8d48, 0x8d20, 6),
    ] {
        let (mut c, mut s) = target();
        s.enable_device(&API);
        offscreen_quad(&mut c, &mut s, 0x8058);
        take();
        let mut rb = 0;
        c.gen_renderbuffers(1, |_, name| rb = name);
        c.bind_renderbuffer(0x8d41, rb);
        c.renderbuffer_storage(0x8d41, format, 19, 17);
        c.framebuffer_renderbuffer(0x8d40, point, 0x8d41, rb);
        c.submit(&mut s, Enable(0xb71, format == 0x88f0));
        c.submit(&mut s, Enable(0xb90, true));
        c.submit(&mut s, Fixed(Fixed::ClearStencil(0x35)));
        c.submit(&mut s, Clear(0x4500));
        c.submit(&mut s, Fixed(Fixed::StencilFunc(0x408, 0x202, 0xa5, 15)));
        c.submit(&mut s, Fixed(Fixed::StencilMask(0x408, 0xf0)));
        c.submit(&mut s, Fixed(Fixed::StencilOp(0x408, [0, 0x1e00, 0x1e01])));
        c.submit(&mut s, Fixed(Fixed::ColorMask([true, false, false, false])));
        FAIL_OFFSCREEN.store(fail, Relaxed);
        triangle(&mut c, &mut s, 0., [1., 0., 0.]);
        FAIL_OFFSCREEN.store(0, Relaxed);
        let calls = take();
        assert!(
            matches!(
                calls[..],
                [
                    Call::ReleaseSurface(_),
                    Call::CreateSurface24(16, 16),
                    Call::Write(_, f::COLOR, 1024),
                    Call::Write(_, f::DEPTH, 1024),
                    ..
                ]
            ),
            "{calls:?}"
        );
        if fail != 5 {
            assert!(matches!(
                calls[4..],
                [
                    Call::Submit(_, _),
                    Call::Read(_, f::COLOR),
                    Call::Read(_, f::DEPTH),
                    ..
                ]
            ));
        }
        c.read_surface(&mut s, |p| {
            if fail == 0 {
                // The transport returns the bytes of 0.25f32 as S8/Z24.
                assert_eq!(p.stencil_at(8, 8), 0);
                assert_eq!(p.depth_at(8, 8), 0x3e8000 as f32 / 16777215.);
                assert_eq!(p.rgba(8, 8), [0x30, 0x20, 0x10, 255]);
            } else {
                assert_eq!(p.stencil_at(8, 8), 0xa5);
                assert_eq!(p.stencil_at(0, 15), 0x35);
                assert_eq!(p.rgba(8, 8), [255, 0, 0, 0]);
                if format == 0x88f0 {
                    assert_eq!(p.depth_at(8, 8), 8388608. / 16777215.);
                    assert_eq!(p.depth_at(0, 15), 1.);
                }
                assert!(matches!(calls.last(), Some(Call::ReleaseSurface(_))));
            }
        });
        assert_eq!(c.take_error(), 0);
        drop(s);
        take();
    }
}

#[test]
fn offscreen_shader_and_renderbuffer_fallback_preserve_color_and_lifetime() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    let mut fb = 0;
    let mut rb = 0;
    c.gen_framebuffers(1, |_, name| fb = name);
    c.bind_framebuffer(0x8d40, fb);
    c.gen_renderbuffers(1, |_, name| rb = name);
    c.bind_renderbuffer(0x8d41, rb);
    c.renderbuffer_storage(0x8d41, 0x8058, 16, 16);
    c.framebuffer_renderbuffer(0x8d40, 0x8ce0, 0x8d41, rb);
    sprite_program(&mut c);
    c.bind_texture(0xde1, 5);
    c.parameter(0xde1, 0x2801, 0x2600);
    c.image(0xde1, 0, 4, [2, 2], 0, |_, _| [255, 128, 0, 200]);
    sprite(&mut c, &mut s, [1.; 4], [0., 0.]);
    let (state, _) = submitted(f::TRIANGLES);
    assert_eq!((state[0] >> f::COMBINE_SHIFT) & 15, f::COMBINE_MODULATE);
    assert_eq!((state[0] >> f::COLOR_MASK_SHIFT) & 15, 15);
    let tint = [0.5, 1., 0., 1.];
    sprite(&mut c, &mut s, tint, [0., 0.]);
    let (_, tris) = submitted(f::TRIANGLES_F32);
    assert_eq!(tris.len(), 3 * f::FLOAT_VERTEX_WORDS);
    for v in tris.chunks_exact(f::FLOAT_VERTEX_WORDS) {
        assert_eq!(v[4..8], tint.map(f32::to_bits));
    }
    // A failed float draw must still replay against the original pixels.
    FAIL_OFFSCREEN.store(3, Relaxed);
    sprite(&mut c, &mut s, tint, [0., 0.]);
    FAIL_OFFSCREEN.store(0, Relaxed);
    assert!(matches!(
        take()[..],
        [Call::Write(..), Call::Submit(..), Call::ReleaseSurface(_)]
    ));
    c.read_surface(&mut s, |p| {
        assert_eq!(p.rgba(1, 1), [128, 128, 0, 200]);
        assert_eq!(p.rgba(14, 14), [0x30, 0x20, 0x10, 255]);
    });
    assert!(take().is_empty());
    c.renderbuffer_storage(0x8d41, 0x822b, 8, 8);
    sprite(&mut c, &mut s, [1.; 4], [0., 0.]);
    assert!(matches!(
        take()[..],
        [
            Call::CreateSurface(8, 8),
            Call::Write(_, f::COLOR, 256),
            Call::Submit(_, _),
            Call::Read(_, f::COLOR)
        ]
    ));
    c.renderbuffer_storage(0x8d41, 0x8c43, 16, 16);
    c.submit(&mut s, Enable(0x8db9, true));
    sprite(&mut c, &mut s, [1.; 4], [0., 0.]);
    c.read_surface(&mut s, |p| assert_eq!(p.rgba(1, 1), [255, 188, 0, 200]));
    assert!(take().is_empty());
    assert_eq!(c.take_error(), 0);
}

#[test]
fn packed_window_preserves_cpu_planes_on_upload_and_read_failure() {
    let _serial = begin();
    static PACKED: FrameApi = FrameApi {
        write: |handle, plane, bytes| {
            if plane == f::DEPTH {
                for (i, &word) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    let patch = (2..6).contains(&(i % 16)) && (8..13).contains(&(i / 16));
                    assert_eq!(
                        u32::from_le_bytes(word),
                        if patch { 0xbfffffa6 } else { 0xbfffff55 }
                    );
                }
            }
            (API.write)(handle, plane, bytes)
        },
        ..API
    };
    for (fail, blit) in [(1, false), (5, false), (6, false), (6, true)] {
        let mut c = crate::Context::window(16, 16, true);
        let mut s = crate::Surface::window(true);
        assert!(s.resize(16, 16));
        for cmd in [
            Fixed(Fixed::ClearDepth(0.75)),
            Fixed(Fixed::ClearStencil(0x55)),
            Clear(0x4500),
            Enable(0xc11, true),
            Fixed(Fixed::Scissor([2, 3, 4, 5])),
            Fixed(Fixed::ClearStencil(0xa6)),
            Clear(0x400),
            Enable(0xc11, false),
        ] {
            c.submit(&mut s, cmd);
        }
        FAIL_OFFSCREEN.store(fail, Relaxed);
        s.enable_device(&PACKED);
        // Color-only clear must upload the two surviving planes.
        c.submit(&mut s, Clear(0x4000));
        if fail == 6 {
            assert!(s.device_active());
            c.submit(&mut s, Clear(0x100));
            if blit {
                c.blit_framebuffer(&mut s, [2, 3, 6, 8], [2, 11, 6, 16], 0x400, 0x2600);
            } else {
                c.read_stencil(&mut s, true, |_| panic!("returned stale planes"));
            }
            assert_eq!(c.take_error(), crate::INVALID_OPERATION);
        }
        assert!(!s.device_active());
        assert_eq!(s.stencil_at(2, 3), 0xa6);
        assert_eq!(s.stencil_at(2, 12), 0x55);
        assert_eq!(s.depth_at(2, 3), 0xbfffff as f32 / 16777215.);
        drop(s);
        let calls = take();
        assert_eq!(calls[0], Call::CreateSurface24(16, 16));
        if fail == 1 {
            assert_eq!(calls.len(), 1);
        } else {
            assert!(matches!(
                calls[1..3],
                [
                    Call::Write(_, f::COLOR, 1024),
                    Call::Write(_, f::DEPTH, 1024)
                ]
            ));
            assert!(matches!(calls.last(), Some(Call::ReleaseSurface(_))));
            if fail == 6 {
                assert!(
                    calls
                        .iter()
                        .any(|call| matches!(call, Call::Read(_, f::DEPTH)))
                );
            }
        }
    }
}

#[test]
fn bitmap_runs_stay_on_device_through_presentation() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.submit(&mut s, WindowPos([10., 4., 0.5, 1.]));
    // SAFETY: the two rows start four bytes apart. Each takes one byte.
    // The last two columns and the last run fall outside the surface.
    let bytes = [0b11101100u8, 0, 0, 0, 0b01100011];
    unsafe { c.bitmap(&mut s, [8, 2], [0.; 2], [1., 0.], bytes.as_ptr()) };
    assert_eq!(c.take_error(), 0);
    assert!(s.device_active());
    assert_eq!(frame::frame_stats().triangles, 6);
    assert!(s.present_device(7));
    let calls = take();
    assert!(
        matches!(
            calls.as_slice(),
            [
                Call::CreateSurface(16, 16),
                Call::Write(_, 0, 1024),
                Call::Write(_, 1, 1024),
                Call::Submit(_, _),
                Call::Present(_, 7)
            ]
        ),
        "{calls:?}"
    );
    drop(s);
    assert!(matches!(take()[..], [Call::ReleaseSurface(_)]));
}

#[test]
fn pixel_list_reuses_one_image_and_retires_it_after_the_final_submission() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.new_list(11, 0x1301);
    c.draw_pixels(&mut s, [8, 8], |x, y| [x as u8, y as u8, 0, 255]);
    c.end_list();
    c.submit(&mut s, WindowPos([16., 16., 0., 1.]));
    c.submit(&mut s, PixelZoom([-1., -1.]));
    c.submit(&mut s, Call(11));
    c.delete_lists(11, 1);
    let initial = take();
    let [
        Call::CreateTexture(8, 8, 1, false),
        Call::Upload(tex, 0, 64),
        Call::CreateSurface(16, 16),
        Call::Write(_, 0, 1024),
        Call::Write(_, 1, 1024),
    ] = initial[..]
    else {
        panic!("{initial:?}")
    };
    assert_eq!(frame::frame_stats().triangles, 4);
    assert_eq!(frame::frame_stats().textures, 1);
    assert!(s.present_device(9));
    let calls = take();
    let [
        Call::Submit(_, ref words),
        Call::ReleaseTexture(retired),
        Call::Present(_, 9),
    ] = calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(retired, tex);
    let cmds = commands(words);
    assert_eq!(cmds[0].0, f::STATE);
    assert_eq!(cmds[0].1[7], tex);
    assert_eq!(cmds[0].1[8], f::WRAP_EDGE | f::WRAP_EDGE << 2);
    assert_eq!(cmds[1].1.len(), 12 * f::VERTEX_WORDS);
    assert_eq!(c.take_error(), 0);
}

#[test]
fn failed_pixel_copy_read_cannot_submit_an_empty_replacement() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    triangle(&mut c, &mut s, 0., [0., 1., 0.]);
    FAIL_OFFSCREEN.store(4, Relaxed);
    c.submit(&mut s, CopyPixels([0, 0, 8, 8], 0x1800));
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    assert!(!s.device_active());
    assert_eq!(frame::frame_stats().textures, 0);
    assert!(matches!(take().last(), Some(Call::Read(_, f::COLOR))));
}

#[test]
fn pixel_snapshot_flushes_the_source_and_retires_after_the_overlapping_draw() {
    static SNAPSHOT: FrameApi = FrameApi {
        snapshot: |s, rect| {
            log(Call::Snapshot(s, rect));
            Ok(Some(901))
        },
        ..API
    };
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&SNAPSHOT);
    triangle(&mut c, &mut s, 0., [0., 1., 0.]);
    c.submit(&mut s, WindowPos([7., 8., 0., 1.]));
    c.submit(&mut s, PixelZoom([-1., -1.]));
    take();
    c.submit(&mut s, CopyPixels([2, 3, 6, 4], 0x1800));
    let calls = take();
    assert!(
        matches!(calls[..], [Call::Submit(a, _), Call::Snapshot(b, [2, 9, 6, 4])] if a == b),
        "{calls:?}"
    );
    assert!(frame::flush_device());
    let calls = take();
    let [Call::Submit(_, ref words), Call::ReleaseTexture(901)] = calls[..] else {
        panic!("{calls:?}")
    };
    let cmds = commands(words);
    assert_eq!(cmds[0].1[7], 901);
    let stride = f::VERTEX_WORDS;
    let v = cmds[1].1;
    assert_eq!(v[stride - 3], 1f32.to_bits());
    assert_eq!(v[3 * stride - 3], 0f32.to_bits());
    let stats = frame::frame_stats();
    assert_eq!((stats.snapshots, stats.reads, stats.textures), (1, 0, 0));
    assert_eq!(c.take_error(), 0);
}

#[test]
fn snapshot_failure_loses_the_surface_without_a_cpu_replay() {
    static BROKEN: FrameApi = FrameApi {
        snapshot: |s, rect| {
            log(Call::Snapshot(s, rect));
            Err(())
        },
        ..API
    };
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&BROKEN);
    triangle(&mut c, &mut s, 0., [0., 1., 0.]);
    take();
    c.submit(&mut s, CopyPixels([0, 0, 8, 8], 0x1800));
    assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    assert!(!s.device_active());
    assert!(matches!(
        take()[..],
        [Call::Submit(_, _), Call::Snapshot(_, [0, 8, 8, 8])]
    ));
    assert_eq!(frame::frame_stats().snapshots, 0);
}

#[test]
fn unavailable_snapshot_uses_the_captured_color_once() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    triangle(&mut c, &mut s, 0., [0., 1., 0.]);
    take();
    c.submit(&mut s, CopyPixels([0, 0, 8, 8], 0x1800));
    assert_eq!(c.take_error(), 0);
    assert!(matches!(
        take()[..],
        [
            Call::Submit(_, _),
            Call::Read(_, f::COLOR),
            Call::CreateTexture(8, 8, 1, false),
            Call::Upload(_, 0, 64),
        ]
    ));
    assert!(frame::flush_device());
    assert!(matches!(
        take()[..],
        [Call::Submit(_, _), Call::ReleaseTexture(_)]
    ));
}

#[test]
fn conditional_pixel_commands_preserve_the_queued_device_frame() {
    let _serial = begin();
    let (mut c, mut s) = target();
    s.enable_device(&API);
    c.begin_query(0x8914, 1);
    c.end_query(0x8914);
    c.submit(&mut s, Clear(0x4100));
    triangle(&mut c, &mut s, 0., [1., 0., 0.]);
    c.submit(&mut s, BeginConditionalRender(1, 0x8e13));
    c.submit(&mut s, Clear(0x4100));
    c.submit(&mut s, ClearBuffer(0x1800, 0, [1.; 4]));
    c.submit(&mut s, CopyPixels([0, 0, 4, 4], 0x1800));
    c.blit_framebuffer(&mut s, [0, 0, 4, 4], [4, 4, 8, 8], 0x4000, 0x2600);
    c.bind_buffer(0x88ec, 7);
    c.buffer_data(0x88ec, 1, 0x88e4, |b| b[0] = 255);
    let p = c.raster.vertex.p;
    // SAFETY: both offsets are checked against the one-byte unpack buffer.
    unsafe {
        c.bitmap(&mut s, [8, 1], [0.; 2], [1., 2.], core::ptr::null());
        assert_eq!(c.take_error(), 0);
        c.bitmap(&mut s, [8, 1], [0.; 2], [1., 2.], 1 as *const u8);
        assert_eq!(c.take_error(), crate::INVALID_OPERATION);
    }
    assert_eq!(c.raster.vertex.p, p);
    c.submit(&mut s, EndConditionalRender);
    assert_eq!(c.take_error(), 0);
    assert!(s.device_active());
    assert!(s.present_device(7));
    let calls = take();
    assert!(
        matches!(calls.as_slice(), [Call::CreateSurface(16, 16), Call::Submit(_, words), Call::Present(_, 7)] if commands(words).len() == 3),
        "{calls:?}"
    );
}
