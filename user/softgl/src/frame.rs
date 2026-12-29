//! Retained device frames (deados_abi::graphics::frame). A window drawable
//! with a device records filled triangles and clears instead of
//! rasterizing them. Its CPU planes then lag behind until a read, an
//! unsupported operation or a present brings them back.
//!
//! One process-wide stream carries the commands of every drawable, so a
//! texture's device copy can always be released after the last recorded
//! draw that samples it. WGL serializes all callers; the flag only keeps
//! independent users of the library, such as tests, apart.
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};
use deados_abi::graphics::frame as f;

/// Kernel transport supplied by the platform layer. Every entry reports
/// failure rather than inventing a result.
pub struct FrameApi {
    /// A draw may sample another live surface after surface creation.
    pub surface_sampling: fn() -> bool,
    /// Whether the device can supply a programmable color outside the image.
    pub color_border: fn() -> bool,
    /// Two interpolated RGBA values multiplied in the fragment program.
    pub color_product: fn() -> bool,
    /// Two independent 2D reads and a component-wise add or multiply.
    pub texture_pair: fn() -> bool,
    /// Two samples multiplied with perspective-interpolated RGBA.
    pub tinted_pair: fn() -> bool,
    /// Independent filtering and addressing for each 2D read.
    pub sampler_pair: fn() -> bool,
    /// Separate samplers can select the nearest mip on either unit.
    pub mip_pair: fn() -> bool,
    /// Separate samplers also accept linear mip filtering and LOD ranges.
    pub filtered_pair: fn() -> bool,
    /// Directional lighting with floating-point vertex colors.
    pub float_lighting: fn() -> bool,
    /// Supported coordinate limits for the active transport.
    pub address_modes: fn() -> u32,
    /// Width, height and depth storage. Returns a surface handle.
    pub create_surface: fn(u32, u32, f::DepthFormat) -> Option<u32>,
    pub release_surface: fn(u32),
    /// Copy a top-down color rectangle into an immutable one-level texture.
    /// Ok(None) permits CPU fallback before submission. Err loses the surface.
    pub snapshot: fn(u32, [u32; 4]) -> Result<Option<u32>, ()>,
    /// Width, height, mip count and the device sampling format.
    pub create_texture: fn(u32, u32, u32, f::TextureFormat) -> Option<u32>,
    /// Handle, level and all little-endian words in tightly packed row order.
    pub upload_texture: fn(u32, u32, &[[u8; 4]]) -> bool,
    pub release_texture: fn(u32),
    pub submit: fn(u32, &[u32]) -> bool,
    /// Surface, plane and the whole plane, top row first.
    pub read: fn(u32, u32, &mut [u8]) -> bool,
    pub write: fn(u32, u32, &[u8]) -> bool,
    /// Surface and window: copy the color straight to the window's client.
    pub present: fn(u32, u32) -> Present,
}

/// What a direct present did. After Busy the caller reads the color and
/// presents it itself; Unsupported will not change for this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Present {
    Shown,
    Busy,
    Unsupported,
}

/// Process totals since start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub presents: u64,
    /// Presents the device showed without a read.
    pub direct: u64,
    pub submits: u64,
    pub triangles: u64,
    pub clears: u64,
    pub reads: u64,
    pub promotions: u64,
    pub demotions: u64,
    pub textures: u64,
    pub snapshots: u64,
    /// Triangles whose vertex lighting was accepted by the device.
    pub directional: u64,
    pub failed: bool,
}

pub const TRIANGLE: usize = 3 * f::VERTEX_WORDS;
pub type StateWords = [u32; f::MAX_STATE_WORDS];

pub(crate) fn state_payload(state: &StateWords) -> &[u32] {
    &state[..f::state_words(state[0], state[f::PAIR_LIMITS])]
}

/// Snapshot the border with each draw. Sampler edits must not affect
/// commands already recorded against the same immutable texture.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameSampler {
    pub word: u32,
    flags: u32,
    limits: u32,
    border: [u32; 4],
    second_border: [u32; 4],
}

impl FrameSampler {
    pub fn new(
        word: u32,
        color: impl FnOnce() -> [f32; 4],
        supported: impl FnOnce() -> bool,
    ) -> Option<Self> {
        let mut border = [0; 4];
        if f::uses_border(word) {
            let rgba = color();
            if !rgba.iter().all(|v| v.is_finite()) {
                return None;
            }
            border = rgba.map(|v| if v == 0. { 0 } else { v.to_bits() });
            if border != [0; 4] && !supported() {
                return None;
            }
        }
        Some(Self {
            word,
            flags: 0,
            limits: 0,
            border,
            second_border: [0; 4],
        })
    }

    /// The two wrap fields are full. Carry the per-axis restriction
    /// separately so LOD bias and limits keep their full precision.
    pub fn limit_coords(mut self, axes: [bool; 2], support: impl FnOnce() -> u32) -> Option<Self> {
        self.flags &= !(f::LIMIT_S | f::LIMIT_T);
        if axes != [false; 2] {
            let modes = support();
            for (i, limited) in axes.into_iter().enumerate() {
                if limited {
                    let both = f::MIN_LINEAR | f::MAG_LINEAR;
                    match self.word >> (2 * i) & 3 {
                        f::WRAP_MIRROR if modes & f::MIRROR_ONCE != 0 => (),
                        f::WRAP_BORDER
                            if modes & f::LEGACY_CLAMP != 0 && self.word & both == both =>
                        {
                            ()
                        }
                        _ => return None,
                    }
                    self.flags |= [f::LIMIT_S, f::LIMIT_T][i];
                }
            }
        }
        Some(self)
    }

    /// Pack both samplers before any upload. Each retains its own
    /// signed bias, LOD range, coordinate limits and border color.
    pub fn pair(mut self, other: Self, api: &FrameApi) -> Option<Self> {
        let axes = f::LIMIT_S | f::LIMIT_T;
        if !(api.texture_pair)() || (self.flags | other.flags) & !axes != 0 {
            return None;
        }
        if !f::valid_sampler(self.word) || !f::valid_sampler(other.word) {
            return None;
        }
        let combined = self.word | other.word;
        let mip = combined >> f::MIP_SHIFT & 3;
        // OR of nearest and linear sets both bits. Validate each
        // word first, then test for the strongest required feature.
        if combined >> f::LOD_MIN_SHIFT != 0 || mip & f::MIP_LINEAR != 0 {
            if !(api.filtered_pair)() {
                return None;
            }
        } else if mip != f::MIP_NONE && !(api.mip_pair)() {
            return None;
        }
        if other.flags & f::LIMIT_S != 0 {
            self.flags |= f::SECOND_LIMIT_S;
        }
        if other.flags & f::LIMIT_T != 0 {
            self.flags |= f::SECOND_LIMIT_T;
        }
        if f::uses_border(other.word) {
            if f::uses_border(self.word) && self.border != other.border {
                self.flags |= f::SECOND_BORDER;
                self.second_border = other.border;
            } else {
                self.border = other.border;
            }
        }
        if self.flags != 0 && (api.address_modes)() & f::PAIR_ADDRESS == 0 {
            return None;
        }
        if self.flags != 0 || self.word != other.word || mip != f::MIP_NONE {
            if !(api.sampler_pair)() {
                return None;
            }
            self.flags |= f::SEPARATE_SAMPLERS;
            self.limits = self.word >> 16 | other.word & 0xffff_0000;
            self.word = self.word & 0xffff | other.word << 16;
        }
        Some(self)
    }

    pub fn opaque_border(self) -> bool {
        let border = f::uses_border(self.word)
            || self.flags & f::SEPARATE_SAMPLERS != 0 && f::uses_border(self.word >> 16);
        (!border || self.border[3] == 1f32.to_bits())
            && (self.flags & f::SECOND_BORDER == 0 || self.second_border[3] == 1f32.to_bits())
    }

    pub fn write(self, state: &mut StateWords) {
        let mask = f::LIMIT_S
            | f::LIMIT_T
            | f::SEPARATE_SAMPLERS
            | f::SECOND_LIMIT_S
            | f::SECOND_LIMIT_T
            | f::SECOND_BORDER;
        state[0] = (state[0] & !mask) | self.flags;
        state[8] = self.word;
        state[f::PAIR_LIMITS] = self.limits;
        state[f::BORDER_COLOR..f::STATE_WORDS].copy_from_slice(&self.border);
        state[f::SECOND_BORDER_COLOR..].copy_from_slice(&self.second_border);
    }
}

pub(crate) fn address_modes() -> u32 {
    with(|r| r.api).map_or(0, |api| (api.address_modes)())
}

pub(crate) fn color_border() -> bool {
    with(|r| r.api).is_some_and(|api| (api.color_border)())
}

/// Pack sampler LODs relative to an uploaded view. Callers with different
/// minification and magnification filters must first check whether the
/// limits could change which spatial filter is used on the device.
pub fn sampler_lod(bias: f32, min: f32, max: f32, last: u32) -> Option<u32> {
    if last >= f::MAX_LEVELS || !(min <= max) {
        return None;
    }
    let signed = (bias * 16.) as i8;
    if f32::from(signed) / 16. != bias {
        return None;
    }
    // Limits outside the view cannot change which levels are sampled.
    // Keep an unrestricted upper bound encoded as zero, including when
    // the two ends of the view coincide.
    let limit = |v: f32| {
        let v = v.clamp(0., last as f32);
        let bits = (v * 16.) as u32;
        (bits as f32 / 16. == v).then_some(bits)
    };
    let min = limit(min)?;
    let max = limit(max)?;
    let upper = if max == last * 16 { 0 } else { max + 1 };
    Some(
        u32::from(signed as u8) << f::LOD_BIAS_SHIFT
            | min << f::LOD_MIN_SHIFT
            | upper << f::LOD_MAX_SHIFT,
    )
}

/// GL and D3D10+ select the spatial filter at LOD zero, after sampler
/// limits but before restricting the lookup to the uploaded levels.
/// Resolve a forced choice here so even a one-level view keeps it.
pub fn sampler_filter(
    [minify, magnify]: [bool; 2],
    mip: u32,
    bias: f32,
    min: f32,
    max: f32,
    last: u32,
) -> Option<u32> {
    let lod = sampler_lod(bias, min, max, last)?;
    let min_linear = if max <= 0. { magnify } else { minify };
    let mag_linear = if min > 0. { minify } else { magnify };
    Some(
        lod | mip << f::MIP_SHIFT
            | if min_linear { f::MIN_LINEAR } else { 0 }
            | if mag_linear { f::MAG_LINEAR } else { 0 },
    )
}

/// Vertex colors must survive interpolation and fragment operations. Keep
/// the compact encoding only when every channel round-trips exactly.
pub struct Triangle {
    color: f::VertexColor,
    words: [u32; 3 * f::FLOAT_VERTEX_WORDS],
}

impl Triangle {
    pub fn new(colors: [[f32; 4]; 3]) -> Option<Self> {
        let mut packed = [0; 3];
        let mut color = f::VertexColor::Unorm8;
        for (i, &rgba) in colors.iter().enumerate() {
            if !rgba.iter().all(|v| (0.0..=1.0).contains(v)) {
                return None;
            }
            let bytes = rgba.map(|v| (v * 255. + 0.5) as u8);
            if bytes.map(|b| f32::from(b) / 255.) != rgba {
                color = f::VertexColor::Float32;
            }
            packed[i] = u32::from_le_bytes(bytes);
        }
        let mut words = [0; 3 * f::FLOAT_VERTEX_WORDS];
        for i in 0..3 {
            let at = i * color.words() + 4;
            match color {
                f::VertexColor::Unorm8 => words[at] = packed[i],
                f::VertexColor::Float32 => {
                    words[at..at + 4].copy_from_slice(&colors[i].map(f32::to_bits))
                }
            }
        }
        Some(Self { color, words })
    }

    pub fn vertex(&mut self, i: usize, position: [f32; 4], strq: [f32; 4]) {
        let n = self.color.words();
        let dst = &mut self.words[i * n..(i + 1) * n];
        dst[..4].copy_from_slice(&position.map(f32::to_bits));
        dst[n - 4..].copy_from_slice(&strq.map(f32::to_bits));
    }

    fn payload(&self) -> &[u32] {
        &self.words[..3 * self.color.words()]
    }
}

// One command has a uniform vertex layout. Keep adjacent triangles
// together even across API draws, without reordering format changes.
fn append(stream: &mut Vec<u32>, open: &mut Option<usize>, color: f::VertexColor, data: &[u32]) {
    let n = (data.len() as u32) << 8;
    match *open {
        Some(i) if stream[i] & 255 == color.opcode() => stream[i] += n,
        _ => {
            *open = Some(stream.len());
            stream.push(color.opcode() | n);
        }
    }
    stream.extend_from_slice(data);
}

/// Ordered draws begin with STATE and may need several triangle commands.
#[derive(Default)]
pub struct TriangleBatch {
    open: Option<usize>,
    pub count: u64,
}

impl TriangleBatch {
    pub fn push(&mut self, stream: &mut Vec<u32>, triangle: &Triangle) -> bool {
        let extra = triangle.payload().len() + 1;
        if stream.len() + extra > f::MAX_WORDS || stream.try_reserve(extra).is_err() {
            return false;
        }
        append(stream, &mut self.open, triangle.color, triangle.payload());
        self.count += 1;
        true
    }
}

struct Recorder {
    api: Option<&'static FrameApi>,
    failed: bool,
    target: u32,
    stream: Vec<u32>,
    /// Header index of the triangle command that can still grow.
    open: Option<usize>,
    /// The last STATE of this stream. A new stream must repeat it.
    state: Option<StateWords>,
    /// Texture handles that the pending stream may still sample.
    retired: Vec<u32>,
    samples_surface: bool,
    pending_directional: u64,
    stats: FrameStats,
}

struct Global(AtomicBool, UnsafeCell<Recorder>);

// SAFETY: the flag gives one caller at a time exclusive access.
unsafe impl Sync for Global {}

static RECORDER: Global = Global(
    AtomicBool::new(false),
    UnsafeCell::new(Recorder {
        api: None,
        failed: false,
        target: 0,
        stream: Vec::new(),
        open: None,
        state: None,
        retired: Vec::new(),
        samples_surface: false,
        pending_directional: 0,
        stats: FrameStats {
            presents: 0,
            direct: 0,
            submits: 0,
            triangles: 0,
            clears: 0,
            reads: 0,
            promotions: 0,
            demotions: 0,
            textures: 0,
            snapshots: 0,
            directional: 0,
            failed: false,
        },
    }),
);

fn with<T>(f: impl FnOnce(&mut Recorder) -> T) -> T {
    while RECORDER
        .0
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    // SAFETY: exclusive while the flag is held. No callee takes it again:
    // transport functions never call back into the library.
    let value = f(unsafe { &mut *RECORDER.1.get() });
    RECORDER.0.store(false, Ordering::Release);
    value
}

impl Recorder {
    fn reset(&mut self) {
        self.stream.clear();
        self.samples_surface = false;
        self.pending_directional = 0;
        self.open = None;
        self.state = None;
    }

    fn release_retired(&mut self) {
        if let Some(api) = self.api {
            for handle in self.retired.drain(..) {
                (api.release_texture)(handle);
            }
        }
    }

    /// Submit, then release textures that only this stream could sample.
    /// After a failure every drawable falls back to the CPU for good.
    fn flush(&mut self) -> bool {
        let Some(api) = self.api else {
            return false;
        };
        let ok =
            !self.failed && (self.stream.is_empty() || (api.submit)(self.target, &self.stream));
        if !self.stream.is_empty() {
            self.stats.submits += 1;
            if ok {
                self.stats.directional += self.pending_directional;
            }
        }
        self.reset();
        self.release_retired();
        if !ok {
            self.failed = true;
            self.stats.failed = true;
        }
        ok
    }

    /// Make room for one command group on target.
    fn room(&mut self, target: u32, words: usize) -> bool {
        if self.failed || self.api.is_none() || words > f::MAX_WORDS {
            return false;
        }
        if (self.target != target || self.stream.len() + words > f::MAX_WORDS)
            && !self.stream.is_empty()
            && !self.flush()
        {
            return false;
        }
        self.target = target;
        let spare = f::MAX_WORDS - self.stream.len();
        self.stream.capacity() - self.stream.len() >= words
            || self.stream.try_reserve_exact(spare).is_ok()
    }

    fn set_state(&mut self, state: &StateWords) {
        if self.state.as_ref() != Some(state) {
            let pair = f::texture_pair(state[0] >> f::COMBINE_SHIFT & 15);
            self.samples_surface |= state[7] & f::SURFACE_VIEW != 0
                || (pair && state[f::SECOND_TEXTURE] & f::SURFACE_VIEW != 0);
            let payload = state_payload(state);
            self.stream.push(f::STATE | (payload.len() as u32) << 8);
            self.stream.extend_from_slice(payload);
            self.state = Some(*state);
            self.open = None;
        }
    }

    // The light and material rows must match even when the fragment
    // state is unchanged. Consecutive GL vertices can share these rows.
    fn directional(&mut self, lights: &[u32; f::DIRECTIONAL_WORDS], data: &[LitTriangle]) {
        let n = (data.as_flattened().len() as u32) << 8;
        if let Some(i) = self.open
            && self.stream[i] & 255 == f::TRIANGLES_LIT
            && self.stream[i + 1..i + 1 + lights.len()] == *lights
        {
            self.stream[i] += n;
        } else {
            self.open = Some(self.stream.len());
            self.stream
                .push(f::TRIANGLES_LIT | (((lights.len() as u32) << 8) + n));
            self.stream.extend_from_slice(lights);
        }
        self.stream.extend_from_slice(data.as_flattened());
        self.stats.triangles += data.len() as u64;
        self.pending_directional += data.len() as u64;
    }

    fn triangle(&mut self, color: f::VertexColor, words: &[u32]) {
        append(&mut self.stream, &mut self.open, color, words);
        self.stats.triangles += 1;
    }
}

pub fn install(api: &'static FrameApi) {
    with(|r| {
        r.api.get_or_insert(api);
    })
}

/// Append one state and its triangles to target's stream.
pub fn record(target: u32, state: &StateWords, triangles: &[[u32; TRIANGLE]]) -> bool {
    with(|r| {
        if !r.room(
            target,
            2 + state_payload(state).len() + TRIANGLE * triangles.len(),
        ) {
            return false;
        }
        r.set_state(state);
        for t in triangles {
            r.triangle(f::VertexColor::Unorm8, t);
        }
        true
    })
}

/// One header per triangle covers even an alternating byte/float
/// stream. Reserve the entire group before changing recorder state.
pub fn record_triangles(target: u32, state: &StateWords, triangles: &[Triangle]) -> bool {
    if triangles.is_empty() {
        return true;
    }
    if triangles.len() > f::MAX_WORDS / TRIANGLE {
        return false;
    }
    let words = triangles
        .iter()
        .map(|t| 1 + t.payload().len())
        .sum::<usize>();
    with(|r| {
        if !r.room(target, 1 + state_payload(state).len() + words) {
            return false;
        }
        r.set_state(state);
        for triangle in triangles {
            r.triangle(triangle.color, triangle.payload());
        }
        true
    })
}

/// Three vertices with raw normals in the float color attribute.
pub type LitTriangle = [u32; 3 * f::FLOAT_VERTEX_WORDS];

pub fn record_directional(
    target: u32,
    state: &StateWords,
    lights: &[u32; f::DIRECTIONAL_WORDS],
    data: &[LitTriangle],
) -> bool {
    if data.is_empty() {
        return true;
    }
    if data.len() > f::MAX_WORDS / (3 * f::FLOAT_VERTEX_WORDS) {
        return false;
    }
    let words = 2 + state_payload(state).len() + lights.len() + data.as_flattened().len();
    with(|r| {
        if !r.room(target, words) {
            return false;
        }
        r.set_state(state);
        r.directional(lights, data);
        true
    })
}

pub(crate) fn record_triangle(target: u32, state: &StateWords, triangle: &Triangle) -> bool {
    record_triangles(target, state, core::slice::from_ref(triangle))
}

// Full VirGL clears rounded upper-half odd D24 codes to the next
// even value on the tested renderer. Rasterizing a clear preserves
// these values and leaves both endpoints on the fast clear path.
pub fn draw_d24_clear(code: u32) -> bool {
    code > 0x80_0000 && code < 0xff_ffff && code & 1 != 0
}

/// Clear whole planes. Bits 0..2 select color, depth and stencil.
/// Bits 8..15 supply the stencil clear value when selected.
pub fn clear(target: u32, buffers: u32, color: [f32; 4], depth: f64) -> bool {
    with(|r| {
        if !r.room(target, 8) {
            return false;
        }
        let depth = depth.to_bits();
        let [cr, cg, cb, ca] = color.map(f32::to_bits);
        let words = [buffers, cr, cg, cb, ca, depth as u32, (depth >> 32) as u32];
        r.stream.push(f::CLEAR | 7 << 8);
        r.stream.extend_from_slice(&words);
        r.open = None;
        r.stats.clears += 1;
        true
    })
}

/// Submit every recorded command and release textures retired meanwhile.
pub fn flush_device() -> bool {
    with(|r| r.api.is_none() || r.flush())
}

/// Drop commands for a surface that is about to be released.
pub fn discard(target: u32) {
    with(|r| {
        if r.target == target {
            r.reset();
            r.release_retired();
        } else if r.samples_surface {
            // A pending reader can still name this surface, even after
            // another state change. Submit before releasing its backing.
            r.flush();
        }
    })
}

pub(crate) fn device_api() -> Option<&'static FrameApi> {
    with(|r| r.api.filter(|_| !r.failed))
}

pub fn frame_stats() -> FrameStats {
    with(|r| r.stats)
}

pub fn count(f: impl FnOnce(&mut FrameStats)) {
    with(|r| f(&mut r.stats))
}

/// Source of a window copy. A different target can sample the window
/// directly. Overlapping copies still need an independent image.
pub(crate) enum WindowSource {
    Surface {
        handle: u32,
        rect: [u32; 4],
        extent: [u32; 2],
    },
    Snapshot(DeviceTexture),
}

/// Snapshot a top-down device region after all previous commands. The
/// new texture owns its contents independently of subsequent draws.
pub(crate) fn snapshot(
    api: &FrameApi,
    source: u32,
    rect: [u32; 4],
) -> Result<Option<DeviceTexture>, ()> {
    if !flush_device() {
        return Err(());
    }
    let Some(handle) = (api.snapshot)(source, rect)? else {
        return Ok(None);
    };
    count(|stats| stats.snapshots += 1);
    Ok(Some(DeviceTexture {
        handle,
        levels: 1,
        format: f::TextureFormat::Rgba8,
    }))
}

/// A texture's device copy. Dropping it releases the handle once no
/// recorded command can still sample it.
pub struct DeviceTexture {
    pub handle: u32,
    pub levels: u32,
    pub format: f::TextureFormat,
}

impl Drop for DeviceTexture {
    fn drop(&mut self) {
        let handle = self.handle;
        with(|r| {
            let Some(api) = r.api else {
                return;
            };
            if r.stream.is_empty() {
                (api.release_texture)(handle);
            } else if r.retired.try_reserve(1).is_ok() {
                r.retired.push(handle);
            } else {
                r.flush();
                (api.release_texture)(handle);
            }
        })
    }
}

/// Create and fill a device texture from complete levels, largest first.
pub fn create_texture(
    size: [usize; 2],
    levels: &[&[[u8; 4]]],
    srgb: bool,
) -> Option<DeviceTexture> {
    create_typed_texture(size, levels, f::TextureFormat::rgba8(srgb))
}

// Each source level holds one word per logical texel, including
// signed RGTC. Only that format needs a second word during upload.
pub(crate) fn create_typed_texture(
    size: [usize; 2],
    levels: &[&[[u8; 4]]],
    format: f::TextureFormat,
) -> Option<DeviceTexture> {
    let api = with(|r| r.api.filter(|_| !r.failed))?;
    let [w, h] = size.map(|n| n as u32);
    let handle = (api.create_texture)(w, h, levels.len() as u32, format).filter(|&h| h != 0)?;
    let texture = DeviceTexture {
        handle,
        levels: levels.len() as u32,
        format,
    };
    let mut expanded = Vec::new();
    for (i, &pixels) in levels.iter().enumerate() {
        let (lw, lh) = ((size[0] >> i).max(1), (size[1] >> i).max(1));
        if pixels.len() != lw.checked_mul(lh)? {
            return None;
        }
        let words = if format == f::TextureFormat::Rg32Float {
            expanded.clear();
            expanded
                .try_reserve_exact(pixels.len().checked_mul(2)?)
                .ok()?;
            expanded.extend(
                pixels
                    .iter()
                    .flat_map(|&p| crate::rgtc::signed_words(u32::from_le_bytes(p))),
            );
            expanded.as_slice()
        } else {
            pixels
        };
        if !(api.upload_texture)(handle, i as u32, words) {
            return None;
        }
    }
    count(|s| s.textures += 1);
    Some(texture)
}

/// Plain values whose bytes the kernel reads and writes directly.
pub(crate) trait Plain: Copy {}
impl Plain for u32 {}
impl Plain for f32 {}

pub(crate) fn bytes<T: Plain>(v: &[T]) -> &[u8] {
    // SAFETY: u32 and f32 have no padding and any byte is initialized.
    unsafe { core::slice::from_raw_parts(v.as_ptr().cast(), core::mem::size_of_val(v)) }
}

pub(crate) fn bytes_mut<T: Plain>(v: &mut [T]) -> &mut [u8] {
    // SAFETY: as above. Every bit pattern is a valid u32 or f32.
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), core::mem::size_of_val(v)) }
}

/// Forget the transport and every recorded command between tests.
#[cfg(test)]
pub(crate) fn reset() {
    with(|r| {
        r.reset();
        r.retired.clear();
        r.api = None;
        r.failed = false;
        r.stats = FrameStats::default();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_vertex_colors_preserve_triangle_order_and_precision() {
        let rgba = [0., 128. / 255., 1., 1.];
        let packed = Triangle::new([rgba; 3]).unwrap();
        let tint = [0.003, 0.5, 0.25, 0.7858];
        let mut float = Triangle::new([rgba, tint, rgba]).unwrap();
        let point = [1., 2., 3., 4.];
        let strq = [0.25, 0.75, 0., 1.];
        float.vertex(1, point, strq);
        let mut batch = TriangleBatch::default();
        let mut stream = Vec::new();
        for tri in [&packed, &packed, &float, &packed] {
            assert!(batch.push(&mut stream, tri));
        }
        assert_eq!(batch.count, 4);
        assert_eq!(stream[0], f::TRIANGLES | (54 << 8));
        assert_eq!(stream[5], u32::from_le_bytes([0, 128, 255, 255]));
        assert_eq!(stream[55], f::TRIANGLES_F32 | (36 << 8));
        assert_eq!(stream[60..64], rgba.map(f32::to_bits));
        assert_eq!(stream[68..72], point.map(f32::to_bits));
        assert_eq!(stream[72..76], tint.map(f32::to_bits));
        assert_eq!(stream[76..80], strq.map(f32::to_bits));
        assert_eq!(stream[92], f::TRIANGLES | (27 << 8));
        assert_eq!(stream.len(), 120);
    }

    #[test]
    fn invalid_tints_and_oversized_packets_cannot_extend_a_command() {
        for v in [-0.01, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut colors = [[1.; 4]; 3];
            colors[2][3] = v;
            assert!(Triangle::new(colors).is_none());
        }
        let float = Triangle::new([[0.5; 4]; 3]).unwrap();
        let mut batch = TriangleBatch::default();
        let mut stream = Vec::new();
        stream.resize(f::MAX_WORDS - 37, 0);
        assert!(batch.push(&mut stream, &float));
        assert!(!batch.push(&mut stream, &float));
        assert_eq!(stream.len(), f::MAX_WORDS);
        assert_eq!(stream[f::MAX_WORDS - 37], f::TRIANGLES_F32 | (36 << 8));
        assert_eq!(batch.count, 1);
    }
}
