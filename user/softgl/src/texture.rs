//! Context-local 2D textures. Names are sparse, including names bound without
//! glGenTextures. Uploads own converted texels and never retain the source.
use super::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY, Surface};
use crate::simd::F4;
mod compressed;
mod device;
pub(super) mod images;
mod transfer;
use alloc::vec::Vec;
use transfer::Texel;

pub const MAX_SIZE: usize = 4096;
const LEVELS: usize = MAX_SIZE.ilog2() as usize + 1;
const TEXTURE_2D: u32 = 0xde1;
const NEAREST: u32 = 0x2600;
const LINEAR: u32 = 0x2601;
const REPEAT: u32 = 0x2901;
const CLAMP: u32 = 0x2900;
const EDGE: u32 = 0x812f;
const MODULATE: u32 = 0x2100;
const DECAL: u32 = 0x2101;
const REPLACE: u32 = 0x1e01;
const BLEND: u32 = 0xbe2;

pub type Rgba = [f32; 4];
#[derive(Clone, Copy, PartialEq)]
enum Format {
    Rgb,
    Rgba,
    Luminance,
    LuminanceAlpha,
    Alpha,
    Intensity,
    Depth(u32),
    Red,
}
impl Format {
    fn new(v: i32) -> Option<Self> {
        Some(match v {
            0x81a5 => Self::Depth(16),
            0x1902 | 0x81a6 => Self::Depth(24),
            0x8cac => Self::Depth(32),
            1 | 0x1909 | 0x803f..=0x8042 => Self::Luminance,
            2 | 0x190a | 0x8043..=0x8048 => Self::LuminanceAlpha,
            3 | 0x1907 | 0x2a10 | 0x804f..=0x8054 | 0x8c40 | 0x8c41 => Self::Rgb,
            4 | 0x1908 | 0x8055..=0x805b | 0x8c42 | 0x8c43 => Self::Rgba,
            0x1906 | 0x803b..=0x803e => Self::Alpha,
            0x8049..=0x804d => Self::Intensity,
            _ => return None,
        })
    }
    fn convert(self, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        match self {
            Self::Rgb => [r, g, b, 255],
            Self::Rgba => [r, g, b, a],
            Self::Luminance => [r, r, r, 255],
            Self::LuminanceAlpha => [r, r, r, a],
            Self::Alpha => [255, 255, 255, a],
            Self::Intensity => [r; 4],
            Self::Red | Self::Depth(_) => unreachable!("depth has a separate upload path"),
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

#[derive(Clone, Copy)]
pub(super) enum SampleUse {
    Fixed(Rgba),
    Texture,
    Shadow { projected: bool },
}

pub(super) struct Image {
    pub size: [usize; 2],
    format: Format,
    internal: i32,
    blocks: Vec<u8>,
    pub pixels: Vec<[u8; 4]>,
    pub(super) depth: Vec<f32>,
}
impl Image {
    pub(super) fn depth_bits(&self) -> u32 {
        match self.format {
            Format::Depth(bits) => bits,
            _ => 0,
        }
    }

    pub(super) fn depth_format(&self) -> u32 {
        match self.format {
            Format::Depth(24) => 0x81a6,
            Format::Depth(_) => self.internal as u32,
            _ => 0,
        }
    }

    fn resident(&self) -> bool {
        !self.pixels.is_empty() || !self.depth.is_empty()
    }

    pub(super) fn srgb(&self) -> bool {
        matches!(self.internal, 0x8c40..=0x8c43 | 0x8c4c..=0x8c4f)
    }

    pub(super) fn color_alpha(&self) -> Option<bool> {
        if !self.blocks.is_empty() {
            return None;
        }
        match self.format {
            Format::Rgb => Some(false),
            Format::Rgba => Some(true),
            _ => None,
        }
    }
}

struct Object {
    id: u32,
    serial: u64,
    deleted: bool,
    bound: bool,
    wrap: [u32; 2],
    min: u32,
    mag: u32,
    depth_mode: Format,
    compare: bool,
    compare_func: u32,
    /// TEXTURE_BASE_LEVEL and TEXTURE_MAX_LEVEL.
    base_level: u32,
    max_level: u32,
    levels: Vec<Option<Image>>,
    /// Device copy of the sampled levels, if any.
    device: core::cell::Cell<Option<crate::frame::DeviceTexture>>,
}
impl Object {
    fn new(id: u32) -> Self {
        Self {
            id,
            serial: 0,
            deleted: false,
            bound: false,
            wrap: [REPEAT; 2],
            min: 0x2702,
            mag: LINEAR,
            depth_mode: Format::Luminance,
            compare: false,
            compare_func: 0x203,
            base_level: 0,
            max_level: 1000,
            levels: Vec::new(),
            device: Default::default(),
        }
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
        min: u32,
        mag: u32,
        wrap: [u32; 2],
    },
}

pub(super) struct Textures {
    images: images::Cache,
    objects: Vec<Object>,
    serial: u64,
    default: Object,
    current: [Option<usize>; 16],
    pub unit: usize,
    pub env: u32,
}
impl Default for Textures {
    fn default() -> Self {
        Self {
            objects: Vec::new(),
            images: images::Cache::default(),
            serial: 0,
            default: Object::new(0),
            current: [None; 16],
            unit: 0,
            env: MODULATE,
        }
    }
}
impl Textures {
    fn active(&self) -> &Object {
        self.current[self.unit]
            .map(|i| &self.objects[i])
            .unwrap_or(&self.default)
    }
    fn active_mut(&mut self) -> &mut Object {
        match self.current[self.unit] {
            Some(i) => &mut self.objects[i],
            None => &mut self.default,
        }
    }
    // Every path that can change level storage invalidates the sampled
    // image first. Sampler parameters alone leave the pixels unchanged.
    fn edit(&mut self) -> &mut Object {
        let serial = self.active().serial;
        self.images.invalidate(serial);
        let object = self.active_mut();
        object.device.set(None);
        object
    }

    pub fn binding(&self) -> u32 {
        self.active().id
    }
    // A deleted object can still be attached to an unbound framebuffer.
    // Keep live names before their retired generations in the sorted table.
    fn lookup(&self, id: u32) -> Result<usize, usize> {
        self.objects
            .binary_search_by_key(&(id, false), |o| (o.id, o.deleted))
    }
    pub(super) fn serial(&self, id: u32) -> Option<u64> {
        let o = &self.objects[self.lookup(id).ok()?];
        o.bound.then_some(o.serial)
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
        object
            .levels
            .get_mut(level)?
            .as_mut()
    }
    pub(super) fn release_deleted(&mut self, serial: u64) {
        if let Some(i) = self
            .objects
            .iter()
            .position(|o| o.deleted && o.serial == serial)
        {
            self.objects.remove(i);
            for j in self.current.iter_mut().flatten() {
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
                for at in self.current.iter_mut().flatten() {
                    if *at >= i {
                        *at += 1
                    }
                }
                Ok(i)
            }
        }
    }
    pub fn sampler(&self) -> Option<Sampler<'_>> {
        self.sampler_at(0)
    }
    pub(super) fn list_texture<'a>(
        &'a self,
        coords: &'a [[u32; 2]],
    ) -> Option<crate::ListTexture<'a>> {
        let s = self.sampler()?;
        if s.env != MODULATE
            || !matches!(s.obj.min, NEAREST | LINEAR | 0x2700..=0x2703)
            || s.obj.compare
            || s.base.srgb()
            || s.base.color_alpha().is_none()
            || !s.obj.wrap.iter().all(|&w| matches!(w, REPEAT | EDGE))
            || !s.base.size.iter().all(|n| (1..=256).contains(n))
        {
            return None;
        }
        let mut levels: [&[[u8; 4]]; 9] = [&[]; 9];
        for (i, dst) in levels.get_mut(..=s.last)?.iter_mut().enumerate() {
            let im = s.level(i)?;
            if im.color_alpha().is_none() || im.pixels.len() != im.size[0] * im.size[1] {
                return None;
            }
            *dst = &im.pixels;
        }
        Some(crate::ListTexture {
            cache: &self.images,
            serial: s.obj.serial,
            size: s.base.size,
            levels,
            coords,
            linear: s.obj.min & 1 != 0,
            mag_linear: s.obj.mag == LINEAR,
            mip_linear: (s.obj.min >= 0x2700).then_some(s.obj.min & 2 != 0),
            clamp: s.obj.wrap.map(|w| w == EDGE),
        })
    }
    pub fn sampler_at(&self, unit: usize) -> Option<Sampler<'_>> {
        let obj = self
            .current
            .get(unit)?
            .map(|i| &self.objects[i])
            .unwrap_or(&self.default);
        // A base level above the maximum level leaves the texture incomplete.
        if obj.base_level > obj.max_level {
            return None;
        }
        let first = obj.base_level as usize;
        let base = obj.level(first)?;
        // The current render target temporarily owns the attached pixels.
        // Never sample a feedback loop through an empty backing vector.
        if !base.resident() {
            return None;
        }
        let [w, h] = base.size;
        let last = if obj.min >= 0x2700 {
            (w.max(h).ilog2() as usize).min((obj.max_level - obj.base_level) as usize)
        } else {
            0
        };
        for n in 1..=last {
            let im = obj.level(first + n)?;
            if !im.resident()
                || im.size != [(w >> n).max(1), (h >> n).max(1)]
                || im.format != base.format
                || im.srgb() != base.srgb()
                || ((!base.blocks.is_empty() || !im.blocks.is_empty())
                    && im.internal != base.internal)
            {
                return None;
            }
        }
        Some(Sampler {
            obj,
            env: self.env,
            base,
            first,
            last,
        })
    }
}

impl Context {
    pub(crate) fn list_sampler(&self) -> ListSampler {
        if self.flags & crate::state::TEXTURE == 0 {
            return ListSampler::Disabled;
        }
        let t = &self.textures;
        let obj = t.current[0].map_or(&t.default, |i| &t.objects[i]);
        ListSampler::Texture {
            name: obj.id,
            serial: obj.serial,
            min: obj.min,
            mag: obj.mag,
            wrap: obj.wrap,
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
        use crate::state::TEXTURE;
        let flags = self.flags;
        let ListSampler::Texture {
            name,
            serial,
            min,
            mag,
            wrap,
        } = sampler
        else {
            self.flags &= !TEXTURE;
            draw(self);
            self.flags = flags;
            return;
        };
        let t = &mut self.textures;
        let binding = if name == 0 {
            None
        } else if let Ok(i) = t.lookup(name)
            && t.objects[i].serial == serial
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
        let live = (obj.min, obj.mag, obj.wrap);
        (obj.min, obj.mag, obj.wrap) = (min, mag, wrap);
        self.flags |= TEXTURE;
        draw(self);
        self.flags = flags;
        let t = &mut self.textures;
        let obj = match binding {
            Some(i) => &mut t.objects[i],
            None => &mut t.default,
        };
        (obj.min, obj.mag, obj.wrap) = live;
        t.current[0] = previous;
    }

    pub fn gen_textures(&mut self, count: usize, mut emit: impl FnMut(usize, u32)) {
        if !self.outside() {
            return;
        }
        let t = &mut self.textures;
        if count > (u32::MAX as usize).saturating_sub(t.objects.len())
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
            if let Err(e) = t.insert(id) {
                return self.error(e);
            }
            emit(i, id);
        }
    }
    pub fn is_texture(&mut self, id: u32) -> bool {
        if !self.outside() {
            return false;
        }
        let t = &self.textures;
        t.lookup(id).is_ok_and(|i| t.objects[i].bound)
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
            for binding in &mut t.current {
                if *binding == Some(i) {
                    *binding = None;
                }
            }
            self.detach_texture(serial);
        }
    }
    pub(super) fn bind_texture(&mut self, target: u32, id: u32) {
        if target != TEXTURE_2D {
            return self.error(INVALID_ENUM);
        }
        let t = &mut self.textures;
        if id == 0 {
            t.current[t.unit] = None;
            return;
        }
        match t.insert(id) {
            Ok(i) => {
                t.current[t.unit] = Some(i);
                t.objects[i].bound = true
            }
            Err(e) => self.error(e),
        }
    }
    pub(super) fn parameter(&mut self, target: u32, pname: u32, value: u32) {
        if target != TEXTURE_2D {
            return self.error(INVALID_ENUM);
        }
        // The level range selects which images are sampled, so it is an
        // edit of the sampled image rather than of the sampler alone.
        if matches!(pname, 0x813c | 0x813d) {
            if value as i32 >= 0 {
                let t = self.textures.edit();
                *if pname == 0x813c {
                    &mut t.base_level
                } else {
                    &mut t.max_level
                } = value;
            } else {
                self.error(INVALID_VALUE)
            }
            return;
        }
        let t = self.textures.active_mut();
        match (pname, value) {
            (0x884c, 0 | 0x884e) => t.compare = value != 0,
            (0x884d, 0x200..=0x207) => t.compare_func = value,
            (0x884b, 0x1903) => t.depth_mode = Format::Red,
            (0x884b, 0x1909) => t.depth_mode = Format::Luminance,
            (0x884b, 0x1906) => t.depth_mode = Format::Alpha,
            (0x884b, 0x8049) => t.depth_mode = Format::Intensity,
            (0x2800, NEAREST | LINEAR) => t.mag = value,
            (0x2801, NEAREST | LINEAR | 0x2700..=0x2703) => t.min = value,
            (0x2802 | 0x2803, REPEAT | CLAMP | EDGE) => t.wrap[(pname - 0x2802) as usize] = value,
            _ => self.error(INVALID_ENUM),
        }
    }
    pub fn texture_parameter(&mut self, target: u32, pname: u32) -> Option<i32> {
        if !self.outside() {
            return None;
        }
        if target != TEXTURE_2D {
            self.error(INVALID_ENUM);
            return None;
        }
        let t = self.textures.active();
        let value = match pname {
            0x2800 => t.mag,
            0x2801 => t.min,
            0x2802 | 0x2803 => t.wrap[(pname - 0x2802) as usize],
            0x884b => match t.depth_mode {
                Format::Red => 0x1903,
                Format::Alpha => 0x1906,
                Format::Intensity => 0x8049,
                _ => 0x1909,
            },
            0x884c => {
                if t.compare {
                    0x884e
                } else {
                    0
                }
            }
            0x884d => t.compare_func,
            0x813c => t.base_level,
            0x813d => t.max_level,
            _ => {
                self.error(INVALID_ENUM);
                return None;
            }
        };
        Some(value as i32)
    }

    pub(super) fn environment(&mut self, target: u32, name: u32, value: u32) {
        if target != 0x2300
            || name != 0x2200
            || !matches!(value, MODULATE | DECAL | REPLACE | BLEND)
        {
            return self.error(INVALID_ENUM);
        }
        self.textures.env = value;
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
        read: impl FnMut(usize, usize) -> [u8; 4],
    ) {
        self.define(target, level, internal, size, border, read);
    }

    fn define<T: Texel>(
        &mut self,
        target: u32,
        level: i32,
        internal: i32,
        size: [i32; 2],
        border: i32,
        mut read: impl FnMut(usize, usize) -> T,
    ) {
        // Image data requires an owned snapshot for display list replay.
        // Do not change the live texture while compiling an unsupported list.
        if self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        if !self.outside() {
            return;
        }
        if target != TEXTURE_2D {
            return self.error(INVALID_ENUM);
        }
        let n = level as usize;
        let Some(format) = Format::new(internal) else {
            return self.error(INVALID_VALUE);
        };
        if n >= LEVELS
            || border != 0
            || size
                .iter()
                .any(|&v| v < 0 || (v as usize) > (MAX_SIZE >> n))
        {
            return self.error(INVALID_VALUE);
        }
        let [w, h] = size.map(|v| v as usize);
        let mut image = Image {
            size: [w, h],
            internal,
            blocks: Vec::new(),
            format,
            pixels: Vec::new(),
            depth: Vec::new(),
        };
        let Some(pixels) = T::storage(&mut image) else {
            return self.error(INVALID_OPERATION);
        };
        if pixels.try_reserve_exact(w * h).is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        for y in 0..h {
            for x in 0..w {
                pixels.push(read(x, y).convert(format))
            }
        }
        let levels = &mut self.textures.edit().levels;
        if n >= levels.len() {
            if levels.try_reserve(n + 1 - levels.len()).is_err() {
                return self.error(OUT_OF_MEMORY);
            }
            levels.resize_with(n + 1, || None);
        }
        levels[n] = (w * h != 0).then_some(image);
    }
    /// Rebuild descendants of level zero on the active texture unit.
    pub fn generate_mipmap(&mut self, window: &mut Surface, target: u32) {
        if self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        if !self.outside() {
            return;
        }
        if target != TEXTURE_2D {
            return self.error(INVALID_ENUM);
        }
        let object = self.textures.edit();
        // Levels above the base level, up to the maximum level.
        if object.base_level > object.max_level {
            return;
        }
        let first = object.base_level as usize;
        let Some(base) = object.level(first) else {
            return;
        };
        if !base.blocks.is_empty() {
            return self.error(INVALID_OPERATION);
        }
        let [w, h] = base.size;
        let count =
            (w.max(h).ilog2() as usize).min((object.max_level - object.base_level) as usize);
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
        let Some(base) = levels[first].as_ref() else {
            return;
        };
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
                size,
                format: from.format,
                internal: from.internal,
                blocks: Vec::new(),
                depth: Vec::new(),
                pixels,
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
        target: u32,
        level: i32,
        offset: [i32; 2],
        size: [i32; 2],
        read: impl FnMut(usize, usize) -> [u8; 4],
    ) {
        self.update(target, level, offset, size, read);
    }

    fn update<T: Texel>(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 2],
        size: [i32; 2],
        mut read: impl FnMut(usize, usize) -> T,
    ) {
        if self.recording.is_some() {
            return self.error(INVALID_OPERATION);
        }
        if !self.outside() {
            return;
        }
        if target != TEXTURE_2D {
            return self.error(INVALID_ENUM);
        }
        if level as usize >= LEVELS || offset.iter().chain(&size).any(|&n| n < 0) {
            return self.error(INVALID_VALUE);
        }
        let Some(Some(im)) = self.textures.edit().levels.get_mut(level as usize) else {
            return self.error(INVALID_OPERATION);
        };
        let [x, y] = offset.map(|i| i as usize);
        let [w, h] = size.map(|i| i as usize);
        if !im.blocks.is_empty() {
            return self.error(INVALID_OPERATION);
        }
        if !im.resident() {
            // A copy from this same attached image would alias its source.
            return self.error(INVALID_OPERATION);
        }
        if x + w > im.size[0] || y + h > im.size[1] {
            return self.error(INVALID_VALUE);
        }
        let (stride, format) = (im.size[0], im.format);
        let Some(pixels) = T::storage(im) else {
            return self.error(INVALID_OPERATION);
        };
        for row in 0..h {
            for col in 0..w {
                pixels[(y + row) * stride + x + col] = read(col, row).convert(format);
            }
        }
    }
    pub fn copy_sub_image(
        &mut self,
        s: &mut Surface,
        target: u32,
        level: i32,
        offset: [i32; 2],
        origin: [i32; 2],
        size: [i32; 2],
    ) {
        if self
            .textures
            .active()
            .level(level as usize)
            .is_some_and(|im| im.depth_bits() != 0)
        {
            return self.with_target(s, crate::framebuffer::Access::ReadDepth, |c, source| {
                c.depth_sub_image(target, level, offset, size, |x, y| {
                    source.depth_at(
                        origin[0].saturating_add(x as i32),
                        origin[1].saturating_add(y as i32),
                    )
                })
            });
        }
        self.with_target(s, crate::framebuffer::Access::ReadColor, |c, source| {
            c.sub_image(target, level, offset, size, |x, y| {
                source.rgba(
                    origin[0].saturating_add(x as i32),
                    origin[1].saturating_add(y as i32),
                )
            })
        })
    }
}

pub(super) struct Sampler<'a> {
    obj: &'a Object,
    base: &'a Image,
    /// The base level; `last` counts levels above it.
    first: usize,
    last: usize,
    env: u32,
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
                CLAMP if c as usize >= n => return None,
                _ => c.clamp(0, n as i32 - 1) as usize,
            };
            at = at * n + j;
        }
        Some(at)
    }
    #[inline]
    fn encoded(&self, wrap: [u32; 2], x: i32, y: i32) -> [u8; 4] {
        self.address(wrap, x, y)
            .map_or([0; 4], |at| self.pixels[at])
    }
    #[inline]
    fn fetch(&self, wrap: [u32; 2], x: i32, y: i32) -> Rgba {
        if self.depth_bits() != 0 {
            let z = self.address(wrap, x, y).map_or(0., |at| self.depth[at]);
            return [z; 4];
        }
        let bytes = self.encoded(wrap, x, y);
        if self.srgb() {
            crate::srgb::rgba(bytes)
        } else {
            F4::rgba(bytes).array()
        }
    }
    #[inline]
    fn sample(
        &self,
        wrap: [u32; 2],
        uv: [f32; 2],
        linear: bool,
        compare: Option<(u32, f32)>,
    ) -> Rgba {
        // Each tap passes or fails independently. Filtering the depth and
        // then making one comparison loses fractional shadow coverage.
        let tap = |wrap, x, y| {
            let value = self.fetch(wrap, x, y);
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
            if wrap[i] == REPEAT {
                v
            } else {
                v.clamp(0., self.size[i] as f32)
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
            || self.depth_bits() != 0
            || (wrap[0] == CLAMP && (i as usize >= w - 1))
            || (wrap[1] == CLAMP && (j as usize >= h - 1))
        {
            return row(j).mix(row(j.saturating_add(1)), fy).array();
        }
        let [l, r] = pair(i, w, wrap[0]);
        let [t, b] = pair(j, h, wrap[1]);
        let scan = |k: usize| {
            let a = F4::rgba(self.pixels[k * w + l]);
            let b = F4::rgba(self.pixels[k * w + r]);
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
        let l = ix as usize & wm;
        let r = ix.saturating_add(1) as usize & wm;
        let t = (iy as usize & hm) * w;
        let b = (iy.saturating_add(1) as usize & hm) * w;
        let pixels = &self.pixels;
        let top = F4::rgba(pixels[t + l]).mix(F4::rgba(pixels[t + r]), fx);
        let bot = F4::rgba(pixels[b + l]).mix(F4::rgba(pixels[b + r]), fx);
        top.mix(bot, fy)
    }
}
impl<'a> Sampler<'a> {
    /// Level `i` above the base level.
    fn level(&self, i: usize) -> Option<&'a Image> {
        self.obj.level(self.first + i)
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
        let primary = match usage {
            SampleUse::Fixed(color) => Some(color),
            _ => None,
        };
        let scale = |[w, h]: [f32; 2]| uv.map(|[u, v]| [u * w, v * h]);
        let rho2 = if self.last == 0 && self.obj.min == self.obj.mag {
            0.
        } else {
            coverage.footprint(screen, scale(self.size()), inverse)?
        };
        let (linear, base, fraction) = self.selection(rho2);
        let depth = self.base.depth_bits() != 0;
        let shadow = matches!(usage, SampleUse::Shadow { .. });
        if shadow && !depth {
            return None;
        }
        if depth {
            // Each byte is part of one float. Only point reads preserve
            // the bits. A shadow comparison must also precede mip mixing.
            if linear || shadow != self.obj.compare || shadow && fraction != 0. {
                return None;
            }
            if let Some(color) = primary
                && (self.env != MODULATE
                    || color != [1.; 4]
                    || self.obj.depth_mode == Format::Alpha)
            {
                return None;
            }
        }
        // Filtering a quantized intermediate would lose precision.
        if linear
            && (self.base.srgb() || precise || fraction != 0. || self.obj.wrap.contains(&CLAMP))
        {
            return None;
        }
        if (self.base.srgb() || linear || precise || fraction != 0.)
            && let Some(color) = primary
        {
            let identity = match self.env {
                REPLACE => self.base.format == Format::Rgba,
                MODULATE => color == [1.; 4],
                _ => false,
            };
            if !identity {
                return None;
            }
        }
        let wrap = self.obj.wrap.map(|v| if v == CLAMP { EDGE } else { v });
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
        self.last != 0 || self.obj.min != self.obj.mag
    }
    #[inline]
    pub fn uses_reference(&self) -> bool {
        self.obj.compare && self.base.depth_bits() != 0
    }
    #[inline]
    pub fn apply(&self, uv: [f32; 2], rho2: f32, color: Rgba, reference: f32) -> Rgba {
        let tex = if self.base.depth_bits() == 0 {
            self.lookup(uv, rho2)
        } else {
            self.shadow(uv, rho2, reference, false)
        };
        self.combine(tex, color)
    }

    #[inline]
    fn combine(&self, tex: Rgba, mut color: Rgba) -> Rgba {
        let fmt = if self.base.depth_bits() != 0 {
            self.obj.depth_mode
        } else {
            self.base.format
        };
        if self.env == MODULATE && fmt == Format::Rgba {
            return (F4::from(color) * F4::from(tex)).array();
        }
        if fmt != Format::Alpha {
            for i in 0..3 {
                color[i] = match self.env {
                    REPLACE => tex[i],
                    DECAL => color[i] + (tex[i] - color[i]) * tex[3],
                    BLEND => color[i] * (1. - tex[i]),
                    _ => color[i] * tex[i],
                }
            }
        }
        if !matches!(fmt, Format::Rgb | Format::Luminance | Format::Red) && self.env != DECAL {
            color[3] = if self.env == REPLACE {
                tex[3]
            } else {
                color[3] * tex[3]
            };
        }
        color
    }
    #[inline]
    fn selection(&self, rho2: f32) -> (bool, usize, f32) {
        let t = self.obj;
        if self.last == 0 && t.min == t.mag {
            return (t.mag & 1 != 0, 0, 0.);
        }
        let mag = rho2
            <= if t.mag == LINEAR && matches!(t.min, 0x2700 | 0x2702) {
                2.
            } else {
                1.
            };
        let filter = if mag { t.mag } else { t.min };
        let linear = filter & 1 != 0;
        if mag || self.last == 0 {
            return (linear, 0, 0.);
        }
        let lod = crate::mip_lod(rho2).clamp(0., self.last as f32);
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
            let wrap = self.obj.wrap;
            if linear
                && wrap == [REPEAT, REPEAT]
                && !self.base.srgb()
                && self.base.size[0].is_power_of_two()
                && self.base.size[1].is_power_of_two()
            {
                let first = self
                    .level(base)
                    .unwrap_or(self.base)
                    .sample_bilinear_pot(uv);
                return if fraction == 0. {
                    first.array()
                } else {
                    let second = self
                        .level(base + 1)
                        .unwrap_or(self.base)
                        .sample_bilinear_pot(uv);
                    first.mix(second, F4::splat(fraction)).array()
                };
            }
            let first = self
                .level(base)
                .unwrap_or(self.base)
                .sample(wrap, uv, linear, None);
            return if fraction == 0. {
                first
            } else {
                let second = self
                    .level(base + 1)
                    .unwrap_or(self.base)
                    .sample(wrap, uv, linear, None);
                mix(first, second, fraction)
            };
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
        if self.needs_footprint() || self.base.depth_bits() != 0 || self.base.srgb() {
            return false;
        }
        let linear = self.obj.mag & 1 != 0;
        let wrap = self.obj.wrap;
        let im = self.base;
        let [w, h] = im.size;
        let groups = (count + 3) >> 2;
        if linear && wrap == [REPEAT, REPEAT] && w.is_power_of_two() && h.is_power_of_two() {
            for g in 0..groups {
                let ua = u[g].array();
                let va = v[g].array();
                let p0 = im.sample_bilinear_pot([ua[0], va[0]]);
                let p1 = im.sample_bilinear_pot([ua[1], va[1]]);
                let p2 = im.sample_bilinear_pot([ua[2], va[2]]);
                let p3 = im.sample_bilinear_pot([ua[3], va[3]]);
                let [r, g_, b, a] = F4::transpose4(p0, p1, p2, p3);
                out[0][g] = r;
                out[1][g] = g_;
                out[2][g] = b;
                out[3][g] = a;
            }
            return true;
        }
        for g in 0..groups {
            let ua = u[g].array();
            let va = v[g].array();
            let p0 = F4::from(im.sample(wrap, [ua[0], va[0]], linear, None));
            let p1 = F4::from(im.sample(wrap, [ua[1], va[1]], linear, None));
            let p2 = F4::from(im.sample(wrap, [ua[2], va[2]], linear, None));
            let p3 = F4::from(im.sample(wrap, [ua[3], va[3]], linear, None));
            let [r, g_, b, a] = F4::transpose4(p0, p1, p2, p3);
            out[0][g] = r;
            out[1][g] = g_;
            out[2][g] = b;
            out[3][g] = a;
        }
        true
    }

    fn reference(&self, value: f32) -> f32 {
        if self.base.depth_format() == 0x8cac {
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
        let passed = crate::raster::compare(self.obj.compare_func, self.reference(reference), z);
        self.depth_result(if passed { 1. } else { 0. }, scalar)
    }

    #[inline]
    pub fn shadow(&self, uv: [f32; 2], rho2: f32, reference: f32, scalar: bool) -> Rgba {
        let compare = (self.obj.compare && self.base.depth_bits() != 0)
            .then(|| (self.obj.compare_func, self.reference(reference)));
        let (linear, base, fraction) = self.selection(rho2);
        let sample = |i| {
            self.level(i)
                .unwrap_or(self.base)
                .sample(self.obj.wrap, uv, linear, compare)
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
                size: [w, h],
                format: Format::Rgba,
                depth: Vec::new(),
                internal: 0x8058,
                blocks: Vec::new(),
                pixels: (0..w * h)
                    .map(|i| [i as u8 * 13, 255 - i as u8, 16, i as u8 * 7])
                    .collect(),
            };
            for u in [CLAMP, EDGE, REPEAT] {
                for v in [CLAMP, EDGE, REPEAT] {
                    let wrap = [u, v];
                    for j in -9..=18 {
                        for i in -12..=21 {
                            let uv = [i as f32 / 9., j as f32 / 7.];
                            let [x, y] = core::array::from_fn(|k| {
                                let n = im.size[k] as f32;
                                let c = uv[k] * n;
                                (if wrap[k] == REPEAT { c } else { c.clamp(0., n) }) - 0.5
                            });
                            let (a, b) = (floor(x), floor(y));
                            let lerp = |p: Rgba, q: Rgba, t: f32| {
                                core::array::from_fn(|k| p[k] + (q[k] - p[k]) * t)
                            };
                            let row = |b| {
                                lerp(im.fetch(wrap, a, b), im.fetch(wrap, a + 1, b), x - a as f32)
                            };
                            assert_eq!(
                                im.sample(wrap, uv, true, None),
                                lerp(row(b), row(b + 1), y - b as f32)
                            );
                        }
                    }
                }
            }
        }
    }
}
