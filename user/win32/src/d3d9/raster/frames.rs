//! Retained device frames for render targets. Draws and clears that the
//! frame stream can express go to the device, which then holds newer
//! color, and newer depth when tested, than the CPU images. Every CPU
//! write first takes ownership through Image::sync. A readback may
//! leave both copies current until the next write.
use super::super::depth::{maximum, quantize};
use super::super::device::Device;
use super::super::resource::{Image, Level, Resource};
use super::super::shader::{Modulation, Tint};
use super::super::{FMT_A8R8G8B8, FMT_D16, FMT_D24S8, FMT_D24X8, FMT_X8R8G8B8};
use super::{Pixel, Stage, Vertex, lighting};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use deados_abi::graphics::frame as f;
use deados_softgl::frames::{self, StateWords, TRIANGLE};
use deados_softgl::{FrameApi, Present};

/// Presents to stay on the CPU after a demotion, doubled each time.
const MAX_PENALTY: u32 = 256;
/// Triangles per recorded group.
const BATCH: usize = 256;

/// After any failed transfer the CPU keeps every image.
static LOST: AtomicBool = AtomicBool::new(false);

fn transport() -> Option<&'static FrameApi> {
    #[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
    {
        use core::sync::atomic::AtomicU8;
        // 0 unknown, 1 available, 2 unavailable.
        static AVAILABLE: AtomicU8 = AtomicU8::new(0);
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

/// Owned by one color image. When depth is resident it borrows this
/// allocation until either attachment is switched.
pub(in crate::d3d9) struct Surface {
    handle: u32,
    kind: f::DepthFormat,
}

impl Drop for Surface {
    fn drop(&mut self) {
        frames::discard(self.handle);
        if let Some(api) = transport() {
            (api.release_surface)(self.handle);
        }
    }
}

#[derive(Default)]
pub(in crate::d3d9) struct Mirror {
    used: bool,
    copies: u64,
    stretches: u64,
    /// The platform cannot present the device color itself.
    indirect: bool,
    backoff: u32,
    penalty: u32,
    /// Only draws inside an occlusion interval need CPU sample counts.
    pub(in crate::d3d9) counting: u32,
}

impl Mirror {
    pub(in crate::d3d9) fn used(&self) -> bool {
        self.used
    }
}

fn depth_target(format: u32) -> bool {
    matches!(format, FMT_D16 | FMT_D24S8 | FMT_D24X8)
}

fn plain(v: &mut [u32]) -> &mut [u8] {
    // SAFETY: u32 has no padding and any byte pattern is a valid u32.
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), v.len() * 4) }
}

/// Bring back the plane the device holds for `image`.
pub(in crate::d3d9) fn read(image: &mut Image) -> bool {
    let handle = image.device;
    let Some(api) = transport() else {
        return false;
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
    ok
}

fn read_depth(api: &FrameApi, handle: u32, image: &mut Image) -> bool {
    if image.format == FMT_D16 {
        let bytes = image.pixels.len() * 2;
        let mut packed = Vec::new();
        if packed.try_reserve_exact(bytes).is_err() {
            return false;
        }
        packed.resize(bytes, 0);
        if !(api.read)(handle, f::DEPTH, &mut packed) {
            return false;
        }
        for (word, &code) in image.pixels.iter_mut().zip(packed.as_chunks::<2>().0) {
            *word = u32::from(u16::from_le_bytes(code));
        }
        return true;
    }
    let mut z = Vec::new();
    if z.try_reserve_exact(image.pixels.len()).is_err() {
        return false;
    }
    z.resize(image.pixels.len(), 0u32);
    if !(api.read)(handle, f::DEPTH, plain(&mut z)) {
        return false;
    }
    // The device puts S8 first. The D3D surface puts it last.
    for (word, z) in image.pixels.iter_mut().zip(z) {
        *word = z.rotate_right(8);
    }
    true
}

fn write_depth(api: &FrameApi, handle: u32, image: &Image) -> bool {
    if image.format == FMT_D16 {
        let mut packed = Vec::new();
        if packed.try_reserve_exact(image.pixels.len() * 2).is_err() {
            return false;
        }
        for &word in &image.pixels {
            packed.extend_from_slice(&(word as u16).to_le_bytes());
        }
        return (api.write)(handle, f::DEPTH, &packed);
    }
    let mut z = Vec::new();
    if z.try_reserve_exact(image.pixels.len()).is_err() {
        return false;
    }
    z.extend(image.pixels.iter().map(|w| w.rotate_left(8)));
    (api.write)(handle, f::DEPTH, plain(&mut z))
}

/// Whether the device may take work for this color image now.
unsafe fn target(d: &Device, level: *mut Level) -> Option<&'static FrameApi> {
    let image = unsafe { &*Level::image(level) };
    let side = 1..=f::MAX_SIDE;
    (d.frames.counting == 0
        && !image.locked
        && super::super::color_format(image.format)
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
    let color = unsafe { &*Level::image(d.target) };
    let z = unsafe { Level::image(d.depth) };
    let image = unsafe { &*z };
    (depth_target(image.format)
        && !image.locked
        && image.width == color.width
        && image.height == color.height)
        .then_some(z)
}

/// Make the device hold the newest color, and the newest depth of `z`.
/// A full clear replaces only the selected planes. In particular, the
/// first depth-only clear must preserve color from a CPU lock or ColorFill.
unsafe fn promote(
    d: &mut Device,
    level: *mut Level,
    api: &FrameApi,
    z: Option<*mut Image>,
    writes_color: bool,
    full_clear: u32,
) -> bool {
    let color = unsafe { Level::image(level) };
    let existing = unsafe { (*color).surface.as_ref().map(|s| s.kind) };
    let bound = if existing.is_none() && level == d.target {
        z.or_else(|| unsafe { depth_image(d) })
    } else {
        z
    };
    let kind = match bound {
        Some(z) if unsafe { (*z).format } == FMT_D16 => f::DepthFormat::Unorm16,
        Some(_) => f::DepthFormat::Unorm24Stencil8,
        None => existing.unwrap_or(f::DepthFormat::Float32),
    };
    let image = unsafe { &mut *color };
    if existing != Some(kind) {
        // bind_depth synchronized the previous depth image. Restore
        // color as well before replacing the pair of device planes.
        if !image.sync() {
            return false;
        }
        image.surface = None;
        let Some(handle) =
            (api.create_surface)(image.width, image.height, kind).filter(|&h| h != 0)
        else {
            // Fixed-point depth and further offscreen allocations are optional.
            return false;
        };
        image.surface = Some(Surface { handle, kind });
        d.frames.used = true;
    }
    let Some(handle) = image.surface.as_ref().map(|s| s.handle) else {
        return false;
    };
    if image.device == 0 {
        let preserve = full_clear & 1 == 0;
        // A CPU lock can leave any bits in X8. The device exposes all
        // four bytes through snapshots, copies and destination blending.
        if preserve && image.format == FMT_X8R8G8B8 {
            for pixel in &mut image.pixels {
                *pixel |= 0xff00_0000;
            }
        }
        if preserve && !(api.write)(handle, f::COLOR, plain(&mut image.pixels)) {
            lose();
            return false;
        }
        image.device = handle;
        image.mirrored = preserve;
        frames::count(|s| s.promotions += 1);
    }
    if writes_color {
        image.mirrored = false;
    }
    if let Some(z) = z {
        let z = unsafe { &mut *z };
        if z.device == 0 {
            // Depth and stencil share a word. When only one is
            // cleared the other still needs its previous contents.
            let replace = full_clear & 2 != 0 && (z.format != FMT_D24S8 || full_clear & 4 != 0);
            if !replace && !write_depth(api, handle, z) {
                lose();
                return false;
            }
            z.device = handle;
        }
        // Depth locks must observe the next clear or draw. Even a draw
        // with writes disabled must finish reading before a CPU upload.
        z.mirrored = false;
    }
    true
}

/// Return the target and its depth to the CPU before work the
/// device cannot take, and stay on the CPU for a while.
pub(super) unsafe fn demote(d: &mut Device) -> bool {
    let image = unsafe { &mut *Level::image(d.target) };
    if image.device != 0 && !image.mirrored {
        let m = &mut d.frames;
        // A query has an explicit end. Resume device work as soon as the
        // last interval closes instead of penalizing subsequent frames.
        if m.counting == 0 {
            m.penalty = (m.penalty * 2).clamp(1, MAX_PENALTY);
            m.backoff = m.penalty;
        }
        frames::count(|s| s.demotions += 1);
    }
    image.sync() && (d.depth.is_null() || unsafe { (*Level::image(d.depth)).sync() })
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

#[derive(Clone, Copy)]
struct Texture {
    resource: *mut Resource,
    sampler: frames::FrameSampler,
    levels: u32,
    srgb: bool,
}

/// A second fixed-function stage can combine CURRENT and TEXTURE in
/// either order. Modifiers, DIFFUSE and TFACTOR must stay on the CPU.
fn operation([rgb, alpha]: [Stage; 2]) -> Option<u32> {
    for stage in [rgb, alpha] {
        if !matches!((stage.a1, stage.a2), (1, 2) | (2, 1)) {
            return None;
        }
    }
    match (rgb.op, alpha.op) {
        (4, 4) => Some(f::COMBINE_TEXTURE_MUL),
        (7, 7) => Some(f::COMBINE_TEXTURE_ADD),
        (7, 4) => Some(f::COMBINE_TEXTURE_ADD_RGB),
        _ => None,
    }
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
    /// A pixel shader factor, captured with this draw's constants.
    tint: Option<Tint>,
    /// TEXLD index for the first binding and its UV. A factor can
    /// multiply the second lookup before the shader reads the first.
    first_read: usize,
    /// Texture, sampler, levels and sRGB decoding.
    texture: Option<Texture>,
    /// Second binding and operation on the two filtered samples.
    pair: Option<(Texture, u32)>,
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
    bound: [Option<*mut Resource>; 2],
) -> Option<Plan> {
    let r = &d.state.render;
    let api = unsafe { target(d, d.target) }?;
    let tested = r[7] != 0 && !d.depth.is_null();
    if !(4..=6).contains(&kind)
        || pixel.encode
        || r[7] > 1
        || (tested && (!(1..=8).contains(&r[23]) || r[175] != 0 || r[195] != 0))
    {
        return None;
    }
    let mut first_read = 0;
    let mut tint = None;
    let (stages, mode) = if let Some(shader) = unsafe { pixel.shader.as_ref() } {
        let mode = if let Some(product) = shader.value.modulation(&d.state.constants) {
            let (factor, mode) = match product {
                Modulation::Single(k) => (k, None),
                Modulation::Before(i, k) => {
                    first_read = i;
                    (k, Some(f::COMBINE_MODULATE_TEXTURE))
                }
                Modulation::After(k) => (k, Some(f::COMBINE_TEXTURE_MUL_COLOR)),
            };
            if mode.is_some() && !(api.tinted_pair)() {
                return None;
            }
            tint = Some(factor);
            mode
        } else {
            // The unmodified pair can also come from masked writes.
            let expr = shader.value.pixel_expression(&d.state.constants)?;
            let (a, b, op) = expr.sample_pair()?;
            if !matches!((a, b), (0, 1) | (1, 0)) {
                return None;
            }
            Some(match op {
                deados_softgl::PixelOp::Add => f::COMBINE_TEXTURE_ADD,
                deados_softgl::PixelOp::Mul => f::COMBINE_TEXTURE_MUL,
            })
        };
        ([(true, false); 2], mode)
    } else {
        let stages = [factors(&pixel.color)?, factors(&pixel.alpha)?];
        let mode = if let Some(second) = pixel.second {
            if !stages[0].0 || !stages[1].0 {
                return None;
            }
            Some(operation(second)?)
        } else {
            if !d.vertex_shader.is_null() {
                return None;
            }
            None
        };
        (stages, mode)
    };
    let sample = |i: usize| {
        let resource = bound[i]?;
        let res = unsafe { &*resource };
        let (sampler, levels) = pixel.samplers[i].device(res.last(), res.lod, api)?;
        Some(Texture {
            resource,
            sampler,
            levels,
            srgb: pixel.samplers[i].decode,
        })
    };
    let mut texture = if stages.iter().any(|s| s.0) {
        Some(sample(first_read)?)
    } else {
        None
    };
    let pair = if let Some(mode) = mode {
        // The second UV occupies the fog lane. Only the RGB-only sum
        // saturates in the device program before testing and blending.
        if pixel.fog
            || (mode == f::COMBINE_TEXTURE_ADD && (pixel.test.is_some() || pixel.blend.is_some()))
        {
            return None;
        }
        let first = texture.as_mut()?;
        let other = sample(1 - first_read)?;
        first.sampler = first.sampler.pair(other.sampler, api)?;
        // Each resource owns one uploaded view. Replacing it for the
        // second slot would retire the first handle before submission.
        if first.resource == other.resource {
            if first.srgb != other.srgb {
                return None;
            }
            // Both slots will use the first handle. A base-only sampler
            // can use the full chain when the other sampler needs it.
            first.levels = first.levels.max(other.levels);
        }
        Some((other, mode))
    } else {
        None
    };
    let depth = if tested || r[52] != 0 {
        Some(unsafe { depth_image(d) }?)
    } else {
        None
    };
    let image = unsafe { &*Level::image(d.target) };
    let size = [image.width, image.height];
    let mut state = StateWords::default();
    let m = pixel.mask;
    // X8 targets keep the opaque alpha that upload and clears store.
    let alpha = image.format == FMT_A8R8G8B8 && m & 0xff00_0000 != 0;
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
    if r[52] != 0 {
        if unsafe { (*depth?).format } != FMT_D24S8 {
            return None;
        }
        let face = |first: usize| {
            crate::graphics_api::frame::stencil_face(
                [r[first], r[first + 1], r[first + 2], r[first + 3]],
                r[58] as u8,
                r[59] as u8,
            )
        };
        state[f::STENCIL_CW] = face(53)?;
        state[f::STENCIL_CCW] = if r[185] != 0 {
            face(186)?
        } else {
            state[f::STENCIL_CW]
        };
        state[f::STENCIL_REFS] = (r[57] & 255) * 0x101;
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
    if pixel.fog {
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
        tint,
        first_read,
        texture,
        pair,
        opaque: false,
        fog: pixel.fog,
    })
}

impl Plan {
    pub(super) fn directional(
        &self,
        state: &super::device::State,
        diffuse: bool,
        specular: bool,
    ) -> Option<lighting::Directional> {
        if self.pretransformed
            || self.tint.is_some()
            || self.pair.is_some()
            || self.fog
            || !crate::graphics_api::frame::directional_lights()
        {
            return None;
        }
        lighting::directional(state, diffuse, specular)
    }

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

    fn color(&self, vertex: &Vertex) -> [f32; 4] {
        let [b, g, r, a] = vertex.c;
        let rgba = [r, g, b, a];
        if let Some(tint) = self.tint {
            return tint.rgba(rgba.map(|v| v / 255.));
        }
        if self.pair.is_some() {
            // Stage zero selects RGB and alpha independently. A channel
            // which selects the sample alone gets an identity factor.
            return core::array::from_fn(|i| {
                if self.stages[usize::from(i == 3)].1 {
                    rgba[i] / 255.
                } else {
                    1.
                }
            });
        }
        // The conventional single stage still consumes byte colors.
        rgba.map(|v| super::channel(v) as f32 / 255.)
    }

    fn culled(&self, p: [[f32; 4]; 3]) -> bool {
        let det = p[0][0] * (p[1][1] * p[2][3] - p[2][1] * p[1][3])
            - p[0][1] * (p[1][0] * p[2][3] - p[2][0] * p[1][3])
            + p[0][3] * (p[1][0] * p[2][1] - p[2][0] * p[1][1]);
        // Device y grows down the surface, as screen y does: a positive
        // determinant is clockwise, as a positive CPU area is.
        det == 0.0 || (self.cull == 2 && det > 0.0) || (self.cull == 3 && det < 0.0)
    }

    fn coordinates(&self, v: &Vertex) -> [f32; 4] {
        let [s, t] = v.t[self.first_read];
        let [u, w] = if self.pair.is_some() {
            v.t[1 - self.first_read]
        } else {
            [if self.fog { v.fog } else { 0.0 }, 1.0]
        };
        [s, t, u, w]
    }
}

/// Upload the sampled texture and promote for `plan`. False leaves the
/// draw to the CPU.
pub(super) unsafe fn begin(d: &mut Device, plan: &mut Plan) -> bool {
    let Some(api) = (unsafe { target(d, d.target) }) else {
        return false;
    };
    if let Some(first) = plan.texture {
        let upload = |tex: Texture| unsafe { (*tex.resource).frame_texture(tex.levels, tex.srgb) };
        let Some((handle, opaque)) = upload(first) else {
            return false;
        };
        if let Some((other, _)) = plan.pair {
            plan.state[f::SECOND_TEXTURE] = if first.resource == other.resource {
                handle
            } else if let Some((second, _)) = upload(other) {
                second
            } else {
                return false;
            };
        }
        plan.state[7] = handle;
        first.sampler.write(&mut plan.state);
        // An opaque texture can still sample a translucent border.
        plan.opaque = opaque && first.sampler.opaque_border();
    }
    unsafe { promote(d, d.target, api, plan.depth, true, 0) }
}

/// Record one primitive sequence. False before recording anything when a
/// position, texture coordinate or fog factor is not finite, or after a
/// transport failure.
pub(super) fn draw(
    d: &mut Device,
    plan: &Plan,
    kind: u32,
    count: usize,
    v: &[Vertex],
    lights: Option<&lighting::Directional>,
) -> bool {
    let mut positions = Vec::new();
    if positions.try_reserve_exact(v.len()).is_err() {
        return false;
    }
    let (mut white, mut opaque) = (true, true);
    for vertex in v {
        let Some(position) = plan.position(vertex) else {
            return false;
        };
        let attribute = if let Some(constants) = lights {
            if !vertex.c.iter().all(|x| f::lighting_value(x.to_bits())) {
                return false;
            }
            // A directional contribution varies with the normal. Do not
            // simplify a modulate stage to a texture-only read.
            white = false;
            opaque = f32::from_bits(constants[15]) >= 1.;
            vertex.c
        } else {
            let color = plan.color(vertex);
            if !color.iter().all(|v| (0.0..=1.0).contains(v)) {
                return false;
            }
            white &= color[..3] == [1.; 3];
            opaque &= color[3] == 1.;
            color
        };
        positions.push((position, attribute));
        if plan.fog && !vertex.fog.is_finite() {
            return false;
        }
        if !vertex.t[0].iter().all(|x| x.is_finite())
            || plan.pair.is_some() && !vertex.t[1].iter().all(|x| x.is_finite())
        {
            return false;
        }
    }
    let textured = plan.texture.is_some();
    let mode = if plan.tint.is_some() {
        plan.pair.map_or(f::COMBINE_MODULATE, |(_, mode)| mode)
    } else if let Some((_, mode)) = plan.pair {
        if (plan.stages[0].1 && !white) || (plan.stages[1].1 && !opaque) {
            if mode != f::COMBINE_TEXTURE_MUL || !crate::graphics_api::frame::tinted_pair() {
                return false;
            }
            f::COMBINE_MODULATE_TEXTURE
        } else {
            mode
        }
    } else if let Some(mode) = combine(
        plan.stages[0],
        plan.stages[1],
        white,
        [opaque, plan.opaque && textured],
    )
    .filter(|&mode| textured || mode == f::COMBINE_COLOR)
    {
        mode
    } else {
        return false;
    };
    let mut state = plan.state;
    state[0] |= mode << f::COMBINE_SHIFT;
    if mode == f::COMBINE_COLOR {
        state[7] = 0;
        frames::FrameSampler::default().write(&mut state);
    } else if plan.pair.is_none()
        && plan.tint.is_none()
        && !plan.fog
        && let Some(tex) = plan.texture
        && !tex.srgb
        && state[0] & (f::LIMIT_S | f::LIMIT_T) == 0
        && tex.sampler.word >> f::MIP_SHIFT & 3 == f::MIP_NONE
        && tex.sampler.word & (f::MIN_LINEAR | f::MAG_LINEAR) != 0
        && crate::graphics_api::frame::filter_unorm8()
    {
        // Some hosts truncate native filtered bytes. Match the fixed
        // combiner's weight and texel rounding before alpha or blending.
        state[0] |= f::FILTER_UNORM8;
    }
    let state = &state;
    let handle = unsafe { (*Level::image(d.target)).device };
    if let Some(constants) = lights {
        batches(
            plan,
            kind,
            count,
            v,
            &positions,
            |p, normals, uv| {
                let mut out = [0; 3 * f::FLOAT_VERTEX_WORDS];
                for (i, dst) in out.chunks_exact_mut(f::FLOAT_VERTEX_WORDS).enumerate() {
                    dst[..4].copy_from_slice(&p[i].map(f32::to_bits));
                    dst[4..8].copy_from_slice(&normals[i].map(f32::to_bits));
                    dst[8..].copy_from_slice(&uv[i].map(f32::to_bits));
                }
                Some(out)
            },
            |batch| frames::record_directional(handle, state, constants, batch),
        )
    } else {
        batches(
            plan,
            kind,
            count,
            v,
            &positions,
            |p, colors, uv| {
                let mut out = frames::Triangle::new(colors)?;
                for i in 0..3 {
                    out.vertex(i, p[i], uv[i]);
                }
                Some(out)
            },
            |batch| frames::record_triangles(handle, state, batch),
        )
    }
}

type Triple = [[f32; 4]; 3];

/// Positions and all attributes are checked before any record. Flat
/// lighting repeats the provoking vertex's normal for the whole triangle.
fn batches<T>(
    plan: &Plan,
    kind: u32,
    count: usize,
    v: &[Vertex],
    positions: &[([f32; 4], [f32; 4])],
    encode: impl Fn(Triple, Triple, Triple) -> Option<T>,
    record: impl Fn(&[T]) -> bool,
) -> bool {
    let mut batch = Vec::new();
    if batch.try_reserve_exact(BATCH.min(count)).is_err() {
        return false;
    }
    let mut ok = true;
    let mut emit = |i: [usize; 3], flat: usize, batch: &mut Vec<T>| {
        let p = i.map(|i| positions[i].0);
        if !ok || plan.culled(p) {
            return;
        }
        let attributes = i.map(|i| positions[if plan.flat { flat } else { i }].1);
        let uv = i.map(|i| plan.coordinates(&v[i]));
        let Some(t) = encode(p, attributes, uv) else {
            ok = false;
            return;
        };
        batch.push(t);
        if batch.len() == BATCH {
            ok = record(batch);
            batch.clear();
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
    if ok && !batch.is_empty() {
        ok = record(&batch);
    }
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
    stencil: u32,
) -> bool {
    let Some(api) = (unsafe { target(d, d.target) }) else {
        return false;
    };
    if flags & 1 != 0 && d.state.render[194] != 0 {
        return false;
    }
    let depth = if flags & 6 != 0 {
        match unsafe { depth_image(d) } {
            Some(z) if flags & 4 == 0 || unsafe { (*z).format } == FMT_D24S8 => Some(z),
            _ => return false,
        }
    } else {
        None
    };
    let image = unsafe { &*Level::image(d.target) };
    let size = [image.width, image.height];
    let whole = [0, 0, size[0] as i32, size[1] as i32];
    let full = areas == [whole];
    let mut draw = !full;
    let z = if let Some(depth) = depth.filter(|_| flags & 2 != 0) {
        let max = maximum(unsafe { (*depth).format });
        let value = quantize(z, max);
        let normalized = value as f32 / max as f32;
        draw |= crate::graphics_api::frame::draw_d24_clear(value);
        if draw && quantize(((2. * normalized - 1.) + 1.) * 0.5, max) != value {
            return false;
        }
        normalized
    } else {
        0.
    };
    if !unsafe {
        promote(
            d,
            d.target,
            api,
            depth,
            flags & 1 != 0,
            if full { flags } else { 0 },
        )
    } {
        return false;
    }
    let image = unsafe { &*Level::image(d.target) };
    record_clear(image, areas, flags, color, z, stencil, draw)
}

fn record_clear(
    image: &Image,
    areas: &[[i32; 4]],
    flags: u32,
    color: u32,
    z: f32,
    stencil: u32,
    draw: bool,
) -> bool {
    let size = [image.width, image.height];
    let alpha = (color | Image::fill(image.format)) >> 24;
    let rgba = [color >> 16, color >> 8, color, alpha].map(|c| (c & 0xff) as f32 / 255.0);
    let stencil = if flags & 4 != 0 { stencil & 255 } else { 0 };
    let handle = image.device;
    let ok = if !draw {
        frames::clear(handle, flags | stencil << 8, rgba, f64::from(z))
    } else {
        // One triangle per area, scissored for partial clears.
        let mut state = StateWords::default();
        let mut mask = if flags & 1 != 0 { 15 } else { 0 } << f::COLOR_MASK_SHIFT;
        if flags & 2 != 0 {
            mask |= f::DEPTH_TEST | 7 << f::DEPTH_FUNC_SHIFT | f::DEPTH_WRITE;
        }
        if flags & 4 != 0 {
            let replace = f::stencil_face(7, [0, 0, 2], 255, 255);
            state[f::STENCIL_CW] = replace;
            state[f::STENCIL_CCW] = replace;
            state[f::STENCIL_REFS] = stencil * 0x101;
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

/// Take an immutable view of the top-down rectangle. A missing capability
/// or exhausted texture quota permits a host fallback before submission.
pub(in crate::d3d9) fn snapshot(
    handle: u32,
    rect: [u32; 4],
) -> Result<Option<frames::DeviceTexture>, ()> {
    let Some(api) = api() else { return Ok(None) };
    if !deados_softgl::flush_device() {
        lose();
        return Err(());
    }
    let Some(handle) = (api.snapshot)(handle, rect).inspect_err(|_| lose())? else {
        return Ok(None);
    };
    frames::count(|s| s.snapshots += 1);
    Ok(Some(frames::DeviceTexture {
        handle,
        levels: 1,
        format: f::TextureFormat::Rgba8,
    }))
}

/// ColorFill is independent of viewport, scissor and render state.
pub(in crate::d3d9) unsafe fn fill(
    d: &mut Device,
    level: *mut Level,
    area: [u32; 4],
    color: u32,
) -> Option<bool> {
    let api = unsafe { target(d, level) }?;
    let image = unsafe { &*Level::image(level) };
    let full = area == [0, 0, image.width, image.height];
    if !unsafe { promote(d, level, api, None, true, u32::from(full)) } {
        return None;
    }
    let image = unsafe { &mut *Level::image(level) };
    image.changed = true;
    Some(record_clear(
        image,
        &[area.map(|v| v as i32)],
        1,
        color,
        0.,
        0,
        !full,
    ))
}

/// Map destination edges to the snapshot's edges. Frame sample centers
/// are half-integers and the snapshot has the same row order as the target.
fn scale(image: &Image, [l, t, r, b]: [u32; 4], texture: u32, linear: bool) -> bool {
    let mut state = StateWords::default();
    state[0] = 15 << f::COLOR_MASK_SHIFT | f::COMBINE_REPLACE << f::COMBINE_SHIFT;
    state[7] = texture;
    state[8] = f::WRAP_EDGE | f::WRAP_EDGE << 2;
    if linear {
        state[8] |= f::MIN_LINEAR | f::MAG_LINEAR;
        if crate::graphics_api::frame::filter_unorm8() {
            state[0] |= f::FILTER_UNORM8;
        }
    }
    let vertices = [
        (l, t, 0., 0.),
        (r, t, 1., 0.),
        (l, b, 0., 1.),
        (r, b, 1., 1.),
    ];
    let mut triangles = [[0; TRIANGLE]; 2];
    for (tri, indices) in triangles.iter_mut().zip([[0, 1, 2], [2, 1, 3]]) {
        for (words, i) in tri.chunks_exact_mut(f::VERTEX_WORDS).zip(indices) {
            let (x, y, u, v) = vertices[i];
            let x = 2. * x as f32 / image.width as f32 - 1.;
            let y = 2. * y as f32 / image.height as f32 - 1.;
            words[..4].copy_from_slice(&[x, y, 0., 1.].map(f32::to_bits));
            words[4] = u32::MAX;
            words[5..9].copy_from_slice(&[u, v, 0., 1.].map(f32::to_bits));
        }
    }
    frames::record(image.device, &state, &triangles)
}

/// None leaves both images usable by the CPU. A failed submitted copy
/// must be reported to the caller, even if a CPU mirror exists.
pub(in crate::d3d9) unsafe fn stretch(
    d: &mut Device,
    source: *mut Level,
    from: [u32; 4],
    dest: *mut Level,
    to: [u32; 4],
    linear: bool,
) -> Option<bool> {
    let api = unsafe { target(d, dest) }?;
    unsafe { target(d, source) }?;
    let src = unsafe { &*Level::image(source) };
    let dst = unsafe { &*Level::image(dest) };
    if src.format != dst.format || !crate::graphics_api::frame::color_copy() {
        return None;
    }
    let rect = [from[0], from[1], from[2] - from[0], from[3] - from[1]];
    let same = rect[2] == to[2] - to[0] && rect[3] == to[3] - to[1];
    let full = to == [0, 0, dst.width, dst.height];
    if !unsafe { promote(d, source, api, None, false, 0) } {
        return None;
    }
    let handle = unsafe { (*Level::image(source)).device };
    let view = if same {
        if !deados_softgl::flush_device() {
            lose();
            return Some(false);
        }
        None
    } else {
        match snapshot(handle, rect) {
            Ok(Some(view)) => Some(view),
            Ok(None) => return None,
            Err(()) => return Some(false),
        }
    };
    if !unsafe { promote(d, dest, api, None, true, u32::from(full)) } {
        return None;
    }
    let dst = unsafe { &mut *Level::image(dest) };
    dst.changed = true;
    let ok = if let Some(view) = view {
        d.frames.stretches += 1;
        scale(dst, to, view.handle, linear)
    } else {
        d.frames.copies += 1;
        crate::graphics_api::frame::copy_color(handle, rect, [dst.device, to[0], to[1]])
            == Some(true)
    };
    if !ok {
        lose();
    }
    Some(ok)
}

/// Present the device color to `window` when the platform can. True when
/// the window already shows the frame.
pub(in crate::d3d9) fn present(d: &mut Device, window: u32) -> bool {
    let m = &mut d.frames;
    m.backoff = m.backoff.saturating_sub(1);
    let handle = unsafe { (*Level::image(d.back)).device };
    if handle == 0 || m.indirect {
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
        || client.right - client.left != d.params.back_buffer_width as i32
        || client.bottom - client.top != d.params.back_buffer_height as i32
    {
        return false;
    }
    if !deados_softgl::flush_device() {
        lose();
        return false;
    }
    match (api.present)(handle, window) {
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
pub(in crate::d3d9) fn report(version: u32, mirror: &Mirror) {
    use core::fmt::Write;
    let s = deados_softgl::frame_stats();
    let mut line = alloc::string::String::new();
    if line.try_reserve(256).is_ok()
        && write!(
            &mut line,
            "Direct3D {version} frames presents={} direct={} submits={} triangles={} clears={} reads={} \
             promotions={} demotions={} textures={} failed={} copies={} stretches={} snapshots={} directional={}\0",
            s.presents,
            s.direct,
            s.submits,
            s.triangles,
            s.clears,
            s.reads,
            s.promotions,
            s.demotions,
            s.textures,
            s.failed, mirror.copies, mirror.stretches, s.snapshots, s.directional
        )
        .is_ok()
    {
        unsafe { crate::OutputDebugStringA(line.as_ptr()) }
    }
}
