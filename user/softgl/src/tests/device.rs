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
    ReleaseSurface(u32),
    CreateTexture(u32, u32, u32),
    Upload(u32, u32, usize),
    ReleaseTexture(u32),
    Submit(u32, Vec<u32>),
    Read(u32, u32),
    Write(u32, u32, usize),
    Present(u32, u32),
}

static SERIAL: Mutex<()> = Mutex::new(());
static LOG: Mutex<Vec<Call>> = Mutex::new(Vec::new());
static NEXT: AtomicU32 = AtomicU32::new(1);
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
    create_surface: |w, h| {
        log(Call::CreateSurface(w, h));
        next()
    },
    release_surface: |s| log(Call::ReleaseSurface(s)),
    create_texture: |w, h, n| {
        log(Call::CreateTexture(w, h, n));
        next()
    },
    upload_texture: |t, level, pixels| {
        log(Call::Upload(t, level, pixels.len()));
        true
    },
    release_texture: |t| log(Call::ReleaseTexture(t)),
    submit: |s, words| {
        log(Call::Submit(s, words.to_vec()));
        !FAIL.load(Relaxed)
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
        true
    },
    write: |s, plane, bytes| {
        log(Call::Write(s, plane, bytes.len()));
        true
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
            Call::CreateTexture(2, 2, 1),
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
    let [Call::CreateTexture(2, 2, 1), Call::Upload(fresh, 0, 4)] = calls[..] else {
        panic!("{calls:?}");
    };
    assert!(crate::flush_device());
    take();
    c.delete_texture(7);
    assert_eq!(take(), [Call::ReleaseTexture(fresh)]);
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
    let triangles: usize = commands(words)
        .iter()
        .filter(|(op, _)| *op == f::TRIANGLES)
        .map(|(_, payload)| payload.len() / 27)
        .sum();
    assert_eq!(triangles, 3);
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
    let p = &mut c.programs;
    let id = p.create(None).unwrap();
    for (t, src) in [(0x8b31, SPRITE_VERTEX), (0x8b30, SPRITE_FRAGMENT)] {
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

/// The STATE and TRIANGLES payloads of the only submitted stream.
fn submitted() -> (Vec<u32>, Vec<u32>) {
    assert!(crate::flush_device());
    let calls = take();
    let Some(Call::Submit(_, words)) = calls.iter().find(|c| matches!(c, Call::Submit(..))) else {
        panic!("{calls:?}");
    };
    let parts = commands(words);
    let state = parts.iter().rev().find(|p| p.0 == f::STATE).unwrap();
    let tris = parts.iter().rev().find(|p| p.0 == f::TRIANGLES).unwrap();
    (state.1.to_vec(), tris.1.to_vec())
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
    let (state, tris) = submitted();
    assert_eq!(state[0], base | f::COMBINE_MODULATE << f::COMBINE_SHIFT);
    assert_eq!(state[2], (1f32 / 256.).to_bits());
    assert_ne!(state[7], 0);
    let rgba = u32::from_le_bytes([128, 255, 64, 191]);
    let strq = |s: f32, t: f32| [s, t, 0., 1.].map(f32::to_bits);
    for (v, st) in tris
        .chunks_exact(f::VERTEX_WORDS)
        .zip([[0., 0.], [1., 0.], [0., 1.]])
    {
        assert_eq!(v[4], rgba);
        assert_eq!(v[5..], strq(st[0], st[1]));
    }
    // The mask keeps tint RGB and multiplies texel alpha.
    sprite(&mut c, &mut s, tint, [1., 0.]);
    let (state, _) = submitted();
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
