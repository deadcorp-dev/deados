//! Linux lab for the Intel frame backend. Runs the kernel's Gen6 encoder
//! through i915 on a Sandy Bridge GPU and compares results with SoftGL's
//! CPU rasterizer. Needs a render node; nothing here runs in DeadOS.
//!
//!   cargo run --release -- raw        stream checks with exact results
//!   cargo run --release -- scenes DIR SoftGL CPU versus device, PNGs in DIR
//!   cargo run --release -- bench N    N frames of a heavy scene
//!   cargo run --release -- --direct present N   GPU presents, N timed
//!
//! With --direct first, i915 must be unbound: the kernel's own backend
//! (GGTT range, render ring, sequence numbers) drives the GPU instead.
#[path = "../../../kernel/src/graphics"]
mod graphics {
    pub mod frame;
    pub mod intel_frame;
    // Stand-ins for the kernel modules the frame code names.
    pub mod device {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Error {
            InvalidHandle,
            Access,
            InvalidParameter,
            Unsupported,
            NoMemory,
            Busy,
            Timeout,
            Lost,
        }
        pub type Result<T> = core::result::Result<T, Error>;
    }
    pub mod memory {
        pub trait Pool<B> {
            fn reserve(&mut self, pages: usize) -> Option<B>;
            fn release(&mut self, block: B);
        }
    }
}
mod device;
mod direct;
mod drm;
mod png;
mod scenes;

use deados_abi::graphics::frame as f;
use deados_softgl::FrameApi;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// i915 execbuffer, or the kernel backend on the bare GPU.
enum Device {
    Drm(device::Device),
    Direct(direct::Device),
}

macro_rules! forward {
    ($self:ident.$method:ident($($arg:expr),*)) => {
        match $self {
            Device::Drm(d) => d.$method($($arg),*),
            Device::Direct(d) => d.$method($($arg),*),
        }
    };
}

impl Device {
    fn create_surface(&mut self, w: u32, h: u32) -> Option<u32> {
        forward!(self.create_surface(w, h))
    }
    fn release_surface(&mut self, s: u32) {
        forward!(self.release_surface(s))
    }
    fn create_texture(&mut self, w: u32, h: u32, n: u32) -> Option<u32> {
        forward!(self.create_texture(w, h, n))
    }
    fn upload_texture(&mut self, t: u32, level: u32, pixels: &[[u8; 4]]) -> bool {
        forward!(self.upload_texture(t, level, pixels))
    }
    fn release_texture(&mut self, t: u32) {
        forward!(self.release_texture(t))
    }
    fn submit(&mut self, s: u32, words: &[u32]) -> bool {
        forward!(self.submit(s, words))
    }
    fn read(&mut self, s: u32, plane: u32, out: &mut [u8]) -> bool {
        forward!(self.read(s, plane, out))
    }
    fn write(&mut self, s: u32, plane: u32, data: &[u8]) -> bool {
        forward!(self.write(s, plane, data))
    }
    fn stats(&self) -> String {
        match self {
            Device::Drm(d) => format!("{:?}", d.stats),
            Device::Direct(d) => format!("{:?}", d.stats),
        }
    }
}

struct Shared(Option<Device>);
// The lab is single-threaded; the mapping pointers never leave it.
unsafe impl Send for Shared {}

static DEVICE: Mutex<Shared> = Mutex::new(Shared(None));
static DIRECT: AtomicBool = AtomicBool::new(false);

fn with<T>(f: impl FnOnce(&mut Device) -> T) -> T {
    let mut guard = DEVICE.lock().unwrap();
    f(guard.0.get_or_insert_with(|| {
        if DIRECT.load(Ordering::Relaxed) {
            Device::Direct(direct::Device::open())
        } else {
            Device::Drm(device::Device::open())
        }
    }))
}

pub static API: FrameApi = FrameApi {
    color_border: || false,
    color_product: || true,
    texture_pair: || true,
    tinted_pair: || true,
    sampler_pair: || true,
    mip_pair: || true,
    filtered_pair: || true,
    address_modes: || f::MIRROR_ONCE | f::PAIR_ADDRESS,
    create_surface: |w, h, kind| match kind {
        f::DepthFormat::Float32 => with(|d| d.create_surface(w, h)),
        f::DepthFormat::Unorm16 | f::DepthFormat::Unorm24Stencil8 => None,
    },
    release_surface: |s| with(|d| d.release_surface(s)),
    snapshot: |_, _| Ok(None),
    create_texture: |w, h, n, format| {
        if format != f::TextureFormat::Rgba8 {
            return None;
        }
        with(|d| d.create_texture(w, h, n))
    },
    upload_texture: |t, level, pixels| with(|d| d.upload_texture(t, level, pixels)),
    release_texture: |t| with(|d| d.release_texture(t)),
    submit: |s, words| with(|d| d.submit(s, words)),
    read: |s, plane, bytes| with(|d| d.read(s, plane, bytes)),
    write: |s, plane, bytes| with(|d| d.write(s, plane, bytes)),
    present: |_, _| deados_softgl::Present::Unsupported,
};

fn header(op: u32, words: usize) -> u32 {
    op | (words as u32) << 8
}

fn state(flags: u32, texture: u32, sampler: u32) -> Vec<u32> {
    fogged(flags, texture, sampler, 0)
}

/// STATE with word 13, the RGB8 fog color (red in the low byte).
fn fogged(flags: u32, texture: u32, sampler: u32, fog: u32) -> Vec<u32> {
    let mut w = vec![header(f::STATE, f::STATE_WORDS), flags, 0, 0, 0, 0, 0, 0];
    w.extend_from_slice(&[texture, sampler, 0, 0, 0, 0, fog, 0, 0, 0]);
    w.extend_from_slice(&[0; 4]);
    assert_eq!(w.len(), 1 + f::STATE_WORDS);
    w
}

fn vertex(x: f32, y: f32, z: f32, rgba: u32, s: f32, t: f32) -> [u32; 9] {
    [
        x.to_bits(),
        y.to_bits(),
        z.to_bits(),
        1f32.to_bits(),
        rgba,
        s.to_bits(),
        t.to_bits(),
        0,
        1f32.to_bits(),
    ]
}

fn raw() -> bool {
    let (w, h) = (64u32, 48u32);
    let s = with(|d| d.create_surface(w, h)).unwrap();
    let mut words = vec![header(f::CLEAR, 7), 3];
    words.extend([0.2f32, 0.4, 0.6, 1.0].map(f32::to_bits));
    let depth = 0.25f64.to_bits();
    words.extend([depth as u32, (depth >> 32) as u32]);
    assert!(with(|d| d.submit(s, &words)), "clear submit");
    let mut color = vec![0u8; (w * h * 4) as usize];
    let mut z = vec![0u8; (w * h * 4) as usize];
    with(|d| d.read(s, f::COLOR, &mut color));
    with(|d| d.read(s, f::DEPTH, &mut z));
    let bad_color = color
        .chunks(4)
        .filter(|p| p != &[153, 102, 51, 255])
        .count();
    let bad_depth = z
        .chunks(4)
        .filter(|p| f32::from_le_bytes([p[0], p[1], p[2], p[3]]) != 0.25)
        .count();
    println!(
        "clear: {bad_color} wrong colors, {bad_depth} wrong depths; first {:?}",
        &color[..4]
    );
    // Red triangle over the left half, depth test LESS at z = -0.8 (0.1).
    let mut words = state(
        15 << f::COLOR_MASK_SHIFT | f::DEPTH_TEST | f::DEPTH_WRITE | 1 << f::DEPTH_FUNC_SHIFT,
        0,
        0,
    );
    words.push(header(f::TRIANGLES, 27));
    for v in [
        vertex(-1., -1., -0.8, 0xff00_00ff, 0., 0.),
        vertex(0., -1., -0.8, 0xff00_00ff, 0., 0.),
        vertex(-1., 1., -0.8, 0xff00_00ff, 0., 0.),
    ] {
        words.extend(v);
    }
    assert!(with(|d| d.submit(s, &words)), "triangle submit");
    with(|d| d.read(s, f::COLOR, &mut color));
    with(|d| d.read(s, f::DEPTH, &mut z));
    let px = |x: u32, y: u32| &color[((y * w + x) * 4) as usize..][..4];
    let zd = |x: u32, y: u32| {
        let p = &z[((y * w + x) * 4) as usize..][..4];
        f32::from_le_bytes([p[0], p[1], p[2], p[3]])
    };
    println!(
        "triangle: inside {:?} z {} / outside {:?} z {}",
        px(4, 4),
        zd(4, 4),
        px(60, 40),
        zd(60, 40)
    );
    // Color is linear and depth Y-tiled: a wrong tile or bit-6 swizzle
    // moves the depth edge away from the color edge.
    let mut mismatched = 0;
    for y in 0..h {
        for x in 0..w {
            let red = px(x, y) == [0, 0, 255, 255];
            let near = (zd(x, y) - 0.1).abs() < 1e-6;
            mismatched += usize::from(red != near);
        }
    }
    println!("triangle: {mismatched} pixels where depth disagrees with color");
    let ok = bad_color == 0
        && bad_depth == 0
        && mismatched == 0
        && px(4, 4) == [0, 0, 255, 255]
        && (zd(4, 4) - 0.1).abs() < 1e-6
        && px(60, 40) == [153, 102, 51, 255]
        && zd(60, 40) == 0.25;
    with(|d| d.release_surface(s));
    ok
}

/// Two triangles with a different color at each corner, then one
/// textured triangle on top: many distinct pixels, written by the engine.
fn gradient(s: u32, w: u32, h: u32, texture: u32) -> bool {
    let mut words = vec![header(f::CLEAR, 7), 3];
    words.extend([0.1f32, 0.2, 0.3, 1.0].map(f32::to_bits));
    let depth = 1f64.to_bits();
    words.extend([depth as u32, (depth >> 32) as u32]);
    words.extend(state(15 << f::COLOR_MASK_SHIFT, 0, 0));
    let [a, b, c, d] = [0xff00_00ffu32, 0xff00_ff00, 0xffff_0000, 0xffff_ffff];
    words.push(header(f::TRIANGLES, 54));
    for v in [
        vertex(-1., -1., 0., a, 0., 0.),
        vertex(1., -1., 0., b, 0., 0.),
        vertex(-1., 1., 0., c, 0., 0.),
        vertex(1., -1., 0., b, 0., 0.),
        vertex(1., 1., 0., d, 0., 0.),
        vertex(-1., 1., 0., c, 0., 0.),
    ] {
        words.extend(v);
    }
    words.extend(state(
        15 << f::COLOR_MASK_SHIFT | f::COMBINE_MODULATE << f::COMBINE_SHIFT,
        texture,
        f::MIN_LINEAR | f::MAG_LINEAR,
    ));
    words.push(header(f::TRIANGLES, 27));
    for v in [
        vertex(-0.5, -0.5, 0., 0xffff_ffff, 0., 0.),
        vertex(0.9, -0.3, 0., 0xffff_ffff, 3., 0.),
        vertex(-0.2, 0.8, 0., 0xffff_ffff, 0., 3.),
    ] {
        words.extend(v);
    }
    with(|d| d.submit(s, &words)) && w > 0 && h > 0
}

/// Clear a surface to black, then cover it with two triangles: texture
/// coordinates 0..1 across it and `r` (the fog factor) at every vertex.
fn cover(s: u32, state: Vec<u32>, rgba: u32, r: f32) -> bool {
    let mut words = vec![header(f::CLEAR, 7), 3];
    words.extend([0f32, 0., 0., 1.].map(f32::to_bits));
    let depth = 1f64.to_bits();
    words.extend([depth as u32, (depth >> 32) as u32]);
    words.extend(state);
    words.push(header(f::TRIANGLES, 54));
    let corner = |x: f32, y: f32| {
        let mut v = vertex(x, y, 0., rgba, (x + 1.) / 2., (y + 1.) / 2.);
        v[7] = r.to_bits();
        v
    };
    for (x, y) in [
        (-1., -1.),
        (1., -1.),
        (-1., 1.),
        (1., -1.),
        (1., 1.),
        (-1., 1.),
    ] {
        words.extend(corner(x, y));
    }
    with(|d| d.submit(s, &words))
}

fn close(a: &[u8], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 1)
}

/// One level of the patterned texture: every texel differs, and the
/// level shows in blue.
fn level_texels(w: u32, h: u32, level: u32) -> Vec<[u8; 4]> {
    let (lw, lh) = ((w >> level).max(1), (h >> level).max(1));
    (0..lw * lh)
        .map(|i| {
            [
                (i % lw * 24 + 8) as u8,
                (i / lw * 24 + 8) as u8,
                (level * 50 + 20) as u8,
                255,
            ]
        })
        .collect()
}

/// Compare a BGRA surface with texels (RGBA), scaled up by `zoom`. The
/// image may come out either way up; report which.
fn matches(plane: &[u8], w: u32, h: u32, texels: &[[u8; 4]], tw: u32, zoom: u32) -> &'static str {
    let at = |x: u32, y: u32| {
        let t = texels[((y / zoom) * tw + x / zoom) as usize];
        [t[2], t[1], t[0], t[3]]
    };
    let mut up = 0;
    let mut down = 0;
    for y in 0..h {
        for x in 0..w {
            let p = &plane[((y * w + x) * 4) as usize..][..4];
            up += usize::from(p != at(x, y));
            down += usize::from(p != at(x, h - 1 - y));
        }
    }
    if up == 0 {
        "exact"
    } else if down == 0 {
        "exact, flipped"
    } else {
        println!(
            "    {up} / {down} pixels differ; first row {:?}",
            &plane[..(w * 4).min(32) as usize]
        );
        "WRONG"
    }
}

/// What Direct3D 9 adds on frames: fog, non-square mipmapped textures,
/// mip selection and LOD bias. Every expectation is exact or within one
/// unit of rounding.
fn d3d9() -> bool {
    let mut ok = true;
    let (w, h) = (16u32, 8u32);
    let s = with(|d| d.create_surface(w, h)).unwrap();
    let mut plane = vec![0u8; (w * h * 4) as usize];
    let mask = 15 << f::COLOR_MASK_SHIFT;
    // Untextured: red, factor 0.5 toward blue fog.
    let st = fogged(mask | f::FOG, 0, 0, 0x00ff_0000);
    assert!(cover(s, st, 0xff00_00ff, 0.5));
    with(|d| d.read(s, f::COLOR, &mut plane));
    let pass = plane.chunks(4).all(|p| close(p, [128, 0, 128, 255]));
    println!(
        "fog, color: first pixel {:?}, want ~[128, 0, 128, 255]: {}",
        &plane[..4],
        if pass { "ok" } else { "FAILED" }
    );
    ok &= pass;
    // Factor 1 keeps the color, 0 gives the fog color.
    for (r, want) in [(1f32, [0u8, 0, 255, 255]), (0., [255, 0, 0, 255])] {
        let st = fogged(mask | f::FOG, 0, 0, 0x00ff_0000);
        assert!(cover(s, st, 0xff00_00ff, r));
        with(|d| d.read(s, f::COLOR, &mut plane));
        let pass = plane.chunks(4).all(|p| close(p, want));
        println!(
            "fog, factor {r}: first pixel {:?}, want {want:?}: {}",
            &plane[..4],
            if pass { "ok" } else { "FAILED" }
        );
        ok &= pass;
    }
    // Textured: white texture modulating green, factor 0.25 toward red.
    let white = with(|d| d.create_texture(4, 4, 1)).unwrap();
    assert!(with(|d| d.upload_texture(white, 0, &[[255; 4]; 16])));
    let st = fogged(
        mask | f::FOG | f::COMBINE_MODULATE << f::COMBINE_SHIFT,
        white,
        0,
        0x0000_00ff,
    );
    assert!(cover(s, st, 0xff00_ff00, 0.25));
    with(|d| d.read(s, f::COLOR, &mut plane));
    let pass = plane.chunks(4).all(|p| close(p, [0, 64, 191, 255]));
    println!(
        "fog, modulate: first pixel {:?}, want ~[0, 64, 191, 255]: {}",
        &plane[..4],
        if pass { "ok" } else { "FAILED" }
    );
    ok &= pass;
    // The same textured draw without fog.
    let st = state(mask | f::COMBINE_MODULATE << f::COMBINE_SHIFT, white, 0);
    assert!(cover(s, st, 0xff00_ff00, 0.25));
    with(|d| d.read(s, f::COLOR, &mut plane));
    let pass = plane.chunks(4).all(|p| close(p, [0, 255, 0, 255]));
    println!(
        "modulate, no fog: first pixel {:?}: {}",
        &plane[..4],
        if pass { "ok" } else { "FAILED" }
    );
    ok &= pass;
    // Fragment RGB with texel alpha times fragment alpha, as specialized
    // shader masks use it.
    let tinted = with(|d| d.create_texture(4, 4, 1)).unwrap();
    let texels = [[200, 100, 50, 128]; 16];
    assert!(with(|d| d.upload_texture(tinted, 0, &texels)));
    let st = state(
        mask | f::COMBINE_MODULATE_ALPHA << f::COMBINE_SHIFT,
        tinted,
        0,
    );
    assert!(cover(s, st, 0x80c0_8040, 0.));
    with(|d| d.read(s, f::COLOR, &mut plane));
    let pass = plane.chunks(4).all(|p| close(p, [0xc0, 0x80, 0x40, 64]));
    println!(
        "modulate alpha: first pixel {:?}, want ~[192, 128, 64, 64]: {}",
        &plane[..4],
        if pass { "ok" } else { "FAILED" }
    );
    ok &= pass;
    with(|d| {
        d.release_texture(tinted);
        d.release_texture(white);
        d.release_surface(s);
    });
    // Non-square textures with full mip chains, drawn 1:1 at level 0,
    // at half size (level 1), and 1:1 with a +1 LOD bias (level 1, 2x).
    for (tw, th) in [(16u32, 8u32), (8, 16), (64, 4), (32, 32), (12, 6)] {
        let levels = 32 - tw.max(th).leading_zeros();
        let t = with(|d| d.create_texture(tw, th, levels)).unwrap();
        for l in 0..levels {
            assert!(with(|d| d.upload_texture(t, l, &level_texels(tw, th, l))));
        }
        let replace = mask | f::COMBINE_REPLACE << f::COMBINE_SHIFT;
        let nearest = f::MIP_NEAREST << f::MIP_SHIFT;
        let bias = |sixteenths: i32| ((sixteenths as i8 as u8) as u32) << f::LOD_BIAS_SHIFT;
        for (label, sw, sh, sampler, level, zoom) in [
            ("level 0", tw, th, nearest, 0, 1),
            ("half size", (tw / 2).max(1), (th / 2).max(1), nearest, 1, 1),
            ("bias +1", tw, th, nearest | bias(16), 1, 2),
            // Factor 1 keeps the texel: the coordinates must survive fog.
            ("fog factor 1", tw, th, nearest | 1 << 31, 0, 1),
        ] {
            let s = with(|d| d.create_surface(sw, sh)).unwrap();
            let st = if sampler >> 31 != 0 {
                fogged(replace | f::FOG, t, sampler & !(1 << 31), 0x00ff_00ff)
            } else {
                state(replace, t, sampler)
            };
            assert!(cover(
                s,
                st,
                0xffff_ffff,
                if sampler >> 31 != 0 { 1. } else { 0. }
            ));
            let mut plane = vec![0u8; (sw * sh * 4) as usize];
            with(|d| d.read(s, f::COLOR, &mut plane));
            let texels = level_texels(tw, th, level);
            let result = matches(&plane, sw, sh, &texels, (tw >> level).max(1), zoom);
            println!("texture {tw}x{th} ({levels} levels), {label}: {result}");
            ok &= result != "WRONG";
            with(|d| d.release_surface(s));
        }
        with(|d| d.release_texture(t));
    }
    ok & paired_samplers()
}

/// Bind one mip chain twice. The first coordinates span the surface,
/// the second stay at (-1.875, 1). Mirrored repeat samples the left
/// texel there, while mirror-once reaches the right edge.
fn paired_state(t: u32, first: u32, second: u32, once: bool) -> Vec<u32> {
    use deados_softgl::frames::FrameSampler;

    let sampler = |word| FrameSampler::new(word, || [0.; 4], API.color_border).unwrap();
    let other = sampler(second)
        .limit_coords([once, false], API.address_modes)
        .unwrap();
    let mut state = [0; f::MAX_STATE_WORDS];
    state[0] = 15 << f::COLOR_MASK_SHIFT | f::COMBINE_TEXTURE_ADD << f::COMBINE_SHIFT;
    state[7] = t;
    state[f::SECOND_TEXTURE] = t;
    sampler(first).pair(other, &API).unwrap().write(&mut state);
    let len = f::state_words(state[0], state[f::PAIR_LIMITS]);
    let mut words = vec![header(f::STATE, len)];
    words.extend_from_slice(&state[..len]);
    words
}

const BASE: u32 = f::WRAP_EDGE | f::WRAP_EDGE << 2;
const MIRROR: u32 = f::WRAP_MIRROR | f::WRAP_EDGE << 2;
const COARSE: u32 = BASE | f::MIP_NEAREST << f::MIP_SHIFT | 16 << f::LOD_MIN_SHIFT;
const HALF: u32 =
    MIRROR | f::MIP_LINEAR << f::MIP_SHIFT | 8 << f::LOD_MIN_SHIFT | 9 << f::LOD_MAX_SHIFT;

fn paired_samplers() -> bool {
    let Some(s) = with(|d| d.create_surface(16, 8)) else {
        return false;
    };
    let Some(t) = with(|d| d.create_texture(2, 1, 2)) else {
        with(|d| d.release_surface(s));
        return false;
    };
    let mut ok = with(|d| {
        d.upload_texture(t, 0, &[[32, 0, 0, 255], [0, 64, 0, 255]])
            && d.upload_texture(t, 1, &[[0, 0, 96, 255]])
    });
    if ok {
        let red = [96, 0, 32, 255];
        let green = [96, 64, 0, 255];
        let mut plane = [0; 16 * 8 * 4];
        for (label, first, second, once, left, right) in [
            ("mirror once", COARSE, MIRROR, true, green, green),
            ("mirror repeat", COARSE, MIRROR, false, red, red),
            ("swap levels", BASE, COARSE, false, red, green),
            (
                "half LOD",
                BASE,
                HALF,
                true,
                [48, 32, 32, 255],
                [48, 96, 0, 255],
            ),
        ] {
            let state = paired_state(t, first, second, once);
            let pass = cover(s, state, 0xffff_ffff, -1.875)
                && with(|d| d.read(s, f::COLOR, &mut plane))
                && plane
                    .chunks_exact(4)
                    .enumerate()
                    .all(|(i, pixel)| pixel == if i % 16 < 8 { left } else { right });
            println!(
                "sampler pair {label}: {}",
                if pass { "ok" } else { "FAILED" }
            );
            ok &= pass;
        }
    }
    with(|d| {
        d.release_texture(t);
        d.release_surface(s);
    });
    ok
}

#[test]
fn paired_lab_stream_retains_both_samplers() {
    use graphics::frame::{Command, Decoder};
    for (first, second, once) in [
        (COARSE, MIRROR, true),
        (COARSE, MIRROR, false),
        (BASE, COARSE, false),
        (BASE, HALF, true),
    ] {
        let words = paired_state(1, first, second, once);
        let mut commands = Decoder::new(&words, 16, 8);
        let Some(Ok(Command::State(s))) = commands.next() else {
            panic!("invalid pair")
        };
        assert!(commands.next().is_none());
        assert!(graphics::intel_frame::gfx6::supports_sampling(&s));
        assert_eq!((s.sampler, s.second_sampler), (first, second));
        assert_eq!(s.flags & f::SECOND_LIMIT_S != 0, once);
    }
}

/// Present engine-rendered frames into a stand-in scanout and compare
/// every byte, inside and outside the client, and the private copy.
fn present(count: u32) -> bool {
    const FILL: u8 = 0x5a;
    let mut guard = DEVICE.lock().unwrap();
    let device = guard
        .0
        .get_or_insert_with(|| Device::Direct(direct::Device::open()));
    let Device::Direct(d) = device else {
        panic!("present needs --direct");
    };
    let mut scanout = d.scanout(1366, 768);
    scanout.bytes_mut().fill(FILL);
    let pitch = scanout.pitch as usize;
    let checker: Vec<[u8; 4]> = (0..64 * 64)
        .map(|i| {
            let (x, y) = (i % 64, i / 64);
            let v = if (x / 8 + y / 8) % 2 == 0 { 255 } else { 40 };
            [v, (x * 4) as u8, (y * 4) as u8, 255]
        })
        .collect();
    let texture = d.create_texture(64, 64, 1).unwrap();
    assert!(d.upload_texture(texture, 0, &checker));
    drop(guard);
    let mut ok = true;
    for (w, h, x, y) in [
        (640u32, 480u32, 13u32, 7u32),
        (333, 251, 1, 1),
        (64, 48, 1302, 720),
        (1366, 768, 0, 0),
    ] {
        let s = with(|d| d.create_surface(w, h)).unwrap();
        assert!(gradient(s, w, h, texture), "gradient submit");
        let mut guard = DEVICE.lock().unwrap();
        let Some(Device::Direct(d)) = guard.0.as_mut() else {
            unreachable!()
        };
        // No wait between the draws and the present.
        assert!(d.present(s, &scanout, x, y), "present");
        let (pw, ph, copy) = d.presented().expect("presented");
        let mut plane = vec![0u8; (w * h * 4) as usize];
        assert!(d.read(s, f::COLOR, &mut plane));
        let row = (w * 4) as usize;
        let mut client = 0;
        for r in 0..h as usize {
            let at = (y as usize + r) * pitch + x as usize * 4;
            let got = &scanout.bytes()[at..at + row];
            let want = &plane[r * row..(r + 1) * row];
            client += got
                .chunks(4)
                .zip(want.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
        }
        let shadow = copy
            .chunks(4)
            .zip(plane.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        // Everything else keeps the fill, then the client is refilled.
        let mut outside = 0;
        for (i, &byte) in scanout.bytes()[..pitch * 768].iter().enumerate() {
            let (py, px) = (i / pitch, (i % pitch) / 4);
            let inside = (y as usize..(y + h) as usize).contains(&py)
                && (x as usize..(x + w) as usize).contains(&px);
            outside += usize::from(!inside && byte != FILL);
        }
        let distinct = {
            let mut v: Vec<&[u8]> = plane.chunks(4).collect();
            v.sort();
            v.dedup();
            v.len()
        };
        let pass = client == 0 && shadow == 0 && outside == 0 && (pw, ph) == (w, h);
        println!(
            "present {w}x{h} at {x},{y}: {client} client and {shadow} copy pixels differ, \
             {outside} bytes outside changed, {distinct} distinct colors: {}",
            if pass { "ok" } else { "FAILED" }
        );
        ok &= pass;
        scanout.bytes_mut().fill(FILL);
        d.release_surface(s);
    }
    // Timed: full-panel frames without and with their presents, and
    // the read-back a present replaces. Nothing waits inside a loop
    // except for a free batch.
    let (w, h) = (1366, 768);
    let s = with(|d| d.create_surface(w, h)).unwrap();
    let mut plane = vec![0u8; (w * h * 4) as usize];
    for mode in ["draw only", "draw + present", "draw + read"] {
        let start = std::time::Instant::now();
        for _ in 0..count {
            assert!(gradient(s, w, h, texture));
            let mut guard = DEVICE.lock().unwrap();
            let Some(Device::Direct(d)) = guard.0.as_mut() else {
                unreachable!()
            };
            match mode {
                "draw + present" => assert!(d.present(s, &scanout, 0, 0)),
                "draw + read" => assert!(d.read(s, f::COLOR, &mut plane)),
                _ => {}
            }
        }
        let mut guard = DEVICE.lock().unwrap();
        let Some(Device::Direct(d)) = guard.0.as_mut() else {
            unreachable!()
        };
        assert!(d.read(s, f::COLOR, &mut plane));
        let total = start.elapsed();
        println!(
            "{count} frames of {w}x{h}, {mode}: {:.2} ms each",
            total.as_secs_f64() * 1000. / f64::from(count.max(1))
        );
    }
    with(|d| {
        d.release_surface(s);
        d.release_texture(texture);
    });
    ok
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--direct") {
        DIRECT.store(true, Ordering::Relaxed);
        args.remove(1);
    }
    let ok = match args.get(1).map(String::as_str) {
        Some("raw") => raw(),
        Some("d3d9") => d3d9(),
        Some("scenes") => scenes::run(args.get(2).map_or("/tmp/intel-frame", String::as_str)),
        Some("bench") => scenes::bench(args.get(2).and_then(|n| n.parse().ok()).unwrap_or(100)),
        Some("present") => present(args.get(2).and_then(|n| n.parse().ok()).unwrap_or(100)),
        _ => {
            eprintln!("usage: intel-frame raw | d3d9 | scenes DIR | bench N | present N");
            false
        }
    };
    let stats = with(|d| d.stats());
    println!("{stats}");
    let mut guard = DEVICE.lock().unwrap();
    if let Some(Device::Direct(d)) = guard.0.as_mut() {
        d.close();
    }
    std::process::exit(if ok { 0 } else { 1 });
}
