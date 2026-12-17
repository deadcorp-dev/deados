//! Fixed-function diffuse, ambient and emissive lighting in world space.
use super::{
    device::{State, lock},
    *,
};

pub(super) const COUNT: usize = 8;
#[derive(Clone, Copy, Default)]
pub(super) struct Slot {
    light: Option<Light>,
    enabled: bool,
}

pub(super) unsafe extern "system" fn set(d: *mut Device, i: u32, input: *const Light) -> i32 {
    if input.is_null() || i as usize >= COUNT {
        return INVALID;
    }
    let light = unsafe { input.read_unaligned() };
    if !matches!(light.kind, 1 | 3)
        || (light.kind == 1 && light.attenuation.iter().any(|a| *a < 0.))
    {
        return INVALID;
    }
    unsafe {
        let _guard = lock(d);
        (*d).state.lights[i as usize].light = Some(light);
    }
    OK
}

pub(super) unsafe extern "system" fn get(d: *mut Device, i: u32, out: *mut Light) -> i32 {
    unsafe {
        let _guard = lock(d);
        match (&(*d).state.lights).get(i as usize).and_then(|s| s.light) {
            Some(l) => write(out, l),
            None => INVALID,
        }
    }
}

pub(super) unsafe extern "system" fn enable(d: *mut Device, i: u32, enabled: i32) -> i32 {
    unsafe {
        let _guard = lock(d);
        let Some(slot) = (&mut (*d).state.lights).get_mut(i as usize) else {
            return INVALID;
        };
        slot.light.get_or_insert_with(|| Light {
            kind: 3,
            diffuse: ColorValue {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 0.,
            },
            direction: [0., 0., 1.],
            ..Light::default()
        });
        slot.enabled = enabled != 0;
    }
    OK
}

pub(super) unsafe extern "system" fn enabled(d: *mut Device, i: u32, out: *mut i32) -> i32 {
    unsafe {
        let _guard = lock(d);
        match (&(*d).state.lights).get(i as usize) {
            Some(slot) if slot.light.is_some() => write(out, i32::from(slot.enabled)),
            _ => INVALID,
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
fn normal(world: &Matrix, n: V, normalize: bool) -> V {
    let row = |i: usize| {
        let [x, y, z, _] = world.m[i];
        [x, y, z]
    };
    let (a, b, c) = (row(0), row(1), row(2));
    let cof = [cross(b, c), cross(c, a), cross(a, b)];
    let det = dot(a, cof[0]);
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
    for slot in &state.lights {
        let Some(l) = slot.light.filter(|_| slot.enabled) else {
            continue;
        };
        let delta = if l.kind == 3 {
            l.direction.map(|c| -c)
        } else {
            core::array::from_fn(|i| l.position[i] - position[i])
        };
        let dist = length(delta);
        let attenuation = if l.kind == 3 {
            1.
        } else {
            let [a, b, c] = l.attenuation;
            let denom = a + dist * (b + dist * c);
            if dist > l.range || denom <= 0. {
                continue;
            }
            1. / denom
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
