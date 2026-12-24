//! Fixed-function diffuse, ambient and emissive lighting in world space.
use super::{
    device::{State, lock},
    *,
};

use alloc::vec::Vec;
use deados_abi::graphics::frame as f;
use deados_softgl::SpotCone;

pub(super) const COUNT: usize = 8;
const POINT: u32 = 1;
const SPOT: u32 = 2;
const DIRECTIONAL: u32 = 3;

#[derive(Clone, Copy)]
pub(crate) struct Slot {
    index: u32,
    light: Light,
    // GetLight returns the original direction and angles unchanged.
    spot: Option<(V, SpotCone)>,
}

impl Slot {
    pub(crate) fn new(index: u32, light: Light) -> Option<Self> {
        if !matches!(light.kind, POINT | SPOT | DIRECTIONAL)
            || (light.kind != DIRECTIONAL && light.attenuation.iter().any(|a| *a < 0.))
        {
            return None;
        }
        let spot = if light.kind == SPOT {
            let cone = SpotCone::new(light.theta, light.phi, light.falloff)?;
            let norm = length(light.direction);
            if norm == 0. || !norm.is_finite() || light.range < 0. {
                return None;
            }
            // The vertex-to-light vector points against the spotlight axis.
            Some((light.direction.map(|c| -c / norm), cone))
        } else {
            None
        };
        Some(Self { index, light, spot })
    }
}

/// Light indices are independent of MaxActiveLights. Store only assigned
/// indices and pack enabled lights at the front for the vertex loop.
#[derive(Default)]
pub(super) struct Lights {
    slots: Vec<Slot>,
    active: usize,
}

impl Lights {
    // Direct3D 1 through 3 enumerate active lights on the selected viewport. These
    // private renderers have no indexed LightEnable state to preserve.
    #[cfg(target_arch = "x86")]
    pub(super) fn replace(&mut self, slots: impl ExactSizeIterator<Item = Option<Slot>>) -> i32 {
        if self
            .slots
            .try_reserve(slots.len().saturating_sub(self.slots.len()))
            .is_err()
        {
            return MEMORY;
        }
        self.slots.clear();
        for slot in slots.flatten() {
            self.slots.push(slot);
        }
        self.active = self.slots.len();
        OK
    }

    fn find(&self, index: u32) -> Option<usize> {
        self.slots.iter().position(|s| s.index == index)
    }

    fn append(&mut self, slot: Slot) -> Option<usize> {
        self.slots.try_reserve(1).ok()?;
        let pos = self.slots.len();
        self.slots.push(slot);
        Some(pos)
    }

    fn set(&mut self, slot: Slot) -> i32 {
        if let Some(pos) = self.find(slot.index) {
            self.slots[pos] = slot;
        } else if self.append(slot).is_none() {
            return MEMORY;
        }
        OK
    }

    fn enable(&mut self, index: u32, enabled: bool) -> i32 {
        let pos = self.find(index);
        if pos.is_some_and(|p| (p < self.active) == enabled) {
            return OK;
        }
        if enabled && self.active == COUNT {
            return INVALID;
        }
        let pos = match pos {
            Some(pos) => pos,
            None => {
                // Even LightEnable(i, FALSE) defines a new white directional source.
                let light = Light {
                    kind: DIRECTIONAL,
                    diffuse: ColorValue {
                        r: 1.,
                        g: 1.,
                        b: 1.,
                        a: 0.,
                    },
                    direction: [0., 0., 1.],
                    ..Light::default()
                };
                let Some(pos) = self.append(Slot {
                    index,
                    light,
                    spot: None,
                }) else {
                    return MEMORY;
                };
                pos
            }
        };
        if enabled {
            self.slots.swap(pos, self.active);
            self.active += 1;
        } else if pos < self.active {
            self.active -= 1;
            self.slots.swap(pos, self.active);
        }
        OK
    }
}

pub(super) unsafe extern "system" fn set(d: *mut Device, i: u32, input: *const Light) -> i32 {
    if input.is_null() {
        return INVALID;
    }
    let light = unsafe { input.read_unaligned() };
    let Some(slot) = Slot::new(i, light) else {
        return INVALID;
    };
    unsafe {
        let _guard = lock(d);
        (*d).state.lights.set(slot)
    }
}

pub(super) unsafe extern "system" fn get(d: *mut Device, i: u32, out: *mut Light) -> i32 {
    unsafe {
        let _guard = lock(d);
        let lights = &(*d).state.lights;
        match lights.find(i) {
            Some(pos) => write(out, lights.slots[pos].light),
            None => INVALID,
        }
    }
}

pub(super) unsafe extern "system" fn enable(d: *mut Device, i: u32, enabled: i32) -> i32 {
    unsafe {
        let _guard = lock(d);
        (*d).state.lights.enable(i, enabled != 0)
    }
}

pub(super) unsafe extern "system" fn enabled(d: *mut Device, i: u32, out: *mut i32) -> i32 {
    unsafe {
        let _guard = lock(d);
        let lights = &(*d).state.lights;
        match lights.find(i) {
            Some(pos) => write(out, i32::from(pos < lights.active)),
            None => INVALID,
        }
    }
}

type V = [f32; 3];
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn length(a: V) -> f32 {
    let v = dot(a, a);
    let out: f32;
    // Both desktop targets require SSE.
    unsafe {
        core::arch::asm!("sqrtss {0}, {1}",out(xmm_reg)out,in(xmm_reg)v,options(pure,nomem,nostack))
    }
    out
}
fn cross([x, y, z]: V, [a, b, c]: V) -> V {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}
fn cofactors(world: &Matrix) -> ([V; 3], f32) {
    let row = |i: usize| {
        let [x, y, z, _] = world.m[i];
        [x, y, z]
    };
    let (a, b, c) = (row(0), row(1), row(2));
    let cof = [cross(b, c), cross(c, a), cross(a, b)];
    (cof, dot(a, cof[0]))
}
fn normal(world: &Matrix, n: V, normalize: bool) -> V {
    let (cof, det) = cofactors(world);
    if det == 0. {
        return [0.; 3];
    }
    let mut v =
        core::array::from_fn(|i| (n[0] * cof[0][i] + n[1] * cof[1][i] + n[2] * cof[2][i]) / det);
    if normalize {
        let len = length(v);
        if len > 0. {
            v = v.map(|x| x / len);
        }
    }
    v
}
pub(super) type Directional = [u32; f::DIRECTIONAL_WORDS];

/// Prepare per-draw constants. A vertex supplies only its object-space
/// normal, so varying material colors still need the general vertex path.
pub(super) fn directional(state: &State, diffuse: bool, specular: bool) -> Option<Directional> {
    let r = &state.render;
    let active = &state.lights.slots[..state.lights.active];
    if !(1..=COUNT).contains(&active.len())
        || active.iter().any(|slot| slot.light.kind != DIRECTIONAL)
        || (r[141] != 0
            && [145, 147, 148].into_iter().any(|i| match r[i] {
                1 => diffuse,
                2 => specular,
                _ => false,
            }))
    {
        return None;
    }
    let mut constants = [0.; f::DIRECTIONAL_WORDS];
    let (cof, det) = cofactors(&state.transforms[256]);
    if det != 0. {
        for j in 0..3 {
            for i in 0..3 {
                constants[4 * j + i] = cof[i][j] / det;
            }
        }
    }
    constants[3] = if r[143] != 0 { 1. } else { 0. };
    let m = state.material;
    let rgb = |v: ColorValue| [v.r, v.g, v.b];
    // The device consumes RGBA. D3DRS_AMBIENT is packed as X8R8G8B8.
    for i in 0..3 {
        let global = ((r[139] >> (16 - 8 * i)) & 255) as f32;
        constants[12 + i] = rgb(m.emissive)[i] + rgb(m.ambient)[i] * global / 255.;
    }
    constants[15] = m.diffuse.a;
    for (n, slot) in active.iter().enumerate() {
        let l = &slot.light;
        let dist = length(l.direction);
        let at = 16 + 8 * n;
        for i in 0..3 {
            constants[12 + i] += rgb(m.ambient)[i] * rgb(l.ambient)[i];
            if dist > 0. {
                constants[at + i] = -l.direction[i] / dist;
                constants[at + 4 + i] = rgb(m.diffuse)[i] * rgb(l.diffuse)[i];
            }
        }
    }
    let words = constants.map(f32::to_bits);
    words
        .iter()
        .copied()
        .all(f::lighting_value)
        .then_some(words)
}

pub(super) fn shade(
    state: &State,
    position: V,
    n: V,
    vertex: Option<[f32; 4]>,
    secondary: Option<[f32; 4]>,
) -> [f32; 4] {
    let r = &state.render;
    let m = state.material;
    let color = |index: usize, material: ColorValue| {
        let src = match (r[141], r[index]) {
            (1, 1) => vertex,
            (1, 2) => secondary,
            _ => None,
        };
        src.map(|v| v.map(|c| c / 255.))
            .unwrap_or([material.b, material.g, material.r, material.a])
    };
    let diffuse = color(145, m.diffuse);
    let ambient = color(147, m.ambient);
    let emissive = color(148, m.emissive);
    let n = normal(&state.transforms[256], n, r[143] != 0);
    let mut out = [0.; 4];
    out[3] = diffuse[3];
    for i in 0..3 {
        out[i] = emissive[i] + ambient[i] * ((r[139] >> (8 * i)) & 255) as f32 / 255.;
    }
    for slot in &state.lights.slots[..state.lights.active] {
        let l = &slot.light;
        let delta = if l.kind == DIRECTIONAL {
            l.direction.map(|c| -c)
        } else {
            core::array::from_fn(|i| l.position[i] - position[i])
        };
        let dist = length(delta);
        let attenuation = if l.kind == DIRECTIONAL {
            1.
        } else {
            let [a, b, c] = l.attenuation;
            let denom = a + dist * (b + dist * c);
            if dist > l.range || denom <= 0. {
                continue;
            }
            if let Some((axis, cone)) = slot.spot {
                if dist == 0. {
                    continue;
                }
                cone.factor(dot(axis, delta) / dist) / denom
            } else {
                1. / denom
            }
        };
        let intensity = if dist > 0. {
            (dot(n, delta) / dist).max(0.)
        } else {
            0.
        };
        let (a, d) = (l.ambient, l.diffuse);
        for i in 0..3 {
            out[i] += attenuation
                * (ambient[i] * [a.b, a.g, a.r][i] + intensity * diffuse[i] * [d.b, d.g, d.r][i]);
        }
    }
    out.map(|c| 255. * c.clamp(0., 1.))
}
