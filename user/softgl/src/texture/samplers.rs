//! Sampler state belongs to the texture until a named sampler overrides
//! it on one texture unit. Bindings are local, names belong to the share group.
use super::{
    BORDER, CLAMP, EDGE, LINEAR, MIRROR, MIRROR_EDGE, NEAREST, Object, REPEAT, Rgba, Textures,
};
use crate::{Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, OUT_OF_MEMORY};

pub(crate) const MAX_BIAS: i32 = 16;

#[derive(Clone, Copy, PartialEq)]
pub enum SamplerValue {
    Integer(i32),
    Number(f32),
    Color(Rgba),
    Signed([i32; 4]),
    Unsigned([u32; 4]),
}

fn integer(v: f32) -> i32 {
    (v + 0.5f32.copysign(v)) as i32
}

impl SamplerValue {
    pub fn normalized(values: [i32; 4]) -> Self {
        Self::Color(values.map(|v| v as f32 / i32::MAX as f32))
    }

    pub fn floats(self) -> Rgba {
        match self {
            Self::Integer(n) => [n as f32; 4],
            Self::Number(n) => [n; 4],
            Self::Color(c) => c,
            Self::Signed(c) => c.map(|v| v as f32),
            Self::Unsigned(c) => c.map(|v| v as f32),
        }
    }

    pub fn integers(self) -> [i32; 4] {
        match self {
            Self::Integer(n) => [n; 4],
            Self::Number(n) => [integer(n); 4],
            Self::Color(c) => c.map(|v| integer(v * i32::MAX as f32)),
            Self::Signed(c) => c,
            Self::Unsigned(c) => c.map(|v| v as i32),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Sampling {
    pub(super) wrap: [u32; 2],
    wrap_r: u32,
    pub(super) min: u32,
    pub(super) mag: u32,
    pub(super) compare: bool,
    pub(super) compare_func: u32,
    pub(super) border: SamplerValue,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            wrap: [REPEAT; 2],
            wrap_r: REPEAT,
            min: 0x2702,
            mag: LINEAR,
            compare: false,
            compare_func: 0x203,
            border: SamplerValue::Color([0.; 4]),
            min_lod: -1000.,
            max_lod: 1000.,
            bias: 0.,
        }
    }
}

impl Sampling {
    pub(super) fn rectangle() -> Self {
        Self {
            wrap: [EDGE; 2],
            wrap_r: EDGE,
            min: LINEAR,
            ..Self::default()
        }
    }

    pub(super) fn valid_rectangle(&self) -> bool {
        matches!(self.min, NEAREST | LINEAR)
            && self.wrap.iter().all(|w| !matches!(*w, REPEAT | MIRROR))
    }

    pub(super) fn set(&mut self, key: u32, param: SamplerValue) -> Result<(), u32> {
        let (n, v) = match param {
            SamplerValue::Integer(i) => (i as f32, i as u32),
            SamplerValue::Number(n) => (n, integer(n) as u32),
            color if key == 0x1004 => {
                self.border = color;
                return Ok(());
            }
            _ => return Err(INVALID_ENUM),
        };
        match (key, v) {
            (0x2800, NEAREST | LINEAR) => self.mag = v,
            (0x2801, NEAREST | LINEAR | 0x2700..=0x2703) => self.min = v,
            (0x2802 | 0x2803 | 0x8072, REPEAT | CLAMP | EDGE | MIRROR | MIRROR_EDGE | BORDER) => {
                if key == 0x8072 {
                    self.wrap_r = v;
                } else {
                    self.wrap[(key - 0x2802) as usize] = v;
                }
            }
            (0x884c, 0 | 0x884e) if n >= 0. => self.compare = v != 0,
            (0x884d, 0x200..=0x207) => self.compare_func = v,
            (0x813a, _) => self.min_lod = n,
            (0x813b, _) => self.max_lod = n,
            (0x8501, _) => self.bias = n,
            _ => return Err(INVALID_ENUM),
        }
        Ok(())
    }

    pub(super) fn get(&self, key: u32) -> Option<SamplerValue> {
        Some(SamplerValue::Number(match key {
            0x2800 => self.mag as f32,
            0x2801 => self.min as f32,
            0x2802 | 0x2803 => self.wrap[(key - 0x2802) as usize] as f32,
            0x8072 => self.wrap_r as f32,
            0x884c => {
                if self.compare {
                    0x884e as f32
                } else {
                    0.
                }
            }
            0x884d => self.compare_func as f32,
            0x1004 => return Some(self.border),
            0x813a => self.min_lod,
            0x813b => self.max_lod,
            0x8501 => self.bias,
            _ => return None,
        }))
    }

    pub(super) fn default_lod(&self) -> bool {
        self.bias == 0. && self.min_lod == -1000. && self.max_lod == 1000.
    }

    pub(super) fn device_filter(&self, mip: u32, last: u32) -> Option<u32> {
        crate::frame::sampler_filter(
            [self.min & 1 != 0, self.mag & 1 != 0],
            mip,
            self.bias,
            self.min_lod,
            self.max_lod,
            last,
        )
    }

    pub(super) fn lod(&self, rho2: f32) -> f32 {
        let limit = MAX_BIAS as f32;
        (crate::mip_lod(rho2) + self.bias.clamp(-limit, limit))
            .max(self.min_lod)
            .min(self.max_lod)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SamplerObject {
    state: Sampling,
    deleted: bool,
    parked: usize,
}

impl Textures {
    fn named_sampler(&self, name: u32) -> Option<&Sampling> {
        let s = self.samplers.get(name.checked_sub(1)? as usize)?.as_ref()?;
        (!s.deleted).then_some(&s.state)
    }

    pub(super) fn effective<'a>(&'a self, unit: usize, texture: &'a Object) -> &'a Sampling {
        match self.bound_samplers[unit] {
            0 => &texture.sampling,
            name => &self.samplers[name as usize - 1].as_ref().unwrap().state,
        }
    }

    fn release_sampler(&mut self, name: u32) {
        if name != 0
            && let Some(slot) = self.samplers.get_mut(name as usize - 1)
            && slot.as_ref().is_some_and(|s| s.deleted && s.parked == 0)
            && !self.bound_samplers.contains(&name)
        {
            *slot = None;
        }
    }

    pub(super) fn transfer_samplers(&mut self, to: &mut Self, retiring: bool) {
        if !retiring {
            for name in self.bound_samplers {
                if name != 0 {
                    self.samplers[name as usize - 1].as_mut().unwrap().parked += 1;
                }
            }
        }
        core::mem::swap(&mut self.samplers, &mut to.samplers);
        for name in to.bound_samplers {
            if name != 0 {
                to.samplers[name as usize - 1].as_mut().unwrap().parked -= 1;
            }
        }
        if retiring {
            for name in self.bound_samplers {
                to.release_sampler(name);
            }
        }
    }
}

impl Context {
    pub fn gen_samplers(&mut self, count: usize, mut emit: impl FnMut(usize, u32)) {
        if !self.outside() || count == 0 {
            return;
        }
        let slots = &mut self.textures.samplers;
        // Reserve before writing any names. Indices remain stable when
        // earlier names are deleted or the table grows.
        let free = slots.iter().filter(|s| s.is_none()).take(count).count();
        let extra = count - free;
        if extra > u32::MAX as usize - slots.len() || slots.try_reserve(extra).is_err() {
            return self.error(OUT_OF_MEMORY);
        }
        slots.resize(slots.len() + extra, None);
        for (i, (index, slot)) in slots
            .iter_mut()
            .enumerate()
            .filter(|(_, s)| s.is_none())
            .take(count)
            .enumerate()
        {
            *slot = Some(SamplerObject::default());
            emit(i, index as u32 + 1);
        }
    }

    pub fn delete_sampler(&mut self, name: u32) {
        if !self.outside() || name == 0 {
            return;
        }
        let t = &mut self.textures;
        if let Some(Some(s)) = t.samplers.get_mut(name as usize - 1)
            && !s.deleted
        {
            s.deleted = true;
            for id in &mut t.bound_samplers {
                if *id == name {
                    *id = 0;
                }
            }
            t.release_sampler(name);
        }
    }

    pub fn is_sampler(&mut self, name: u32) -> bool {
        self.outside() && self.textures.named_sampler(name).is_some()
    }

    pub(crate) fn bind_sampler(&mut self, unit: u32, name: u32) {
        let t = &mut self.textures;
        if unit as usize >= t.bound_samplers.len() {
            return self.error(INVALID_VALUE);
        }
        if name != 0 && t.named_sampler(name).is_none() {
            return self.error(INVALID_OPERATION);
        }
        let old = core::mem::replace(&mut t.bound_samplers[unit as usize], name);
        t.release_sampler(old);
    }

    pub fn bind_samplers(&mut self, first: u32, count: i32, mut name: impl FnMut(usize) -> u32) {
        if !self.outside() {
            return;
        }
        if count < 0 {
            return self.error(INVALID_VALUE);
        }
        let limit = self.textures.bound_samplers.len() as u32;
        // Validate the entire range before reading client storage. Invalid
        // names within a valid range affect only their individual units.
        if first > limit || count as u32 > limit - first {
            return self.error(INVALID_OPERATION);
        }
        for i in 0..count as u32 {
            self.bind_sampler(first + i, name(i as usize));
        }
    }

    pub(crate) fn sampler_parameter(&mut self, name: u32, key: u32, value: SamplerValue) {
        let Some(Some(s)) = self
            .textures
            .samplers
            .get_mut(name.wrapping_sub(1) as usize)
        else {
            return self.error(INVALID_OPERATION);
        };
        if s.deleted {
            return self.error(INVALID_OPERATION);
        }
        if let Err(e) = s.state.set(key, value) {
            self.error(e);
        }
    }

    pub fn sampler_value(&mut self, name: u32, key: u32) -> Option<SamplerValue> {
        if !self.outside() {
            return None;
        }
        let Some(s) = self.textures.named_sampler(name) else {
            self.error(INVALID_OPERATION);
            return None;
        };
        let result = s.get(key);
        if result.is_none() {
            self.error(INVALID_ENUM);
        }
        result
    }
}
