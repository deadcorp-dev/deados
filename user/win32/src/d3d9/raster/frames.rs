//! Retained device frames for the back buffer. Draws and clears that the
//! frame stream can express go to the device, which then holds newer
//! color, and newer depth when tested, than the CPU images. Every CPU
//! access to an image first calls Image::sync to bring its plane back.
use super::super::depth::{maximum, quantize};
use super::super::device::Device;
use super::super::resource::{Image, Level, Resource};
use super::super::{FMT_A8R8G8B8, FMT_D16, FMT_D24S8, FMT_D24X8, FMT_X8R8G8B8};
use super::{Pixel, Stage, Vertex};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use deados_abi::graphics::frame as f;
use deados_softgl::frames::{self, StateWords, TRIANGLE};
use deados_softgl::{FrameApi, Present};

/// Presents to stay on the CPU after a demotion, doubled each time.
const MAX_PENALTY: u32 = 256;
/// Triangles per recorded group.
const BATCH: usize = 256;

/// 0 unknown, 1 available, 2 unavailable.
static AVAILABLE: AtomicU8 = AtomicU8::new(0);
/// After any failed transfer the CPU keeps every image.
static LOST: AtomicBool = AtomicBool::new(false);

fn transport() -> Option<&'static FrameApi> {
    #[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
    {
        let state = match AVAILABLE.load(Relaxed) {
            0 => {
                let state = if crate::graphics_api::frame::available() {
                    1
                } else {
                    2
                };
                AVAILABLE.store(state, Relaxed);
                state
            }
            state => state,
        };
        if state == 1 {
            let api = &crate::graphics_api::frame::API;
            frames::install(api);
            return Some(api);
        }
    }
    None
}

fn api() -> Option<&'static FrameApi> {
    transport().filter(|_| !LOST.load(Relaxed))
}

fn lose() {
    LOST.store(true, Relaxed);
    frames::count(|s| s.failed = true);
}

/// The back buffer's device surface. Image::device names it on each
/// image whose newest contents it holds.
#[derive(Default)]
pub(in crate::d3d9) struct Mirror {
    handle: u32,
    /// The platform cannot present the device color itself.
    indirect: bool,
    backoff: u32,
    penalty: u32,
    /// An occlusion query was used; only the CPU counts samples.
    pub(in crate::d3d9) counted: bool,
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.release();
    }
}

impl Mirror {
    /// Whether this device ever created device planes.
    pub(in crate::d3d9) fn used(&self) -> bool {
        self.handle != 0 || self.penalty != 0
    }

    /// Drop the device planes. The caller discards or replaces every
    /// image that named them.
    pub(in crate::d3d9) fn release(&mut self) {
        if self.handle != 0 {
            frames::discard(self.handle);
            if let Some(api) = transport() {
                (api.release_surface)(self.handle);
            }
            self.handle = 0;
        }
    }
}

fn color_target(format: u32) -> bool {
    matches!(format, FMT_A8R8G8B8 | FMT_X8R8G8B8)
}

fn depth_target(format: u32) -> bool {
    matches!(format, FMT_D16 | FMT_D24S8 | FMT_D24X8)
}

fn plain(v: &mut [u32]) -> &mut [u8] {
    // SAFETY: u32 has no padding and any byte pattern is a valid u32.
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), v.len() * 4) }
}

/// Bring back the plane the device holds for `image`.
pub(in crate::d3d9) fn read(image: &mut Image) {
    let handle = core::mem::take(&mut image.device);
    let Some(api) = transport().filter(|_| handle != 0) else {
        return;
    };
    let ok = deados_softgl::flush_device()
        && if depth_target(image.format) {
            read_depth(api, handle, image)
        } else {
            (api.read)(handle, f::COLOR, plain(&mut image.pixels)) && {
                let force = Image::fill(image.format);
                image.pixels.iter_mut().for_each(|p| *p |= force);
                true
            }
        };
    if ok {
        frames::count(|s| s.reads += 1);
    } else {
        lose();
    }
}

fn read_depth(api: &FrameApi, handle: u32, image: &mut Image) -> bool {
    let mut z = Vec::new();
    if z.try_reserve_exact(image.pixels.len()).is_err() {
        return false;
    }
    z.resize(image.pixels.len(), 0u32);
    if !(api.read)(handle, f::DEPTH, plain(&mut z)) {
        return false;
    }
    // Stencil stays on the CPU: device draws never test or write it.
    let max = maximum(image.format);
    for (word, z) in image.pixels.iter_mut().zip(&z) {
        *word = (*word & !max) | quantize(f32::from_bits(*z), max);
    }
    true
}

fn write_depth(api: &FrameApi, handle: u32, image: &Image) -> bool {
    let mut z = Vec::new();
    if z.try_reserve_exact(image.pixels.len()).is_err() {
        return false;
    }
    let max = maximum(image.format);
    z.extend(
        image
            .pixels
            .iter()
            .map(|w| ((w & max) as f32 / max as f32).to_bits()),
    );
    (api.write)(handle, f::DEPTH, plain(&mut z))
}

/// Whether the device may take work for the back buffer now.
unsafe fn target(d: &Device) -> Option<&'static FrameApi> {
    let image = &d.image;
    let side = 1..=f::MAX_SIDE;
    let back = unsafe { Level::image(d.target) } == (&raw const d.image).cast_mut();
    (back
        && !d.frames.counted
        && !image.locked
        && color_target(image.format)
        && side.contains(&image.width)
        && side.contains(&image.height)
        && (d.frames.backoff == 0 || image.device != 0))
        .then(api)
        .flatten()
}

/// The bound depth image when the device can hold it for this target.
unsafe fn depth_image(d: &Device) -> Option<*mut Image> {
    if d.depth.is_null() {
        return None;
    }
    let z = unsafe { Level::image(d.depth) };
    let image = unsafe { &*z };
    (depth_target(image.format)
        && !image.locked
        && image.width == d.image.width
        && image.height == d.image.height)
        .then_some(z)
}

/// Make the device hold the newest color, and the newest depth of `z`.
/// `upload` false skips planes the caller replaces entirely.
unsafe fn promote(
    d: &mut Device,
    api: &FrameApi,
    z: Option<*mut Image>,
    upload: [bool; 2],
) -> bool {
    if d.frames.handle == 0 {
        match (api.create_surface)(d.image.width, d.image.height) {
            Some(handle) if handle != 0 => d.frames.handle = handle,
            _ => {
                lose();
                return false;
            }
        }
    }
    let handle = d.frames.handle;
    if d.image.device == 0 {
        if upload[0] && !(api.write)(handle, f::COLOR, plain(&mut d.image.pixels)) {
            lose();
            return false;
        }
        d.image.device = handle;
        frames::count(|s| s.promotions += 1);
    }
    if let Some(z) = z {
        let z = unsafe { &mut *z };
        if z.device == 0 {
            if upload[1] && !write_depth(api, handle, z) {
                lose();
                return false;
            }
            z.device = handle;
        }
    }
    true
}

/// Return the back buffer and its depth to the CPU before work the
/// device cannot take, and stay on the CPU for a while.
pub(super) unsafe fn demote(d: &mut Device) {
    if d.image.device != 0 {
        let m = &mut d.frames;
        m.penalty = (m.penalty * 2).clamp(1, MAX_PENALTY);
        m.backoff = m.penalty;
        frames::count(|s| s.demotions += 1);
    }
    d.image.sync();
    if !d.depth.is_null() {
        unsafe { (*Level::image(d.depth)).sync() };
    }
}

/// Whether a stage-zero result multiplies the texel and the diffuse
/// color: SELECTARG and MODULATE of DIFFUSE, CURRENT (diffuse in stage
/// zero) and TEXTURE without modifiers.
fn factors(s: &Stage) -> Option<(bool, bool)> {
    let arg = |a: u32| match a {
        0 | 1 => Some((false, true)),
        2 => Some((true, false)),
        _ => None,
    };
    match s.op {
        2 => arg(s.a1),
        3 => arg(s.a2),
        4 => {
            let (t1, d1) = arg(s.a1)?;
            let (t2, d2) = arg(s.a2)?;
            ((t1 != t2) && (d1 != d2)).then_some((true, true))
        }
        _ => None,
    }
}

/// The frame combine whose color and alpha equal the stage results,
/// given factors known to be one: white diffuse color, opaque diffuse
/// alpha and opaque texels.
fn combine(rgb: (bool, bool), alpha: (bool, bool), white: bool, opaque: [bool; 2]) -> Option<u32> {
    let reduce = |rgb: (bool, bool), alpha: (bool, bool)| {
        (
            (rgb.0, rgb.1 && !white),
            (alpha.0 && !opaque[1], alpha.1 && !opaque[0]),
        )
    };
    let want = reduce(rgb, alpha);
    let (t, d, both) = ((true, false), (false, true), (true, true));
    [
        (f::COMBINE_MODULATE, both, both),
        (f::COMBINE_REPLACE, t, t),
        (f::COMBINE_REPLACE_RGB, t, d),
        (f::COMBINE_REPLACE_ALPHA, d, t),
        (f::COMBINE_COLOR, d, d),
    ]
    .into_iter()
    .find(|&(_, r, a)| reduce(r, a) == want)
    .map(|(mode, _, _)| mode)
}

fn scissor(words: &mut StateWords, area: [i32; 4], size: [u32; 2]) -> u32 {
    if area == [0, 0, size[0] as i32, size[1] as i32] {
        return 0;
    }
    let [l, t, r, b] = area.map(|v| v as u32);
    words[3] = l | t << 16;
    words[4] = r | b << 16;
    f::SCISSOR
}

/// How clip or pretransformed positions reach device clip space.
pub(super) struct Plan {
    state: StateWords,
    depth: Option<*mut Image>,
    pretransformed: bool,
    scale: [f32; 2],
    /// Clip x, y and z as a·w + b·(x, y, z).
    a: [f32; 3],
    b: [f32; 3],
    cull: u32,
    flat: bool,
    /// Texel and diffuse factors of the color and alpha stages.
    stages: [(bool, bool); 2],
    /// The sampled texture, its sampler word and levels.
    texture: Option<(*mut Resource, u32, u32)>,
    /// Every texel is opaque.
    opaque: bool,
    /// Linear vertex fog: texture R carries each vertex's factor.
    fog: bool,
}

/// The device plan for a draw, or None for the CPU.
pub(super) unsafe fn plan(
    d: &Device,
    pixel: &Pixel,
    pretransformed: bool,
    kind: u32,
    clip: [i32; 4],
    bound: Option<*mut Resource>,
) -> Option<Plan> {
    let r = &d.state.render;
    unsafe { target(d) }?;
    let tested = r[7] != 0 && !d.depth.is_null();
    let stages = [factors(&pixel.color)?, factors(&pixel.alpha)?];
    let texture = if stages.iter().any(|s| s.0) {
        let resource = bound.filter(|r| !r.is_null())?;
        let res = unsafe { &*resource };
        // D3DTTFF_COUNT2 transforms reach the vertices; others stay on the CPU.
        if pixel.reads[0].is_none() || res.lod != 0 || !matches!(d.state.stage[0][24], 0 | 2) {
            return None;
        }
        let (word, levels) = pixel.samplers[0].device(res.last())?;
        Some((resource, word, levels))
    } else {
        None
    };
    if !(4..=6).contains(&kind)
        || !d.vertex_shader.is_null()
        || !pixel.shader.is_null()
        || pixel.reads[1].is_some()
        || pixel.encode
        || r[52] != 0
        || r[7] > 1
        || (tested && (!(1..=8).contains(&r[23]) || r[175] != 0 || r[195] != 0))
    {
        return None;
    }
    let depth = if tested {
        Some(unsafe { depth_image(d) }?)
    } else {
        None
    };
    let size = [d.image.width, d.image.height];
    let mut state = [0; f::STATE_WORDS];
    let m = pixel.mask;
    // X8 targets keep the opaque alpha that upload and clears store.
    let alpha = d.image.format == FMT_A8R8G8B8 && m & 0xff00_0000 != 0;
    let mut flags = (u32::from(m & 0x00ff_0000 != 0)
        | u32::from(m & 0x0000_ff00 != 0) << 1
        | u32::from(m & 0x0000_00ff != 0) << 2
        | u32::from(alpha) << 3)
        << f::COLOR_MASK_SHIFT;
    if tested {
        flags |= f::DEPTH_TEST | (r[23] - 1) << f::DEPTH_FUNC_SHIFT;
        if r[14] != 0 {
            flags |= f::DEPTH_WRITE;
        }
    }
    if let Some((func, reference)) = pixel.test {
        flags |= f::ALPHA_TEST | (func - 1) << f::ALPHA_FUNC_SHIFT;
        state[2] = (reference as f32 / 255.0).to_bits();
    }
    // D3DBLEND 1..=10 and D3DBLENDOP 1..=5 are the frame codes plus one.
    if let Some(b) = &pixel.blend {
        flags |= f::BLEND;
        state[1] = (b.src - 1)
            | (b.dst - 1) << 4
            | (b.src_alpha - 1) << 8
            | (b.dst_alpha - 1) << 12
            | (b.op - 1) << 16
            | (b.op_alpha - 1) << 19;
    }
    flags |= scissor(&mut state, clip, size);
    // D3DRS_FOGCOLOR is X8R8G8B8; the frame word is RGB8, red low.
    if r[28] != 0 {
        flags |= f::FOG;
        let c = r[34];
        state[13] = (c >> 16 & 0xff) | (c & 0xff00) | (c & 0xff) << 16;
    }
    state[0] = flags;
    let v = &d.state.viewport;
    let scale = [2.0 / size[0] as f32, 2.0 / size[1] as f32];
    // Screen = origin + (1 ± ndc)·half; device ndc = (screen + ½)·scale − 1,
    // because D3D9 pixel centers lie on integers.
    let half = [v.width as f32 / 2.0, v.height as f32 / 2.0];
    let origin = [v.x as f32, v.y as f32];
    Some(Plan {
        state,
        depth,
        pretransformed,
        scale,
        a: [
            (origin[0] + half[0] + 0.5) * scale[0] - 1.0,
            (origin[1] + half[1] + 0.5) * scale[1] - 1.0,
            2.0 * v.min_z - 1.0,
        ],
        b: [
            half[0] * scale[0],
            -half[1] * scale[1],
            2.0 * (v.max_z - v.min_z),
        ],
        cull: r[22],
        flat: r[9] == 1,
        stages,
        texture,
        opaque: false,
        fog: r[28] != 0,
    })
}

impl Plan {
    fn position(&self, v: &Vertex) -> Option<[f32; 4]> {
        let p = if self.pretransformed {
            let w = 1.0 / v.p[3];
            if w <= 0.0 {
                return None;
            }
            [
                ((v.p[0] + 0.5) * self.scale[0] - 1.0) * w,
                ((v.p[1] + 0.5) * self.scale[1] - 1.0) * w,
                (v.p[2] * 2.0 - 1.0) * w,
                w,
            ]
        } else {
            let w = v.p[3];
            [
                self.a[0] * w + self.b[0] * v.p[0],
                self.a[1] * w + self.b[1] * v.p[1],
                self.a[2] * w + self.b[2] * v.p[2],
                w,
            ]
        };
        p.iter().all(|x| x.is_finite()).then_some(p)
    }

    /// Device words for one triangle, or None when culled or degenerate.
    fn triangle(
        &self,
        p: [&[f32; 4]; 3],
        c: [&Vertex; 3],
        flat: &Vertex,
    ) -> Option<[u32; TRIANGLE]> {
        let det = p[0][0] * (p[1][1] * p[2][3] - p[2][1] * p[1][3])
            - p[0][1] * (p[1][0] * p[2][3] - p[2][0] * p[1][3])
            + p[0][3] * (p[1][0] * p[2][1] - p[2][0] * p[1][1]);
        // Device y grows down the surface, as screen y does: a positive
        // determinant is clockwise, as a positive CPU area is.
        if det == 0.0 || (self.cull == 2 && det > 0.0) || (self.cull == 3 && det < 0.0) {
            return None;
        }
        let mut out = [0; TRIANGLE];
        for ((words, p), v) in out.chunks_exact_mut(f::VERTEX_WORDS).zip(p).zip(c) {
            let [b, g, r, a] =
                if self.flat { flat.c } else { v.c }.map(|x| (x + 0.5).clamp(0.0, 255.0) as u32);
            for (dst, x) in words.iter_mut().zip(p) {
                *dst = x.to_bits();
            }
            words[4] = r | g << 8 | b << 16 | a << 24;
            let [s, t] = v.t[0];
            let fog = if self.fog { v.fog } else { 0.0 };
            for (dst, x) in words[5..].iter_mut().zip([s, t, fog, 1.0]) {
                *dst = x.to_bits();
            }
        }
        Some(out)
    }
}

/// Upload the sampled texture and promote for `plan`. False leaves the
/// draw to the CPU.
pub(super) unsafe fn begin(d: &mut Device, plan: &mut Plan) -> bool {
    let Some(api) = (unsafe { target(d) }) else {
        return false;
    };
    if let Some((resource, word, levels)) = plan.texture {
        let Some((handle, opaque)) = (unsafe { (*resource).frame_texture(levels) }) else {
            return false;
        };
        plan.state[7] = handle;
        plan.state[8] = word;
        plan.opaque = opaque;
    }
    unsafe { promote(d, api, plan.depth, [true; 2]) }
}

/// Record one primitive sequence. False before recording anything when a
/// position, texture coordinate or fog factor is not finite, or after a
/// transport failure.
pub(super) fn draw(d: &mut Device, plan: &Plan, kind: u32, count: usize, v: &[Vertex]) -> bool {
    let mut positions = Vec::new();
    if positions.try_reserve_exact(v.len()).is_err() {
        return false;
    }
    let (mut white, mut opaque) = (true, true);
    for vertex in v {
        match plan.position(vertex) {
            Some(p) => positions.push(p),
            None => return false,
        }
        if plan.fog && !vertex.fog.is_finite() {
            return false;
        }
        if !vertex.t[0].iter().all(|x| x.is_finite()) {
            return false;
        }
        white &= vertex.c[..3].iter().all(|&c| c >= 254.5);
        opaque &= vertex.c[3] >= 254.5;
    }
    let textured = plan.texture.is_some();
    let Some(mode) = combine(
        plan.stages[0],
        plan.stages[1],
        white,
        [opaque, plan.opaque && textured],
    )
    .filter(|&mode| textured || mode == f::COMBINE_COLOR) else {
        return false;
    };
    let mut state = plan.state;
    state[0] |= mode << f::COMBINE_SHIFT;
    if mode == f::COMBINE_COLOR {
        state[7] = 0;
        state[8] = 0;
    }
    let state = &state;
    let handle = d.frames.handle;
    let mut batch: Vec<[u32; TRIANGLE]> = Vec::new();
    if batch.try_reserve_exact(BATCH.min(count)).is_err() {
        return false;
    }
    let mut ok = true;
    let mut emit = |i: [usize; 3], flat: usize, batch: &mut Vec<[u32; TRIANGLE]>| {
        let p = i.map(|i| &positions[i]);
        if let Some(t) = plan.triangle(p, i.map(|i| &v[i]), &v[flat]) {
            batch.push(t);
            if batch.len() == BATCH {
                ok &= frames::record(handle, state, batch);
                batch.clear();
            }
        }
    };
    // Primitive order, strip winding and flat vertices follow the CPU.
    for i in 0..count {
        match kind {
            4 => emit([3 * i, 3 * i + 1, 3 * i + 2], 3 * i, &mut batch),
            5 if i % 2 == 0 => emit([i, i + 1, i + 2], i, &mut batch),
            5 => emit([i + 1, i, i + 2], i, &mut batch),
            _ => emit([0, i + 1, i + 2], i + 1, &mut batch),
        }
    }
    if !batch.is_empty() {
        ok &= frames::record(handle, state, &batch);
    }
    frames::count(|s| s.triangles += count as u64);
    if !ok {
        lose();
    }
    ok
}

/// Clear on the device. False leaves the clear to the CPU, which first
/// demotes.
pub(super) unsafe fn clear(
    d: &mut Device,
    areas: &[[i32; 4]],
    flags: u32,
    color: u32,
    z: f32,
) -> bool {
    let Some(api) = (unsafe { target(d) }) else {
        return false;
    };
    if flags & 4 != 0 || (flags & 1 != 0 && d.state.render[194] != 0) {
        return false;
    }
    let depth = if flags & 2 != 0 {
        match unsafe { depth_image(d) } {
            Some(z) => Some(z),
            None => return false,
        }
    } else {
        None
    };
    let size = [d.image.width, d.image.height];
    let whole = [0, 0, size[0] as i32, size[1] as i32];
    let full = areas == [whole];
    if !unsafe { promote(d, api, depth, [!full, !full]) } {
        return false;
    }
    let alpha = if d.image.format == FMT_X8R8G8B8 {
        255
    } else {
        color >> 24
    };
    let rgba = [color >> 16, color >> 8, color, alpha].map(|c| (c & 0xff) as f32 / 255.0);
    let z = z.clamp(0.0, 1.0);
    let handle = d.frames.handle;
    let ok = if full {
        frames::clear(handle, flags & 3, rgba, f64::from(z))
    } else {
        // Partial clears draw one scissored triangle over the surface.
        let mut state = [0; f::STATE_WORDS];
        let mut mask = if flags & 1 != 0 { 15 } else { 0 } << f::COLOR_MASK_SHIFT;
        if flags & 2 != 0 {
            mask |= f::DEPTH_TEST | 7 << f::DEPTH_FUNC_SHIFT | f::DEPTH_WRITE;
        }
        let [r, g, b, a] = rgba.map(|c| (c * 255.0 + 0.5) as u32);
        let word = r | g << 8 | b << 16 | a << 24;
        let zc = 2.0 * z - 1.0;
        let mut tri = [0; TRIANGLE];
        for (words, [x, y]) in
            tri.chunks_exact_mut(f::VERTEX_WORDS)
                .zip([[-1.0f32, -1.0], [3.0, -1.0], [-1.0, 3.0]])
        {
            words[..4].copy_from_slice(&[x, y, zc, 1.0].map(f32::to_bits));
            words[4] = word;
        }
        areas.iter().all(|&area| {
            state[0] = mask | scissor(&mut state, area, size);
            frames::record(handle, &state, &[tri])
        })
    };
    if !ok {
        lose();
    }
    ok
}

/// Present the device color to `window` when the platform can. True when
/// the window already shows the frame.
pub(in crate::d3d9) fn present(d: &mut Device, window: u32) -> bool {
    let m = &mut d.frames;
    m.backoff = m.backoff.saturating_sub(1);
    if d.image.device == 0 || m.indirect {
        return false;
    }
    let Some(api) = api() else {
        return false;
    };
    let mut client = crate::Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { crate::GetClientRect(window as crate::Handle, &mut client) } == 0
        || client.right - client.left != d.image.width as i32
        || client.bottom - client.top != d.image.height as i32
    {
        return false;
    }
    if !deados_softgl::flush_device() {
        lose();
        return false;
    }
    match (api.present)(m.handle, window) {
        Present::Shown => {
            frames::count(|s| {
                s.presents += 1;
                s.direct += 1;
            });
            true
        }
        Present::Unsupported => {
            m.indirect = true;
            false
        }
        Present::Busy => false,
    }
}

/// Log the process frame counters, as WGL does when a drawable goes away.
pub(in crate::d3d9) fn report() {
    use core::fmt::Write;
    let s = deados_softgl::frame_stats();
    let mut line = alloc::string::String::new();
    if line.try_reserve(256).is_ok()
        && write!(
            &mut line,
            "Direct3D 9 frames presents={} direct={} submits={} triangles={} clears={} reads={} \
             promotions={} demotions={} textures={} failed={}\0",
            s.presents,
            s.direct,
            s.submits,
            s.triangles,
            s.clears,
            s.reads,
            s.promotions,
            s.demotions,
            s.textures,
            s.failed
        )
        .is_ok()
    {
        unsafe { crate::OutputDebugStringA(line.as_ptr()) }
    }
}
