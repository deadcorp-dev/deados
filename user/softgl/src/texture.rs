//! Shareable textures. Names are sparse, including names bound without
//! glGenTextures. Uploads own converted texels and never retain the source.
use super::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY, Surface};
use crate::simd::F4;
pub(super) mod buffer;
mod capture;
mod compressed;
mod copy;
use capture::Capture;
mod device;
mod environment;
use environment::{COMBINE, Environment};
pub(super) mod images;
mod multisample;
mod objects;
pub use objects::Texture;
pub(super) mod samplers;
mod storage;
use samplers::{SamplerValue, Sampling};
mod transfer;
use alloc::vec::Vec;
use transfer::Texel;

// Only the first eight image units participate in the conventional
// pipeline. The remaining image units can still be used by shaders.
pub(super) const FIXED_UNITS: usize = 8;
pub const MAX_SIZE: usize = 4096;
const LEVELS: usize = MAX_SIZE.ilog2() as usize + 1;
pub(super) const TEXTURE_BUFFER: u32 = 0x8c2a;
pub(super) const TEXTURE_RECTANGLE: u32 = 0x84f5;
pub(super) const TEXTURE_1D: u32 = 0xde0;
pub(super) const TEXTURE_2D: u32 = 0xde1;
pub(super) const TEXTURE_2D_MULTISAMPLE: u32 = 0x9100;
const NEAREST: u32 = 0x2600;
const LINEAR: u32 = 0x2601;
const REPEAT: u32 = 0x2901;
const CLAMP: u32 = 0x2900;
const MIRROR: u32 = 0x8370;
const MIRROR_EDGE: u32 = 0x8743;
const BORDER: u32 = 0x812d;
const EDGE: u32 = 0x812f;
const MODULATE: u32 = 0x2100;
const ADD: u32 = 0x104;
const DECAL: u32 = 0x2101;
const REPLACE: u32 = 0x1e01;
const BLEND: u32 = 0xbe2;

pub type Rgba = [f32; 4];
#[derive(Clone, Copy, PartialEq)]
enum Format {
    Red,
    Rg,
    Rgb,
    Rgba,
    Luminance,
    LuminanceAlpha,
    Alpha,
    Intensity,
    Depth(u32),
}
impl Format {
    fn new(v: i32) -> Option<Self> {
        Some(match v {
            0x81a5 => Self::Depth(16),
            0x1902 | 0x81a6 | 0x84f9 | 0x88f0 => Self::Depth(24),
            0x8cac | 0x8cad => Self::Depth(32),
            0x1903 | 0x8229 => Self::Red,
            0x8227 | 0x822b => Self::Rg,
            1 | 0x1909 | 0x803f..=0x8042 => Self::Luminance,
            2 | 0x190a | 0x8043..=0x8048 => Self::LuminanceAlpha,
            3 | 0x1907 | 0x2a10 | 0x804f..=0x8054 | 0x8c40 | 0x8c41 => Self::Rgb,
            4 | 0x1908 | 0x8055..=0x805b | 0x8c42 | 0x8c43 => Self::Rgba,
            0x1906 | 0x803b..=0x803e => Self::Alpha,
            0x8049..=0x804d => Self::Intensity,
            _ => return None,
        })
    }
    fn convert(self, color: [u8; 4]) -> [u8; 4] {
        self.expand(color, 0, 255)
    }

    // GL 4.6 compatibility, section 8.14.2. A border tap uses the
    // image's base format too, before interpolation with stored texels.
    fn expand<T: Copy>(self, [r, g, b, a]: [T; 4], zero: T, one: T) -> [T; 4] {
        match self {
            Self::Red => [r, zero, zero, one],
            Self::Rg => [r, g, zero, one],
            Self::Rgb => [r, g, b, one],
            Self::Rgba => [r, g, b, a],
            Self::Luminance => [r, r, r, one],
            Self::LuminanceAlpha => [r, r, r, a],
            Self::Alpha => [one, one, one, a],
            Self::Intensity => [r; 4],
            Self::Depth(_) => unreachable!("depth has a separate upload path"),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct DepthView(Format);

impl DepthView {
    pub(crate) fn expand(self, z: f32) -> Rgba {
        match self.0 {
            Format::Red => [z, 0., 0., 1.],
            Format::Alpha => [0., 0., 0., z],
            Format::Intensity => [z; 4],
            _ => [z, z, z, 1.],
        }
    }
}

// Sampler types select independent bindings on the same unit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextureUnit {
    pub unit: usize,
    target: u32,
}

impl TextureUnit {
    pub fn ordinary(unit: usize, line: bool) -> Self {
        Self {
            unit,
            target: if line { TEXTURE_1D } else { TEXTURE_2D },
        }
    }

    pub fn rectangle(unit: usize) -> Self {
        Self {
            unit,
            target: TEXTURE_RECTANGLE,
        }
    }
}

impl From<usize> for TextureUnit {
    fn from(unit: usize) -> Self {
        Self::ordinary(unit, false)
    }
}

#[derive(Clone, Copy)]
pub(super) enum SampleUse {
    Fixed(Rgba),
    Texture,
    Shadow { projected: bool },
}

pub(super) struct Image {
    pub size: [usize; 2],
    pub(super) samples: usize,
    pub(super) fixed_locations: bool,
    format: Format,
    internal: i32,
    blocks: Vec<u8>,
    pub pixels: Vec<[u8; 4]>,
    capture: Option<Capture>,
    pub(super) depth: Vec<f32>,
    pub(super) stencil: Vec<u8>,
}
/// A stored 2D level, before sampling, swizzles and sRGB decoding.
pub struct TextureRead<'a>(&'a Image);

impl TextureRead<'_> {
    pub fn color_float(&self, index: usize) -> Rgba {
        if self.0.rgtc() {
            self.0.texel(index)
        } else {
            // Texture transfers preserve encoded sRGB components.
            self.color(index).map(|v| v as f32 / 255.)
        }
    }

    pub fn color(&self, index: usize) -> [u8; 4] {
        if self.0.rgtc() {
            return self
                .0
                .texel(index)
                .map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8);
        }
        let [r, g, b, a] = self.0.colors()[index];
        // GL 4.6 compatibility table 8.26. Legacy luminance is returned
        // in R alone even though the sampler replicates it to G and B.
        match self.0.format {
            Format::Alpha => [0, 0, 0, a],
            Format::Luminance | Format::Intensity => [r, 0, 0, 255],
            Format::LuminanceAlpha => [r, 0, 0, a],
            _ => [r, g, b, a],
        }
    }

    pub fn depth(&self, index: usize) -> f32 {
        self.0.depth[index]
    }

    pub fn stencil(&self, index: usize) -> u8 {
        self.0.stencil[index]
    }
}

impl Context {
    fn queried_level(&mut self, target: Texture, level: i32) -> Option<Option<&Image>> {
        let slot = self.ordinary_slot(target)?;
        if level as usize >= LEVELS || slot.target == TEXTURE_RECTANGLE && level != 0 {
            self.error(INVALID_VALUE);
            return None;
        }
        Some(self.textures.object(slot).level(level as usize))
    }

    pub fn texture_read_size(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        format: u32,
    ) -> Option<[i32; 2]> {
        let Some(image) = self.queried_level(target.into(), level)? else {
            // An undefined level has no pixels. The caller must still
            // validate the output format, type and explicit byte limit.
            return Some([0, 0]);
        };
        let matches = match format {
            0x1902 => image.depth_bits() != 0,
            0x1901 | 0x84f9 => image.stencil_bits() != 0,
            _ => image.depth_bits() == 0,
        };
        if !matches {
            self.error(INVALID_OPERATION);
            return None;
        }
        Some(image.size.map(|v| v as i32))
    }

    pub fn texture_read(&self, target: impl Into<Texture>, level: i32) -> Option<TextureRead<'_>> {
        let slot = self.textures.resolve(target.into()).ok()?;
        self.textures
            .object(slot)
            .level(level as usize)
            .and_then(|image| self.textures.readable(image))
            .map(TextureRead)
    }
}

fn valid_extent(n: usize, size: [i32; 2], border: i32) -> bool {
    n < LEVELS
        && border == 0
        && size
            .iter()
            .all(|&v| v >= 0 && (v as usize) <= MAX_SIZE >> n)
}

impl Image {
    fn empty(size: [usize; 2], format: Format, internal: i32) -> Self {
        Self {
            size,
            samples: 0,
            fixed_locations: true,
            format,
            internal,
            pixels: Vec::new(),
            capture: None,
            blocks: Vec::new(),
            depth: Vec::new(),
            stencil: Vec::new(),
        }
    }

    fn populate<T: Texel>(
        &mut self,
        mut read: impl FnMut(usize, usize) -> (T, Option<u8>),
    ) -> Result<(), u32> {
        let [w, h] = self.size;
        let format = self.format;
        let Some((pixels, mut stencil)) = T::storage(self) else {
            return Err(INVALID_OPERATION);
        };
        if pixels.try_reserve_exact(w * h).is_err()
            || stencil
                .as_mut()
                .is_some_and(|s| s.try_reserve_exact(w * h).is_err())
        {
            return Err(OUT_OF_MEMORY);
        }
        for y in 0..h {
            for x in 0..w {
                let (value, index) = read(x, y);
                pixels.push(value.convert(format));
                if let Some(s) = &mut stencil {
                    s.push(index.unwrap_or(0));
                }
            }
        }
        Ok(())
    }

    pub(super) fn depth_bits(&self) -> u32 {
        match self.format {
            Format::Depth(bits) => bits,
            _ => 0,
        }
    }

    pub(super) fn stencil_bits(&self) -> u32 {
        if matches!(self.internal, 0x84f9 | 0x88f0 | 0x8cad) {
            8
        } else {
            0
        }
    }

    pub(super) fn depth_format(&self) -> u32 {
        match self.format {
            Format::Depth(24) if self.stencil_bits() != 0 => 0x88f0,
            Format::Depth(24) => 0x81a6,
            Format::Depth(_) => self.internal as u32,
            _ => 0,
        }
    }

    fn resident(&self) -> bool {
        self.capture.is_some() || !self.pixels.is_empty() || !self.depth.is_empty()
    }

    pub(super) fn srgb(&self) -> bool {
        matches!(self.internal, 0x8c40..=0x8c43 | 0x8c4c..=0x8c4f)
    }

    /// Contiguous channels in an uncompressed, color-renderable image.
    pub(super) fn color_channels(&self) -> u32 {
        if !self.blocks.is_empty() {
            return 0;
        }
        self.stored_channels()
    }

    fn stored_channels(&self) -> u32 {
        match self.format {
            Format::Red => 1,
            Format::Rg => 2,
            Format::Rgb => 3,
            Format::Rgba => 4,
            _ => 0,
        }
    }
}

struct Object {
    id: u32,
    serial: u64,
    deleted: bool,
    parked: usize,
    // The first binding fixes the target for the lifetime of this name.
    target: u32,
    sampling: Sampling,
    depth_mode: Format,
    /// TEXTURE_BASE_LEVEL and TEXTURE_MAX_LEVEL.
    base_level: u32,
    max_level: u32,
    immutable: bool,
    levels: Vec<Option<Image>>,
    buffer: Option<buffer::View>,
    /// Device copy of the sampled levels, if any.
    device: core::cell::Cell<Option<crate::frame::DeviceTexture>>,
}
impl Object {
    fn new(id: u32) -> Self {
        Self {
            id,
            serial: 0,
            deleted: false,
            parked: 0,
            target: 0,
            sampling: Sampling::default(),
            depth_mode: Format::Luminance,
            base_level: 0,
            max_level: 1000,
            immutable: false,
            levels: Vec::new(),
            buffer: None,
            device: Default::default(),
        }
    }
    fn assign_target(&mut self, target: u32) {
        if self.target == 0 && target == TEXTURE_RECTANGLE {
            self.sampling = Sampling::rectangle();
        }
        self.target = target;
    }
    fn level(&self, n: usize) -> Option<&Image> {
        self.levels.get(n)?.as_ref()
    }
}
/// Only the state that can change between a successful list swap and
/// a later resolve. WGL resolves before editing or deleting the image.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ListSampler {
    Disabled,
    Texture {
        name: u32,
        serial: u64,
        sampling: Sampling,
    },
}

pub(super) struct Textures {
    pub(super) copy_error: core::cell::Cell<u32>,
    images: images::Cache,
    objects: Vec<Object>,
    samplers: Vec<Option<samplers::SamplerObject>>,
    parked_units: [u64; 80],
    pub(super) bound_samplers: [u32; 16],
    serial: u64,
    default: Object,
    current: [Option<usize>; 16],
    default_buffer: Object,
    current_buffer: [Option<usize>; 16],
    default_rect: Object,
    current_rect: [Option<usize>; 16],
    default_line: Object,
    current_line: [Option<usize>; 16],
    pub line_enabled: u16,
    default_ms: Object,
    current_ms: [Option<usize>; 16],
    pub unit: usize,
    pub enabled: u16,
    env: [Environment; 16],
}
impl Default for Textures {
    fn default() -> Self {
        Self {
            objects: Vec::new(),
            samplers: Vec::new(),
            parked_units: [0; 80],
            bound_samplers: [0; 16],
            copy_error: Default::default(),
            images: images::Cache::default(),
            serial: 0,
            default: Object::new(0),
            current: [None; 16],
            default_buffer: Object {
                target: TEXTURE_BUFFER,
                ..Object::new(0)
            },
            current_buffer: [None; 16],
            default_rect: Object {
                target: TEXTURE_RECTANGLE,
                sampling: Sampling::rectangle(),
                ..Object::new(0)
            },
            current_rect: [None; 16],
            default_line: Object {
                target: TEXTURE_1D,
                ..Object::new(0)
            },
            current_line: [None; 16],
            line_enabled: 0,
            default_ms: Object::new(0),
            current_ms: [None; 16],
            unit: 0,
            enabled: 0,
            env: [Environment::default(); 16],
        }
    }
}
impl Textures {
    pub(super) fn shareable_empty(&self) -> bool {
        self.objects.is_empty() && self.samplers.iter().all(Option::is_none)
    }

    fn active(&self) -> &Object {
        self.current[self.unit]
            .map(|i| &self.objects[i])
            .unwrap_or(&self.default)
    }
    pub fn binding(&self) -> u32 {
        self.active().id
    }
    pub fn buffer_binding(&self) -> u32 {
        self.current_buffer[self.unit].map_or(0, |i| self.objects[i].id)
    }
    pub fn rect_binding(&self) -> u32 {
        self.current_rect[self.unit].map_or(0, |i| self.objects[i].id)
    }
    pub fn line_binding(&self) -> u32 {
        self.current_line[self.unit].map_or(0, |i| self.objects[i].id)
    }
    // A deleted object can still be attached to an unbound framebuffer.
    // Keep live names before their retired generations in the sorted table.
    fn lookup(&self, id: u32) -> Result<usize, usize> {
        self.objects
            .binary_search_by_key(&(id, false), |o| (o.id, o.deleted))
    }
    pub(super) fn serial(&self, id: u32, target: u32) -> Option<u64> {
        let o = &self.objects[self.lookup(id).ok()?];
        (o.target == target).then_some(o.serial)
    }
    pub(super) fn attached(&self, serial: u64, level: usize) -> Option<&Image> {
        self.objects
            .iter()
            .find(|o| o.serial == serial)?
            .level(level)
    }
    pub(super) fn attached_mut(&mut self, serial: u64, level: usize) -> Option<&mut Image> {
        self.images.invalidate(serial);
        let object = self.objects.iter_mut().find(|o| o.serial == serial)?;
        object.device.set(None);
        object.levels.get_mut(level)?.as_mut()
    }
    pub(super) fn park_attachment(&mut self, serial: u64, add: bool) {
        if let Some(o) = self.objects.iter_mut().find(|o| o.serial == serial) {
            if add { o.parked += 1 } else { o.parked -= 1 }
        }
    }

    // Texture names may be reused and the sorted object table may move.
    // Save generations for each binding, including multisample targets.
    pub(super) fn transfer(&mut self, to: &mut Self, retiring: bool) {
        if !retiring {
            for (unit, binding) in self
                .current
                .iter_mut()
                .chain(&mut self.current_ms)
                .chain(&mut self.current_line)
                .chain(&mut self.current_rect)
                .chain(&mut self.current_buffer)
                .enumerate()
            {
                if let Some(i) = binding.take() {
                    let o = &mut self.objects[i];
                    o.parked += 1;
                    self.parked_units[unit] = o.serial;
                }
            }
        }
        // Texture zero is private. A newly joined destination may also
        // hold a registration for its own default texture. Drop that
        // registration here so it cannot consume a slot in a parked member.
        self.images.invalidate(0);
        to.images = core::mem::take(&mut self.images);
        core::mem::swap(&mut self.objects, &mut to.objects);
        core::mem::swap(&mut self.serial, &mut to.serial);
        self.transfer_samplers(to, retiring);
        for (unit, binding) in to
            .current
            .iter_mut()
            .chain(&mut to.current_ms)
            .chain(&mut to.current_line)
            .chain(&mut to.current_rect)
            .chain(&mut to.current_buffer)
            .enumerate()
        {
            let serial = core::mem::take(&mut to.parked_units[unit]);
            if serial != 0
                && let Some(i) = to.objects.iter().position(|o| o.serial == serial)
            {
                to.objects[i].parked -= 1;
                *binding = Some(i);
            }
        }
    }

    pub(super) fn release_deleted(&mut self, serial: u64, buffers: &mut crate::arrays::Buffers) {
        if let Some(i) = self
            .objects
            .iter()
            .position(|o| o.deleted && o.serial == serial && o.parked == 0)
            && !self.current.contains(&Some(i))
            && !self.current_ms.contains(&Some(i))
            && !self.current_rect.contains(&Some(i))
            && !self.current_line.contains(&Some(i))
            && !self.current_buffer.contains(&Some(i))
        {
            self.images.invalidate(serial);
            if let Some(view) = self.objects.remove(i).buffer {
                buffers.release_view(view.slot);
            }
            for j in self
                .current
                .iter_mut()
                .chain(&mut self.current_ms)
                .chain(&mut self.current_line)
                .chain(&mut self.current_rect)
                .chain(&mut self.current_buffer)
                .flatten()
            {
                if *j > i {
                    *j -= 1;
                }
            }
        }
    }
    fn insert(&mut self, id: u32) -> Result<usize, u32> {
        match self.lookup(id) {
            Ok(i) => Ok(i),
            Err(i) => {
                self.objects.try_reserve(1).map_err(|_| OUT_OF_MEMORY)?;
                self.serial = self.serial.checked_add(1).ok_or(OUT_OF_MEMORY)?;
                self.objects.insert(
                    i,
                    Object {
                        serial: self.serial,
                        ..Object::new(id)
                    },
                );
                for at in self
                    .current
                    .iter_mut()
                    .chain(&mut self.current_ms)
                    .chain(&mut self.current_line)
                    .chain(&mut self.current_rect)
                    .chain(&mut self.current_buffer)
                    .flatten()
                {
                    if *at >= i {
                        *at += 1
                    }
                }
                Ok(i)
            }
        }
    }
    pub fn simple_environment(&self) -> bool {
        self.fixed_mask() == 0 || self.fixed_mask() == 1 && self.env[0].mode != COMBINE
    }

    pub fn fixed_mask(&self) -> u16 {
        (self.enabled | self.line_enabled) & ((1 << FIXED_UNITS) - 1)
    }

    // Fixed-function texturing selects the highest-priority enabled
    // target. A GLSL sampler selects its target by type instead.
    pub fn fixed_line(&self, unit: usize) -> bool {
        self.line_enabled & !self.enabled & (1 << unit) != 0
    }

    pub fn fixed_sampler(&self, unit: usize) -> Option<Sampler<'_>> {
        self.sampler_at(TextureUnit::ordinary(unit, self.fixed_line(unit)))
    }

    /// Incomplete units pass their incoming color through unchanged.
    pub fn stages(&self) -> impl Iterator<Item = (usize, Sampler<'_>)> {
        let mut mask = self.fixed_mask();
        core::iter::from_fn(move || {
            while mask != 0 {
                let unit = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if let Some(s) = self.fixed_sampler(unit) {
                    return Some((unit, s));
                }
            }
            None
        })
    }

    pub fn sampler(&self) -> Option<Sampler<'_>> {
        self.fixed_sampler(0)
    }
    fn explicit_level(&self, unit: impl Into<TextureUnit>, level: i32) -> Option<&Image> {
        let sampler = self.sampler_at(unit)?;
        let level = level as usize;
        if level > sampler.last {
            return None;
        }
        sampler.level(level)
    }

    pub(crate) fn explicit_size(&self, unit: impl Into<TextureUnit>, level: i32) -> [usize; 2] {
        self.explicit_level(unit, level)
            .map_or([0; 2], |im| im.size)
    }

    pub(crate) fn fetch_level(
        &self,
        unit: impl Into<TextureUnit>,
        [x, y]: [i32; 2],
        level: i32,
    ) -> Option<Rgba> {
        let im = self.explicit_level(unit, level)?;
        if x as usize >= im.size[0] || y as usize >= im.size[1] {
            return None;
        }
        if im.depth_bits() != 0 {
            return Some([im.depth[y as usize * im.size[0] + x as usize], 0., 0., 1.]);
        }
        Some(im.fetch([CLAMP; 2], x, y))
    }
    pub(super) fn list_texture<'a>(
        &'a self,
        coords: &'a [[u32; 2]],
    ) -> Option<crate::ListTexture<'a>> {
        // The list cache stores unprojected ST coordinates and
        // snapshots only 2D bindings. Use ordinary draws for 1D.
        if self.fixed_line(0) {
            return None;
        }
        let s = self.sampler()?;
        if s.env.mode != MODULATE
            || !s.state.default_lod()
            || !matches!(s.state.min, NEAREST | LINEAR | 0x2700..=0x2703)
            || s.state.compare
            || s.base.srgb()
            || s.base.color_channels() == 0
            || !s.state.wrap.iter().all(|&w| matches!(w, REPEAT | EDGE))
            || !s.base.size.iter().all(|n| (1..=256).contains(n))
        {
            return None;
        }
        let mut levels: [&[[u8; 4]]; 9] = [&[]; 9];
        for (i, dst) in levels.get_mut(..=s.last)?.iter_mut().enumerate() {
            let im = s.level(i)?;
            if im.color_channels() == 0 || im.colors().len() != im.size[0] * im.size[1] {
                return None;
            }
            *dst = im.colors();
        }
        Some(crate::ListTexture {
            cache: &self.images,
            serial: s.obj.serial,
            size: s.base.size,
            levels,
            coords,
            linear: s.state.min & 1 != 0,
            mag_linear: s.state.mag == LINEAR,
            mip_linear: (s.state.min >= 0x2700).then_some(s.state.min & 2 != 0),
            clamp: s.state.wrap.map(|w| w == EDGE),
        })
    }
    pub fn sampler_at(&self, target: impl Into<TextureUnit>) -> Option<Sampler<'_>> {
        let TextureUnit { unit, target } = target.into();
        let (bindings, default) = match target {
            TEXTURE_1D => (&self.current_line, &self.default_line),
            TEXTURE_RECTANGLE => (&self.current_rect, &self.default_rect),
            _ => (&self.current, &self.default),
        };
        let obj = bindings.get(unit)?.map_or(default, |i| &self.objects[i]);
        let (first, max) = obj.level_range()?;
        let base = obj.level(first)?;
        // The current render target temporarily owns the attached pixels.
        // Never sample a feedback loop through an empty backing vector.
        if !base.resident() {
            return None;
        }
        let [w, h] = base.size;
        let state = self.effective(unit, obj);
        if target == TEXTURE_RECTANGLE && !state.valid_rectangle() {
            return None;
        }
        let last = if state.min >= 0x2700 {
            (w.max(h).ilog2() as usize).min(max - first)
        } else {
            0
        };
        for n in 1..=last {
            let im = obj.level(first + n)?;
            if !im.resident()
                || im.size != [(w >> n).max(1), (h >> n).max(1)]
                || im.format != base.format
                || im.stencil_bits() != base.stencil_bits()
                || im.srgb() != base.srgb()
                || ((!base.blocks.is_empty() || !im.blocks.is_empty())
                    && im.internal != base.internal)
            {
                return None;
            }
        }
        Some(Sampler {
            textures: self,
            obj,
            state,
            env: &self.env[unit],
            base,
            first,
            last,
        })
    }
}

impl Context {
    pub(crate) fn list_sampler(&self) -> ListSampler {
        if self.textures.fixed_mask() == 0 {
            return ListSampler::Disabled;
        }
        let t = &self.textures;
        let obj = t.current[0].map_or(&t.default, |i| &t.objects[i]);
        ListSampler::Texture {
            name: obj.id,
            serial: obj.serial,
            sampling: *t.effective(0, obj),
        }
    }

    pub(crate) fn editing_sampler(&self, sampler: ListSampler) -> bool {
        matches!(sampler, ListSampler::Texture { serial, .. }
            if self.textures.active().serial == serial)
    }

    /// The replay closure only draws. It cannot change the object table.
    /// Look up the generation again because creating names can move entries.
    pub(crate) fn replay_with_sampler(
        &mut self,
        sampler: ListSampler,
        draw: impl FnOnce(&mut Context),
    ) {
        let enabled = self.textures.enabled;
        let ListSampler::Texture {
            name,
            serial,
            sampling,
        } = sampler
        else {
            let lines = core::mem::take(&mut self.textures.line_enabled);
            self.textures.enabled = 0;
            draw(self);
            self.textures.enabled = enabled;
            self.textures.line_enabled = lines;
            return;
        };
        let t = &mut self.textures;
        let binding = if name == 0 {
            None
        } else if let Some(i) = t
            .objects
            .iter()
            .position(|o| o.id == name && o.serial == serial)
        {
            Some(i)
        } else {
            // A caller bypassed the edit barrier. Never sample a reused name.
            return self.error(INVALID_OPERATION);
        };
        let previous = core::mem::replace(&mut t.current[0], binding);
        let obj = match binding {
            Some(i) => &mut t.objects[i],
            None => &mut t.default,
        };
        let live = core::mem::replace(&mut obj.sampling, sampling);
        let bound = core::mem::take(&mut t.bound_samplers[0]);
        let lines = core::mem::take(&mut self.textures.line_enabled);
        self.textures.enabled = 1;
        draw(self);
        self.textures.enabled = enabled;
        self.textures.line_enabled = lines;
        let t = &mut self.textures;
        let obj = match binding {
            Some(i) => &mut t.objects[i],
            None => &mut t.default,
        };
        obj.sampling = live;
        t.bound_samplers[0] = bound;
        t.current[0] = previous;
    }

    pub fn gen_textures(&mut self, count: usize, emit: impl FnMut(usize, u32)) {
        self.reserve_textures(0, count, emit);
    }

    fn reserve_textures(&mut self, target: u32, count: usize, mut emit: impl FnMut(usize, u32)) {
        if !self.outside() {
            return;
        }
        let t = &mut self.textures;
        if count > (u32::MAX as usize).saturating_sub(t.objects.len())
            || t.serial.checked_add(count as u64).is_none()
            || t.objects.try_reserve(count).is_err()
        {
            return self.error(OUT_OF_MEMORY);
        }
        let mut id = 0u32;
        for i in 0..count {
            loop {
                let Some(next) = id.checked_add(1) else {
                    return self.error(OUT_OF_MEMORY);
                };
                id = next;
                if t.lookup(id).is_err() {
                    break;
                }
            }
            match t.insert(id) {
                Ok(index) => t.objects[index].assign_target(target),
                Err(e) => return self.error(e),
            }
            emit(i, id);
        }
    }
    pub fn is_texture(&mut self, id: u32) -> bool {
        if !self.outside() {
            return false;
        }
        let t = &self.textures;
        t.lookup(id).is_ok_and(|i| t.objects[i].target != 0)
    }
    pub fn delete_texture(&mut self, id: u32) {
        if !self.outside() {
            return;
        }
        let t = &mut self.textures;
        if let Ok(i) = t.lookup(id) {
            let serial = t.objects[i].serial;
            t.images.invalidate(serial);
            t.objects[i].deleted = true;
            for binding in t
                .current
                .iter_mut()
                .chain(&mut t.current_ms)
                .chain(&mut t.current_line)
                .chain(&mut t.current_rect)
                .chain(&mut t.current_buffer)
            {
                if *binding == Some(i) {
                    *binding = None;
                }
            }
            self.detach_texture(serial);
        }
    }
    pub(super) fn bind_texture(&mut self, target: u32, id: u32) {
        if !matches!(
            target,
            TEXTURE_1D | TEXTURE_RECTANGLE | TEXTURE_2D | TEXTURE_2D_MULTISAMPLE | TEXTURE_BUFFER
        ) {
            return self.error(INVALID_ENUM);
        }
        let t = &mut self.textures;
        let binding = if id == 0 {
            None
        } else {
            let i = match t.insert(id) {
                Ok(i) => i,
                Err(e) => return self.error(e),
            };
            if t.objects[i].target != 0 && t.objects[i].target != target {
                return self.error(INVALID_OPERATION);
            }
            t.objects[i].assign_target(target);
            Some(i)
        };
        self.bind_slot(target, binding);
    }

    pub(super) fn collect_textures(&mut self) {
        for i in (0..self.textures.objects.len()).rev() {
            let o = &self.textures.objects[i];
            if o.deleted && o.parked == 0 {
                self.release_texture(o.serial);
            }
        }
    }
    pub(super) fn parameter(&mut self, target: u32, pname: u32, value: u32) {
        self.set_texture_value(target, pname, SamplerValue::Integer(value as i32));
    }

    pub(super) fn texture_sampling(&mut self, target: u32, key: u32, value: SamplerValue) {
        self.set_texture_value(target, key, value);
    }

    pub fn set_texture_value(&mut self, target: impl Into<Texture>, key: u32, value: SamplerValue) {
        let target = target.into();
        let Some(slot) = self.texture_slot(target, None) else {
            return;
        };
        if slot.target == TEXTURE_BUFFER {
            return self.error(match target {
                Texture::Named(_) => INVALID_OPERATION,
                Texture::Bound(_) => INVALID_ENUM,
            });
        }
        if slot.target == TEXTURE_RECTANGLE
            && matches!(
                (key, value.integers()[0] as u32),
                (0x2802 | 0x2803 | 0x8072, REPEAT | MIRROR)
                    | (0x2801, 0x2700..=0x2703)
                    | (0x813c, 1..)
            )
        {
            return self.error(INVALID_ENUM);
        }
        if matches!(key, 0x813c | 0x813d) {
            let level = value.integers()[0];
            if level < 0 {
                return self.error(INVALID_VALUE);
            }
            if slot.target == TEXTURE_2D_MULTISAMPLE && key == 0x813c && level != 0 {
                return self.error(INVALID_OPERATION);
            }
            // Changing the level range invalidates the device copy.
            let t = self.textures.edit(slot);
            if key == 0x813c {
                t.base_level = level as u32;
            } else {
                t.max_level = level as u32;
            }
            return;
        }
        let t = self.textures.object_mut(slot);
        if key == 0x884b {
            t.depth_mode = match value.integers()[0] {
                0x1903 => Format::Red,
                0x1909 => Format::Luminance,
                0x1906 => Format::Alpha,
                0x8049 => Format::Intensity,
                _ => return self.error(INVALID_ENUM),
            };
        } else if slot.target == TEXTURE_2D_MULTISAMPLE && t.sampling.get(key).is_some() {
            self.error(INVALID_OPERATION);
        } else if let Err(e) = t.sampling.set(key, value) {
            self.error(e);
        }
    }

    pub fn texture_parameter(&mut self, target: u32, pname: u32) -> Option<i32> {
        self.texture_value(target, pname).map(|p| p.integers()[0])
    }

    pub fn texture_value(
        &mut self,
        target: impl Into<Texture>,
        pname: u32,
    ) -> Option<SamplerValue> {
        let target = target.into();
        let slot = self.texture_slot(target, None)?;
        if slot.target == TEXTURE_BUFFER {
            self.error(match target {
                Texture::Named(_) => INVALID_OPERATION,
                Texture::Bound(_) => INVALID_ENUM,
            });
            return None;
        }
        let t = self.textures.object(slot);
        let value = match pname {
            0x1006 => slot.target,
            0x912f => u32::from(t.immutable),
            0x82df => {
                if t.immutable {
                    t.levels.len() as u32
                } else {
                    0
                }
            }
            0x884b => match t.depth_mode {
                Format::Red => 0x1903,
                Format::Alpha => 0x1906,
                Format::Intensity => 0x8049,
                _ => 0x1909,
            },
            0x813c => t.base_level,
            0x813d => t.max_level,
            _ => {
                let result = t.sampling.get(pname);
                if result.is_none() {
                    self.error(INVALID_ENUM);
                }
                return result;
            }
        };
        Some(SamplerValue::Integer(value as i32))
    }

    pub(super) fn environment(&mut self, target: u32, name: u32, value: SamplerValue) {
        if target != 0x2300 {
            return self.error(INVALID_ENUM);
        }
        if let Err(code) = self.textures.env[self.textures.unit].set(name, value) {
            self.error(code);
        }
    }

    pub fn texture_environment(&mut self, target: u32, name: u32) -> Option<SamplerValue> {
        if !self.outside() {
            return None;
        }
        if target == 0x2300
            && let Some(value) = self.textures.env[self.textures.unit].get(name)
        {
            return Some(value);
        }
        self.error(INVALID_ENUM);
        None
    }
    // Pixel callbacks run only after validating the extent and destination.
    // They supply individual texels so row padding need not be initialized.
    pub fn image(
        &mut self,
        target: u32,
        level: i32,
        internal: i32,
        size: [i32; 2],
        border: i32,
        mut read: impl FnMut(usize, usize) -> [u8; 4],
    ) {
        self.define(target, level, internal, size, border, |x, y| {
            (read(x, y), None)
        });
    }

    fn define<T: Texel>(
        &mut self,
        target: u32,
        level: i32,
        internal: i32,
        size: [i32; 2],
        border: i32,
        read: impl FnMut(usize, usize) -> (T, Option<u8>),
    ) {
        // Image data requires an owned snapshot for display list replay.
        // Do not change the live texture while compiling an unsupported list.
        if self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        let Some(slot) = self.ordinary_slot(target.into()) else {
            return;
        };
        if self.textures.object(slot).immutable {
            return self.error(INVALID_OPERATION);
        }
        let n = level as usize;
        let Some(format) = Format::new(internal) else {
            return self.error(INVALID_VALUE);
        };
        if !valid_extent(n, size, border)
            || slot.target == TEXTURE_RECTANGLE && n != 0
            || slot.target == TEXTURE_1D && size[1] != 1
        {
            return self.error(INVALID_VALUE);
        }
        let [w, h] = size.map(|v| v as usize);
        let mut image = Image::empty([w, h], format, internal);
        if let Err(code) = image.populate(read) {
            return self.error(code);
        }
        self.replace_level(slot, n, image);
    }

    fn replace_level(&mut self, slot: objects::Slot, n: usize, image: Image) {
        let levels = &mut self.textures.edit(slot).levels;
        if n >= levels.len() {
            if levels.try_reserve(n + 1 - levels.len()).is_err() {
                return self.error(OUT_OF_MEMORY);
            }
            levels.resize_with(n + 1, || None);
        }
        levels[n] = (!image.size.contains(&0)).then_some(image);
    }
    /// Rebuild descendants within the effective mip level range.
    pub fn generate_mipmap(&mut self, window: &mut Surface, target: impl Into<Texture>) {
        if self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        let target = target.into();
        let Some(slot) = self.ordinary_slot(target) else {
            return;
        };
        if slot.target == TEXTURE_RECTANGLE {
            return self.error(match target {
                Texture::Bound(_) => INVALID_ENUM,
                Texture::Named(_) => INVALID_OPERATION,
            });
        }
        let object = self.textures.edit(slot);
        let Some((first, max)) = object.level_range() else {
            return;
        };
        let Some(base) = object.level(first) else {
            return;
        };
        if !base.blocks.is_empty() {
            return self.error(INVALID_OPERATION);
        }
        let [w, h] = base.size;
        let count = (w.max(h).ilog2() as usize).min(max - first);
        // Reserve all slots and replace the old chain only on success.
        let levels = &mut object.levels;
        let mut chain: Vec<Image> = Vec::new();
        if chain.try_reserve_exact(count).is_err()
            || levels
                .try_reserve((first + count + 1).saturating_sub(levels.len()))
                .is_err()
        {
            return self.error(OUT_OF_MEMORY);
        }
        let Some(base) = levels[first].as_mut() else {
            return;
        };
        if let Err(code) = base.resolve_copy() {
            return self.error(code);
        }
        for _ in 0..count {
            let from = chain.last().unwrap_or(base);
            let size = from.size.map(|n| (n / 2).max(1));
            let len = size[0] * size[1];
            if from.depth_bits() != 0 {
                let Some(image) = from.reduce_depth(size) else {
                    return self.error(OUT_OF_MEMORY);
                };
                chain.push(image);
                continue;
            }
            let mut pixels = Vec::new();
            if pixels.try_reserve_exact(len).is_err() {
                return self.error(OUT_OF_MEMORY);
            }
            pixels.resize(len, [0; 4]);
            if window
                .coverage
                .reduce_rgba(from.size, &from.pixels, &mut pixels, from.srgb())
                .is_none()
            {
                return self.error(INVALID_OPERATION);
            }
            chain.push(Image {
                pixels,
                ..Image::empty(size, from.format, from.internal)
            });
        }
        if levels.len() <= first + count {
            levels.resize_with(first + count + 1, || None);
        }
        for (slot, image) in levels[first + 1..].iter_mut().zip(chain) {
            *slot = Some(image);
        }
    }

    pub fn sub_image(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        offset: [i32; 2],
        size: [i32; 2],
        mut read: impl FnMut(usize, usize) -> [u8; 4],
    ) {
        self.update(target, level, offset, size, |x, y| (read(x, y), None));
    }

    fn update<T: Texel>(
        &mut self,
        target: impl Into<Texture>,
        level: i32,
        offset: [i32; 2],
        size: [i32; 2],
        read: impl FnMut(usize, usize) -> (T, Option<u8>),
    ) {
        if self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        self.write_region(target.into(), level, offset, size, read);
    }

    fn write_region<T: Texel>(
        &mut self,
        target: Texture,
        level: i32,
        offset: [i32; 2],
        size: [i32; 2],
        mut read: impl FnMut(usize, usize) -> (T, Option<u8>),
    ) {
        let Some(slot) = self.ordinary_slot(target) else {
            return;
        };
        if level as usize >= LEVELS
            || slot.target == TEXTURE_RECTANGLE && level != 0
            || offset.iter().chain(&size).any(|&n| n < 0)
            || slot.target == TEXTURE_1D && (offset[1] != 0 || size[1] != 1)
        {
            return self.error(INVALID_VALUE);
        }
        let Some(Some(im)) = self.textures.edit(slot).levels.get_mut(level as usize) else {
            return self.error(INVALID_OPERATION);
        };
        let [x, y] = offset.map(|i| i as usize);
        let [w, h] = size.map(|i| i as usize);
        if !im.blocks.is_empty() {
            return self.error(INVALID_OPERATION);
        }
        if !im.resident() || im.stencil_bits() != 0 && im.stencil.is_empty() {
            // A copy from this same attached image would alias its source.
            return self.error(INVALID_OPERATION);
        }
        if x + w > im.size[0] || y + h > im.size[1] {
            return self.error(INVALID_VALUE);
        }
        if let Err(code) = im.resolve_copy() {
            return self.error(code);
        }
        let (stride, format) = (im.size[0], im.format);
        let Some((pixels, mut stencil)) = T::storage(im) else {
            return self.error(INVALID_OPERATION);
        };
        for row in 0..h {
            for col in 0..w {
                let at = (y + row) * stride + x + col;
                let (value, index) = read(col, row);
                pixels[at] = value.convert(format);
                if let (Some(s), Some(index)) = (&mut stencil, index) {
                    s[at] = index;
                }
            }
        }
    }
}

pub(super) struct Sampler<'a> {
    textures: &'a Textures,
    obj: &'a Object,
    state: &'a Sampling,
    base: &'a Image,
    /// The base level; `last` counts levels above it.
    first: usize,
    last: usize,
    env: &'a Environment,
}
#[inline]
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    F4::from(a).mix(F4::from(b), F4::splat(t)).array()
}
#[inline]
fn floor(v: f32) -> i32 {
    let i = v as i32;
    i.saturating_sub((v < i as f32) as i32)
}
impl Image {
    #[inline]
    fn address(&self, wrap: [u32; 2], x: i32, y: i32) -> Option<usize> {
        let mut at = 0;
        for (i, c) in [x, y].into_iter().enumerate().rev() {
            let n = self.size[i];
            let j = match wrap[i] {
                REPEAT if n.is_power_of_two() => (c as usize) & (n - 1),
                REPEAT => c.rem_euclid(n as i32) as usize,
                MIRROR => {
                    let k = c.rem_euclid(2 * n as i32) as usize;
                    k.min(2 * n - 1 - k)
                }
                // GL 4.6 table 8.20 reflects each integer tap about
                // the edge between -1 and 0, then limits it to the image.
                MIRROR_EDGE => (c.max(-1 - c) as usize).min(n - 1),
                CLAMP | BORDER if c as usize >= n => return None,
                _ => c.clamp(0, n as i32 - 1) as usize,
            };
            at = at * n + j;
        }
        Some(at)
    }
    #[inline]
    fn encoded(&self, wrap: [u32; 2], x: i32, y: i32) -> [u8; 4] {
        self.address(wrap, x, y)
            .map_or([0; 4], |at| self.colors()[at])
    }
    #[inline]
    fn fetch(&self, wrap: [u32; 2], x: i32, y: i32) -> Rgba {
        self.address(wrap, x, y)
            .map_or([0.; 4], |at| self.texel(at))
    }
    #[inline]
    fn color_border(&self, color: Rgba) -> Rgba {
        let min = if self.signed_rgtc() { -1. } else { 0. };
        self.format.expand(color.map(|v| v.clamp(min, 1.)), 0., 1.)
    }

    #[inline]
    fn texel(&self, at: usize) -> Rgba {
        if self.depth_bits() != 0 {
            [self.depth[at]; 4]
        } else if self.rgtc() {
            let word = u32::from_le_bytes(self.colors()[at]);
            if self.signed_rgtc() {
                crate::rgtc::unpack_bc_snorm(word)
            } else {
                crate::rgtc::unpack_rg16(word)
            }
        } else if self.srgb() {
            crate::srgb::rgba(self.colors()[at])
        } else {
            F4::rgba(self.colors()[at]).array()
        }
    }
    #[inline]
    fn sample(
        &self,
        state: &Sampling,
        uv: [f32; 2],
        linear: bool,
        compare: Option<(u32, f32)>,
    ) -> Rgba {
        // Each tap passes or fails independently. Filtering the depth and
        // then making one comparison loses fractional shadow coverage.
        let wrap = state.wrap;
        let tap = |wrap, x, y| {
            let value = if let Some(at) = self.address(wrap, x, y) {
                self.texel(at)
            } else {
                let color = state.border.floats();
                match self.depth_bits() {
                    32 => color,
                    0 => self.color_border(color),
                    _ => color.map(|v| v.clamp(0., 1.)),
                }
            };
            if let Some((function, reference)) = compare {
                [if crate::raster::compare(function, reference, value[0]) {
                    1.
                } else {
                    0.
                }; 4]
            } else {
                value
            }
        };
        let [x, y] = core::array::from_fn(|i| {
            let v = uv[i] * self.size[i] as f32;
            let n = self.size[i] as f32;
            match wrap[i] {
                REPEAT | MIRROR | BORDER => v,
                MIRROR_EDGE => v.clamp(-n, n),
                _ => v.clamp(0., n),
            }
        });
        if !linear {
            return tap(
                wrap.map(|w| if w == CLAMP { EDGE } else { w }),
                floor(x),
                floor(y),
            );
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (i, j) = (floor(x), floor(y));
        let fx = F4::splat(x - i as f32);
        let fy = F4::splat(y - j as f32);
        let [w, h] = self.size;
        // Address each axis once for all four taps. GL_CLAMP can read
        // transparent border texels and retains the general fetch path.
        let pair = |c: i32, n: usize, mode: u32| {
            let next = c.saturating_add(1);
            if mode == REPEAT {
                if n.is_power_of_two() {
                    [c as usize & (n - 1), next as usize & (n - 1)]
                } else {
                    [
                        c.rem_euclid(n as i32) as usize,
                        next.rem_euclid(n as i32) as usize,
                    ]
                }
            } else {
                [
                    c.clamp(0, n as i32 - 1) as usize,
                    next.clamp(0, n as i32 - 1) as usize,
                ]
            }
        };
        let row = |k: i32| {
            let l = F4::from(tap(wrap, i, k));
            let r = F4::from(tap(wrap, i.saturating_add(1), k));
            l.mix(r, fx)
        };
        if self.srgb()
            || self.rgtc()
            || self.depth_bits() != 0
            || (!matches!(wrap[0], REPEAT | EDGE) && i as usize >= w - 1)
            || (!matches!(wrap[1], REPEAT | EDGE) && j as usize >= h - 1)
        {
            return row(j).mix(row(j.saturating_add(1)), fy).array();
        }
        let [l, r] = pair(i, w, wrap[0]);
        let [t, b] = pair(j, h, wrap[1]);
        let scan = |k: usize| {
            let a = F4::rgba(self.colors()[k * w + l]);
            let b = F4::rgba(self.colors()[k * w + r]);
            a.mix(b, fx)
        };
        scan(t).mix(scan(b), fy).array()
    }
    #[inline]
    fn sample_bilinear_pot(&self, uv: [f32; 2]) -> F4 {
        let [w, h] = self.size;
        let x = uv[0] * w as f32 - 0.5;
        let y = uv[1] * h as f32 - 0.5;
        let ix = floor(x);
        let iy = floor(y);
        let fx = F4::splat(x - ix as f32);
        let fy = F4::splat(y - iy as f32);
        let wm = w - 1;
        let hm = h - 1;
        let w_shift = w.trailing_zeros();
        let l = ix as usize & wm;
        let r = ix.saturating_add(1) as usize & wm;
        let t = (iy as usize & hm) << w_shift;
        let b = (iy.saturating_add(1) as usize & hm) << w_shift;
        let pixels = self.colors();
        let top = F4::rgba(pixels[t + l]).mix(F4::rgba(pixels[t + r]), fx);
        let bot = F4::rgba(pixels[b + l]).mix(F4::rgba(pixels[b + r]), fx);
        top.mix(bot, fy)
    }

    #[inline]
    pub(crate) fn sample_bilinear_pot4(&self, u: F4, v: F4) -> [F4; 4] {
        let [w, h] = self.size;
        let half = F4::splat(0.5);
        let x = u * F4::splat(w as f32) - half;
        let y = v * F4::splat(h as f32) - half;
        if let (Some((ix, fx_v)), Some((iy, fy_v))) = (x.floor_checked(), y.floor_checked()) {
            let wm = w - 1;
            let hm = h - 1;
            let w_shift = w.trailing_zeros();
            let pixels = self.colors();
            let fxa = fx_v.array();
            let fya = fy_v.array();
            let sample_lane = |k: usize| {
                let l = ix[k] as usize & wm;
                let r = ix[k].saturating_add(1) as usize & wm;
                let t = (iy[k] as usize & hm) << w_shift;
                let b = (iy[k].saturating_add(1) as usize & hm) << w_shift;
                let fx = F4::splat(fxa[k]);
                let fy = F4::splat(fya[k]);
                let top = F4::rgba(pixels[t + l]).mix(F4::rgba(pixels[t + r]), fx);
                let bot = F4::rgba(pixels[b + l]).mix(F4::rgba(pixels[b + r]), fx);
                top.mix(bot, fy)
            };
            let p0 = sample_lane(0);
            let p1 = sample_lane(1);
            let p2 = sample_lane(2);
            let p3 = sample_lane(3);
            return F4::transpose4(p0, p1, p2, p3);
        }
        let ua = u.array();
        let va = v.array();
        let p0 = self.sample_bilinear_pot([ua[0], va[0]]);
        let p1 = self.sample_bilinear_pot([ua[1], va[1]]);
        let p2 = self.sample_bilinear_pot([ua[2], va[2]]);
        let p3 = self.sample_bilinear_pot([ua[3], va[3]]);
        F4::transpose4(p0, p1, p2, p3)
    }

    #[inline]
    pub(crate) fn sample_nearest_pot4(&self, u: F4, v: F4) -> [F4; 4] {
        let [w, h] = self.size;
        let x = u * F4::splat(w as f32);
        let y = v * F4::splat(h as f32);
        let wm = w - 1;
        let hm = h - 1;
        let w_shift = w.trailing_zeros();
        let pixels = self.colors();
        if let (Some((ix, _)), Some((iy, _))) = (x.floor_checked(), y.floor_checked()) {
            let p0 = F4::rgba(pixels[((iy[0] as usize & hm) << w_shift) + (ix[0] as usize & wm)]);
            let p1 = F4::rgba(pixels[((iy[1] as usize & hm) << w_shift) + (ix[1] as usize & wm)]);
            let p2 = F4::rgba(pixels[((iy[2] as usize & hm) << w_shift) + (ix[2] as usize & wm)]);
            let p3 = F4::rgba(pixels[((iy[3] as usize & hm) << w_shift) + (ix[3] as usize & wm)]);
            return F4::transpose4(p0, p1, p2, p3);
        }
        let xa = x.array();
        let ya = y.array();
        let lane = |k: usize| {
            let i = floor(xa[k]) as usize & wm;
            let j = (floor(ya[k]) as usize & hm) << w_shift;
            F4::rgba(pixels[j + i])
        };
        F4::transpose4(lane(0), lane(1), lane(2), lane(3))
    }
}
impl<'a> Sampler<'a> {
    /// Level `i` above the base level.
    fn level(&self, i: usize) -> Option<&'a Image> {
        self.textures.readable(self.obj.level(self.first + i)?)
    }
    pub fn device_tile(
        &self,
        coverage: &mut crate::CoverageSource,
        screen: [[f32; 2]; 3],
        uv: [[f32; 2]; 3],
        inverse: [f32; 3],
        usage: SampleUse,
        precise: bool,
    ) -> Option<crate::Shaded> {
        let uv = if self.obj.target == TEXTURE_1D {
            uv.map(|[s, _]| [s, 0.5])
        } else if self.obj.target == TEXTURE_RECTANGLE {
            let [w, h] = self.size();
            uv.map(|[s, t]| [s / w, t / h])
        } else {
            uv
        };
        let primary = match usage {
            SampleUse::Fixed(_) if self.env.mode == COMBINE => return None,
            SampleUse::Fixed(color) => Some(color),
            _ => None,
        };
        let scale = |[w, h]: [f32; 2]| uv.map(|[u, v]| [u * w, v * h]);
        let rho2 = if self.last == 0 && self.state.min == self.state.mag {
            0.
        } else {
            coverage.footprint(screen, scale(self.size()), inverse)?
        };
        let (linear, base, fraction) = self.selection(rho2);
        let depth = self.base.depth_bits() != 0;
        let shadow = matches!(usage, SampleUse::Shadow { .. });
        // The coverage tile transport accepts only byte colors. A
        // retained frame can use a higher-precision sampler directly.
        if self.base.rgtc() || self.state.wrap.contains(&BORDER) || (shadow && !depth) {
            return None;
        }
        if depth {
            // Each byte is part of one float. Only point reads preserve
            // the bits. A shadow comparison must also precede mip mixing.
            if linear || shadow != self.state.compare || shadow && fraction != 0. {
                return None;
            }
            if let Some(color) = primary
                && (self.env.mode != MODULATE
                    || color != [1.; 4]
                    || self.obj.depth_mode == Format::Alpha)
            {
                return None;
            }
        }
        // Filtering a quantized intermediate would lose precision.
        if linear
            && (self.base.srgb() || precise || fraction != 0. || self.state.wrap.contains(&CLAMP))
        {
            return None;
        }
        if (self.base.srgb() || linear || precise || fraction != 0.)
            && let Some(color) = primary
        {
            let identity = match self.env.mode {
                REPLACE => self.base.format == Format::Rgba,
                MODULATE => color == [1.; 4],
                _ => false,
            };
            if !identity {
                return None;
            }
        }
        let wrap = self.state.wrap.map(|v| if v == CLAMP { EDGE } else { v });
        let mut sample = |i| {
            let image = self.level(i)?;
            let coords = scale(image.size.map(|v| v as f32));
            let sampled = coverage.mapped_level(screen, coords, inverse, linear, i != 0, |x, y| {
                if depth {
                    return image.depth[image.address(wrap, x, y).unwrap()].to_bits();
                }
                if image.srgb() {
                    let [r, g, b, a] = image.encoded(wrap, x, y);
                    return u32::from_be_bytes([a, r, g, b]);
                }
                let tex = image.fetch(wrap, x, y);
                crate::raster::pack_rgba(primary.map_or(tex, |color| self.combine(tex, color)))
            });
            if !image.blocks.is_empty() && i == 0 && !linear && fraction == 0. {
                coverage.report_block_sampling(&sampled);
            }
            if depth {
                // A shadow instruction needs the original scalar. Its
                // interpolated reference is available in the fragment VM.
                let mode = if shadow {
                    Format::Intensity
                } else {
                    self.obj.depth_mode
                };
                sampled.map(|tile| tile.depth(DepthView(mode)))
            } else if image.srgb() {
                if i == 0 && fraction == 0. {
                    coverage.report_srgb_sampling(&sampled);
                }
                sampled.map(crate::Shaded::srgb)
            } else {
                sampled
            }
        };
        let result = sample(base).and_then(|first| {
            if fraction == 0. {
                Some(first)
            } else {
                first.between(sample(base + 1)?, fraction)
            }
        });
        if depth {
            coverage.report_depth_sampling(shadow, &result);
        }
        result
    }

    #[inline]
    pub fn size(&self) -> [f32; 2] {
        self.base.size.map(|v| v as f32)
    }
    #[inline]
    pub fn needs_footprint(&self) -> bool {
        self.last != 0 || self.state.min != self.state.mag
    }
    #[inline]
    pub fn uses_reference(&self) -> bool {
        self.state.compare && self.base.depth_bits() != 0
    }

    /// Returns `(image, linear, env_mode)` when the sampler supports direct
    /// 4-wide power-of-two `REPEAT` sampling under `MODULATE` or `REPLACE`.
    #[inline]
    pub(crate) fn fast_pot_env(&self) -> Option<(&'a Image, bool, u32)> {
        if self.needs_footprint()
            || self.base.depth_bits() != 0
            || self.base.srgb()
            || self.base.rgtc()
            || self.obj.target == TEXTURE_1D
            || self.state.wrap != [REPEAT, REPEAT]
            || !matches!(self.env.mode, MODULATE | REPLACE)
            || self.base.format == Format::Alpha
        {
            return None;
        }
        let im = self.level(0)?;
        if !im.size[0].is_power_of_two() || !im.size[1].is_power_of_two() {
            return None;
        }
        Some((im, self.state.mag & 1 != 0, self.env.mode))
    }
    #[inline]
    pub fn apply(&self, uv: [f32; 2], rho2: f32, color: Rgba, reference: f32) -> Rgba {
        self.combine(self.fixed_texel(uv, rho2, reference), color)
    }

    fn fixed_format(&self) -> Format {
        if self.base.depth_bits() != 0 {
            self.obj.depth_mode
        } else {
            self.base.format
        }
    }

    #[inline]
    pub fn fixed_texel(&self, uv: [f32; 2], rho2: f32, reference: f32) -> Rgba {
        let uv = if self.obj.target == TEXTURE_1D {
            [uv[0], 0.5]
        } else {
            uv
        };
        let mut tex = if self.base.depth_bits() == 0 {
            self.lookup(uv, rho2)
        } else {
            self.shadow(uv, rho2, reference, false)
        };
        // Conventional texture source RGB is zero for an alpha image,
        // including when another unit explicitly selects this source.
        if self.fixed_format() == Format::Alpha {
            tex[..3].fill(0.);
        }
        tex
    }

    pub fn stage(
        &self,
        unit: usize,
        samples: &[Rgba; FIXED_UNITS],
        primary: Rgba,
        previous: Rgba,
    ) -> Rgba {
        if self.env.mode == COMBINE {
            self.env.evaluate(unit, samples, primary, previous)
        } else {
            self.combine(samples[unit], previous)
        }
    }

    #[inline]
    fn combine(&self, tex: Rgba, mut color: Rgba) -> Rgba {
        let fmt = self.fixed_format();
        if self.env.mode == MODULATE && fmt == Format::Rgba {
            return (F4::from(color) * F4::from(tex)).array();
        }
        if fmt != Format::Alpha {
            for i in 0..3 {
                color[i] = match self.env.mode {
                    REPLACE => tex[i],
                    ADD => (color[i] + tex[i]).clamp(0., 1.),
                    DECAL => color[i] + (tex[i] - color[i]) * tex[3],
                    BLEND => color[i] * (1. - tex[i]) + self.env.color[i] * tex[i],
                    _ => color[i] * tex[i],
                }
            }
        }
        if !matches!(
            fmt,
            Format::Red | Format::Rg | Format::Rgb | Format::Luminance
        ) && self.env.mode != DECAL
        {
            color[3] = match (self.env.mode, fmt) {
                (REPLACE, _) => tex[3],
                (ADD, Format::Intensity) => (color[3] + tex[3]).clamp(0., 1.),
                (BLEND, Format::Intensity) => color[3] * (1. - tex[3]) + self.env.color[3] * tex[3],
                _ => color[3] * tex[3],
            };
        }
        color
    }
    #[inline]
    fn selection(&self, rho2: f32) -> (bool, usize, f32) {
        let t = self.state;
        if self.last == 0 && t.min == t.mag {
            return (t.mag & 1 != 0, 0, 0.);
        }
        // A positive effective LOD uses minification even if the
        // nearest mip is still the base level (GL 4.6, section 8.15).
        let mag = if t.default_lod() {
            rho2 <= 1.
        } else {
            t.lod(rho2) <= 0.
        };
        let filter = if mag { t.mag } else { t.min };
        let linear = filter & 1 != 0;
        if mag || self.last == 0 {
            return (linear, 0, 0.);
        }
        let lod = t.lod(rho2).clamp(0., self.last as f32);
        let base = lod as usize;
        let fraction = lod - base as f32;
        if filter >= 0x2702 {
            (linear, base, fraction)
        } else {
            // GL 3.1 section 3.8.8 chooses the finer level at a tie.
            (linear, base + usize::from(fraction > 0.5), 0.)
        }
    }

    #[inline]
    pub fn lookup(&self, uv: [f32; 2], rho2: f32) -> Rgba {
        if self.base.depth_bits() == 0 {
            let (linear, base, fraction) = self.selection(rho2);
            let Some(first) = self.level(base) else {
                return [0.; 4];
            };
            let second = if fraction == 0. {
                None
            } else {
                self.level(base + 1)
            };
            if linear
                && self.state.wrap == [REPEAT, REPEAT]
                && !self.base.srgb()
                && !self.base.rgtc()
                && self.base.size[0].is_power_of_two()
                && self.base.size[1].is_power_of_two()
            {
                let a = first.sample_bilinear_pot(uv);
                return second
                    .map_or(a, |b| a.mix(b.sample_bilinear_pot(uv), F4::splat(fraction)))
                    .array();
            }
            let a = first.sample(self.state, uv, linear, None);
            return second.map_or(a, |b| {
                mix(a, b.sample(self.state, uv, linear, None), fraction)
            });
        }
        self.shadow(uv, rho2, 0., false)
    }

    /// Fast batch lookup when mip level and filter are fixed across all lanes.
    /// Writes directly into 4 SoA rows (`[F4; 4]` per RGBA channel).
    pub fn lookup_fixed_batch(
        &self,
        u: &[F4; 4],
        v: &[F4; 4],
        count: usize,
        out: &mut [[F4; 4]; 4],
    ) -> bool {
        if self.needs_footprint()
            || self.base.depth_bits() != 0
            || self.base.srgb()
            || self.base.rgtc()
        {
            return false;
        }
        let linear = self.state.mag & 1 != 0;
        let wrap = self.state.wrap;
        let Some(im) = self.level(0) else {
            return false;
        };
        let [w, h] = im.size;
        let groups = (count + 3) >> 2;
        if wrap == [REPEAT, REPEAT] && w.is_power_of_two() && h.is_power_of_two() {
            if linear {
                for g in 0..groups {
                    let [r, g_, b, a] = im.sample_bilinear_pot4(u[g], v[g]);
                    out[0][g] = r;
                    out[1][g] = g_;
                    out[2][g] = b;
                    out[3][g] = a;
                }
            } else {
                for g in 0..groups {
                    let [r, g_, b, a] = im.sample_nearest_pot4(u[g], v[g]);
                    out[0][g] = r;
                    out[1][g] = g_;
                    out[2][g] = b;
                    out[3][g] = a;
                }
            }
            return true;
        }
        for g in 0..groups {
            let ua = u[g].array();
            let va = v[g].array();
            let p0 = F4::from(im.sample(self.state, [ua[0], va[0]], linear, None));
            let p1 = F4::from(im.sample(self.state, [ua[1], va[1]], linear, None));
            let p2 = F4::from(im.sample(self.state, [ua[2], va[2]], linear, None));
            let p3 = F4::from(im.sample(self.state, [ua[3], va[3]], linear, None));
            let [r, g_, b, a] = F4::transpose4(p0, p1, p2, p3);
            out[0][g] = r;
            out[1][g] = g_;
            out[2][g] = b;
            out[3][g] = a;
        }
        true
    }

    fn reference(&self, value: f32) -> f32 {
        if self.base.depth_bits() == 32 {
            value
        } else {
            value.clamp(0., 1.)
        }
    }

    fn depth_result(&self, z: f32, scalar: bool) -> Rgba {
        if scalar {
            [z; 4]
        } else {
            DepthView(self.obj.depth_mode).expand(z)
        }
    }

    pub(super) fn compare_point(&self, z: f32, reference: f32, scalar: bool) -> Rgba {
        let passed = crate::raster::compare(self.state.compare_func, self.reference(reference), z);
        self.depth_result(if passed { 1. } else { 0. }, scalar)
    }

    #[inline]
    pub fn shadow(&self, uv: [f32; 2], rho2: f32, reference: f32, scalar: bool) -> Rgba {
        let compare = (self.state.compare && self.base.depth_bits() != 0)
            .then(|| (self.state.compare_func, self.reference(reference)));
        let (linear, base, fraction) = self.selection(rho2);
        let sample = |i| {
            self.level(i).map_or([0.; 4], |image| {
                image.sample(self.state, uv, linear, compare)
            })
        };
        let first = sample(base);
        let value = if fraction == 0. {
            first
        } else {
            mix(first, sample(base + 1), fraction)
        };
        if self.base.depth_bits() == 0 {
            return value;
        }
        self.depth_result(value[0], scalar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packed_bilinear_matches_independent_texel_fetches() {
        for [w, h] in [[1, 1], [2, 4], [5, 3], [8, 1]] {
            let im = Image {
                pixels: (0..w * h)
                    .map(|i| [i as u8 * 13, 255 - i as u8, 16, i as u8 * 7])
                    .collect(),
                ..Image::empty([w, h], Format::Rgba, 0x8058)
            };
            for u in [CLAMP, EDGE, REPEAT, MIRROR, MIRROR_EDGE, BORDER] {
                for v in [CLAMP, EDGE, REPEAT, MIRROR, MIRROR_EDGE, BORDER] {
                    let wrap = [u, v];
                    let mut state = Sampling::default();
                    state.wrap = wrap;
                    for j in -9..=18 {
                        for i in -12..=21 {
                            let uv = [i as f32 / 9., j as f32 / 7.];
                            let [x, y] = core::array::from_fn(|k| {
                                let n = im.size[k] as f32;
                                let c = uv[k] * n;
                                (match wrap[k] {
                                    REPEAT | MIRROR | BORDER => c,
                                    MIRROR_EDGE => c.clamp(-n, n),
                                    _ => c.clamp(0., n),
                                }) - 0.5
                            });
                            let (a, b) = (floor(x), floor(y));
                            let lerp = |p: Rgba, q: Rgba, t: f32| {
                                core::array::from_fn(|k| p[k] + (q[k] - p[k]) * t)
                            };
                            let row = |b| {
                                lerp(im.fetch(wrap, a, b), im.fetch(wrap, a + 1, b), x - a as f32)
                            };
                            assert_eq!(
                                im.sample(&state, uv, true, None),
                                lerp(row(b), row(b + 1), y - b as f32)
                            );
                        }
                    }
                }
            }
        }
    }
}
