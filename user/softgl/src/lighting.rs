//! OpenGL 2.1 section 2.14. Light positions and spot directions are
//! captured in eye coordinates. Materials can change between vertices.
use crate::{Context, INVALID_ENUM, INVALID_VALUE, legacy::COLOR_MATERIAL, math};
use deados_abi::graphics::{TRIANGLE_LIGHTS, frame as f};

pub(super) type Directional = [u32; f::DIRECTIONAL_WORDS];

type Color = [f32; 4];
type Vector = [f32; 3];
const BLACK: Color = [0., 0., 0., 1.];

#[derive(Clone, Copy)]
struct Light {
    ambient: Color,
    diffuse: Color,
    specular: Color,
    position: Color,
    direction: Vector,
    spot: Vector,
    spot_unit: Vector,
    exponent: f32,
    cutoff: f32,
    cosine: f32,
    attenuation: Vector,
}

impl Light {
    fn new(i: usize) -> Self {
        let color = if i == 0 { [1.; 4] } else { BLACK };
        Self {
            ambient: BLACK,
            diffuse: color,
            specular: color,
            position: [0., 0., 1., 0.],
            direction: [0., 0., 1.],
            spot: [0., 0., -1.],
            spot_unit: [0., 0., -1.],
            exponent: 0.,
            cutoff: 180.,
            cosine: -1.,
            attenuation: [1., 0., 0.],
        }
    }

    fn get(&self, name: u32) -> Option<&[f32]> {
        Some(match name {
            0x1200 => &self.ambient,
            0x1201 => &self.diffuse,
            0x1202 => &self.specular,
            0x1203 => &self.position,
            0x1204 => &self.spot,
            0x1205 => core::slice::from_ref(&self.exponent),
            0x1206 => core::slice::from_ref(&self.cutoff),
            0x1207..=0x1209 => core::slice::from_ref(&self.attenuation[(name - 0x1207) as usize]),
            _ => return None,
        })
    }

    // Direction from the vertex to the light and its net intensity.
    fn incident(&self, vertex: Vector) -> (Vector, f32) {
        let (l, mut intensity) = if self.position[3] == 0. {
            (self.direction, 1.)
        } else {
            let p = cartesian(self.position);
            let d = core::array::from_fn(|i| p[i] - vertex[i]);
            let length = math::length(d);
            let [a, b, c] = self.attenuation;
            let att = 1. / (a + length * (b + length * c));
            let dir = if length == 0. {
                [0.; 3]
            } else {
                d.map(|x| x / length)
            };
            (dir, att)
        };
        if self.cutoff != 180. {
            let cos = -dot(l, self.spot_unit);
            intensity *= if cos < self.cosine {
                0.
            } else {
                power(cos, self.exponent)
            };
        }
        (l, intensity)
    }
}

fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cartesian([x, y, z, w]: Color) -> Vector {
    if w == 1. || w == 0. {
        [x, y, z]
    } else {
        [x / w, y / w, z / w]
    }
}

fn power(base: f32, exponent: f32) -> f32 {
    if exponent == 0. {
        1.
    } else if base <= 0. {
        0.
    } else if exponent == 1. || base == 1. {
        base
    } else {
        crate::shader::exp2(crate::shader::log2(base) * exponent)
    }
}

/// Angular falloff between the inner and outer boundaries of a spotlight.
/// Store the cosines with the light so a vertex needs only a dot product
/// and the falloff calculation. The angles are full cone widths in radians.
#[derive(Clone, Copy)]
pub struct SpotCone {
    inner: f32,
    outer: f32,
    falloff: f32,
}

impl SpotCone {
    pub fn new(inner: f32, outer: f32, falloff: f32) -> Option<Self> {
        use core::f32::consts::{FRAC_PI_2, PI};
        if !(0.0..=PI).contains(&outer) || !(0.0..=outer).contains(&inner) || !falloff.is_finite() {
            return None;
        }
        let cosine = |width| math::sin(FRAC_PI_2 - 0.5 * width);
        Some(Self {
            inner: cosine(inner),
            outer: cosine(outer),
            falloff,
        })
    }

    pub fn factor(self, cosine: f32) -> f32 {
        if cosine <= self.outer {
            0.
        } else if cosine >= self.inner {
            1.
        } else {
            // Equal cone angles create a hard edge and never reach here.
            power(
                (cosine - self.outer) / (self.inner - self.outer),
                self.falloff,
            )
        }
    }
}

#[derive(Clone, Copy)]
struct Material {
    ambient: Color,
    diffuse: Color,
    specular: Color,
    emission: Color,
    shininess: f32,
    indexes: Vector,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            ambient: [0.2, 0.2, 0.2, 1.],
            diffuse: [0.8, 0.8, 0.8, 1.],
            specular: BLACK,
            emission: BLACK,
            shininess: 0.,
            indexes: [0., 1., 1.],
        }
    }
}

impl Material {
    fn get(&self, name: u32) -> Option<&[f32]> {
        Some(match name {
            0x1200 => &self.ambient,
            0x1201 => &self.diffuse,
            0x1202 => &self.specular,
            0x1600 => &self.emission,
            0x1601 => core::slice::from_ref(&self.shininess),
            0x1603 => &self.indexes,
            _ => return None,
        })
    }

    fn set(&mut self, name: u32, p: Color) {
        match name {
            0x1200 => self.ambient = p,
            0x1201 => self.diffuse = p,
            0x1202 => self.specular = p,
            0x1600 => self.emission = p,
            0x1601 => self.shininess = p[0],
            0x1602 => {
                self.ambient = p;
                self.diffuse = p;
            }
            0x1603 => self.indexes.copy_from_slice(&p[..3]),
            _ => unreachable!(),
        }
    }
}

pub(super) struct Lighting {
    lights: [Light; TRIANGLE_LIGHTS],
    pub enabled: u8,
    pub global: Color,
    pub local: bool,
    pub two_sided: bool,
    pub face: u32,
    pub track: u32,
    materials: [Material; 2],
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            lights: core::array::from_fn(Light::new),
            enabled: 0,
            global: [0.2, 0.2, 0.2, 1.],
            local: false,
            two_sided: false,
            face: 0x408,
            track: 0x1602,
            materials: [Material::default(); 2],
        }
    }
}

impl Lighting {
    fn update(&mut self, face: u32, name: u32, p: Color) {
        if face != 0x405 {
            self.materials[0].set(name, p);
        }
        if face != 0x404 {
            self.materials[1].set(name, p);
        }
    }

    pub fn shade(&self, eye: Color, normal: Vector, back: bool) -> (Vector, f32) {
        let m = &self.materials[back as usize];
        let n = if back { normal.map(|x| -x) } else { normal };
        let v = cartesian(eye);
        let mut rgb: Vector =
            core::array::from_fn(|i| m.emission[i] + m.ambient[i] * self.global[i]);
        let mut mask = self.enabled;
        while mask != 0 {
            let light = &self.lights[mask.trailing_zeros() as usize];
            mask &= mask - 1;
            let (l, intensity) = light.incident(v);
            if intensity == 0. {
                continue;
            }
            let diffuse = dot(n, l).max(0.);
            let specular =
                if diffuse > 0. && m.specular[..3] != [0.; 3] && light.specular[..3] != [0.; 3] {
                    let viewer = if self.local {
                        math::unit(v.map(|x| -x))
                    } else {
                        [0., 0., 1.]
                    };
                    let h = math::unit(core::array::from_fn(|i| l[i] + viewer[i]));
                    power(dot(n, h).max(0.), m.shininess)
                } else {
                    0.
                };
            for i in 0..3 {
                rgb[i] += intensity
                    * (m.ambient[i] * light.ambient[i]
                        + diffuse * m.diffuse[i] * light.diffuse[i]
                        + specular * m.specular[i] * light.specular[i]);
            }
        }
        (rgb.map(|x| x.clamp(0., 1.)), m.diffuse[3].clamp(0., 1.))
    }

    /// Fold the constant terms once per material. Each enabled source
    /// keeps its own direction so back-facing lights contribute no diffuse.
    pub fn list_rows(
        &self,
        material: Option<(u32, Color)>,
    ) -> Option<(Vector, [(Vector, Vector); TRIANGLE_LIGHTS])> {
        let mut m = self.materials[0];
        if let Some((_, color)) = material {
            m.set(0x1602, color);
        }
        if m.diffuse[3] != 1. {
            return None;
        }
        self.rows(m)
    }

    fn rows(&self, m: Material) -> Option<(Vector, [(Vector, Vector); TRIANGLE_LIGHTS])> {
        let mut ambient: Vector =
            core::array::from_fn(|i| m.emission[i] + m.ambient[i] * self.global[i]);
        let mut terms = [([0.; 3], [0.; 3]); TRIANGLE_LIGHTS];
        let mut mask = self.enabled;
        for term in &mut terms {
            if mask == 0 {
                break;
            }
            let l = &self.lights[mask.trailing_zeros() as usize];
            mask &= mask - 1;
            if l.position[3] != 0.
                || l.cutoff != 180.
                || (0..3).any(|i| m.specular[i] * l.specular[i] != 0.)
            {
                return None;
            }
            for i in 0..3 {
                ambient[i] += m.ambient[i] * l.ambient[i];
            }
            *term = (
                l.direction,
                core::array::from_fn(|i| m.diffuse[i] * l.diffuse[i]),
            );
        }
        Some((ambient, terms))
    }
}

/// Fixed-function vector parameters have one, three or four components.
/// Only colors use the signed normalized integer conversion.
#[derive(Clone, Copy)]
pub enum LegacyParameter {
    Light(u32),
    Model,
    Material(u32),
    Fog,
}

impl LegacyParameter {
    pub fn width(self, name: u32) -> Option<usize> {
        use LegacyParameter::*;
        Some(match (self, name) {
            (Light(0x4000..=0x4007), 0x1200..=0x1203)
            | (Material(0x404 | 0x405 | 0x408), 0x1200..=0x1202 | 0x1600 | 0x1602)
            | (Model, 0xb53)
            | (Fog, 0xb66) => 4,
            (Light(0x4000..=0x4007), 0x1204) | (Material(0x404 | 0x405 | 0x408), 0x1603) => 3,
            (Light(0x4000..=0x4007), 0x1205..=0x1209)
            | (Material(0x404 | 0x405 | 0x408), 0x1601)
            | (Model, 0xb51 | 0xb52)
            | (Fog, 0xb61..=0xb65) => 1,
            _ => return None,
        })
    }

    pub fn command(self, name: u32, p: Color) -> crate::Command {
        use crate::Command;
        match self {
            Self::Light(light) => Command::Light(light, name, p),
            Self::Material(face) => Command::Material(face, name, p),
            Self::Model => Command::LightModel(name, p),
            Self::Fog => Command::Fog(name, p),
        }
    }

    fn color(name: u32) -> bool {
        matches!(
            name,
            0x1200..=0x1202 | 0x1600 | 0x1602 | 0xb04 | 0xb53 | 0xb66
        )
    }

    pub fn from_integer(name: u32, value: i32) -> f32 {
        if Self::color(name) {
            value as f32 / i32::MAX as f32
        } else {
            value as f32
        }
    }

    pub fn integer(name: u32, value: f32) -> i32 {
        let v = f64::from(value);
        let v = if Self::color(name) {
            v.clamp(-1., 1.) * i32::MAX as f64
        } else {
            v
        };
        (v + 0.5f64.copysign(v)) as i32
    }
}

impl Context {
    /// Keep object normals in the color slot only while the material is
    /// constant. No eye position is needed for these directional terms.
    pub(super) fn directional_rows(&self, s: &crate::Surface) -> Option<Directional> {
        if self.flags & (crate::LIGHTING | COLOR_MATERIAL | crate::legacy::FOG) != crate::LIGHTING
            || self.lighting.enabled == 0
            || self.lighting.two_sided
            || self.programs.active().is_some()
            || self.state.polygon != [0x1b02; 2]
            || self.textures.fixed_mask() > 1
            || !s.float_lighting()
        {
            return None;
        }
        let m = self.lighting.materials[0];
        let (ambient, terms) = self.lighting.rows(m)?;
        let mut rows = [[0.; 4]; 4 + 2 * TRIANGLE_LIGHTS];
        for i in 0..3 {
            let [x, y, z, _] = math::ID[i];
            let axis = math::normal(self.matrices[0], [x, y, z]);
            for j in 0..3 {
                rows[j][i] = axis[j];
            }
        }
        rows[0][3] = if self.flags & crate::NORMALIZE != 0 {
            1.
        } else {
            0.
        };
        rows[1][3] = 1.;
        rows[3][..3].copy_from_slice(&ambient);
        rows[3][3] = m.diffuse[3];
        for (pair, (l, d)) in rows[4..].chunks_exact_mut(2).zip(terms) {
            pair[0][..3].copy_from_slice(&l);
            pair[1][..3].copy_from_slice(&d);
        }
        let words = core::array::from_fn(|i| rows.as_flattened()[i].to_bits());
        words
            .iter()
            .copied()
            .all(f::lighting_value)
            .then_some(words)
    }

    pub(super) fn shade_deferred(&self, v: &mut crate::Vertex) {
        let mut normal = math::normal(self.matrices[0], v.rgb);
        if self.flags & crate::NORMALIZE != 0 {
            normal = math::unit(normal);
        }
        (v.rgb, v.alpha) = self.lighting.shade([0., 0., 0., 1.], normal, false);
    }

    /// Resolve vertices already assembled, including those reused by a
    /// strip or fan. Future vertices in this Begin use ordinary lighting.
    pub(super) fn finish_directional(&mut self) {
        if self.directional.take().is_some() {
            for i in 0..self.used {
                let mut v = self.vertices[i];
                self.shade_deferred(&mut v);
                self.vertices[i] = v;
            }
        }
    }

    pub fn lighting_values(&mut self, parameter: LegacyParameter, name: u32) -> Option<&[f32]> {
        if !self.outside() {
            return None;
        }
        let state = &self.lighting;
        let values = match parameter {
            LegacyParameter::Light(id @ 0x4000..=0x4007) => {
                state.lights[(id - 0x4000) as usize].get(name)
            }
            LegacyParameter::Material(face @ 0x404..=0x405) => {
                state.materials[(face - 0x404) as usize].get(name)
            }
            _ => None,
        };
        if values.is_none() && self.error == 0 {
            self.error = INVALID_ENUM;
        }
        values
    }

    pub(super) fn set_light(&mut self, id: u32, name: u32, p: Color) {
        let Some(l) = self
            .lighting
            .lights
            .get_mut(id.wrapping_sub(0x4000) as usize)
        else {
            return self.error(INVALID_ENUM);
        };
        let v = p[0];
        match name {
            0x1200 => l.ambient = p,
            0x1201 => l.diffuse = p,
            0x1202 => l.specular = p,
            0x1203 => {
                l.position = math::transform(self.matrices[0], p);
                let [x, y, z, _] = l.position;
                l.direction = math::unit([x, y, z]);
            }
            0x1204 => {
                let [x, y, z, _] = math::transform(self.matrices[0], [p[0], p[1], p[2], 0.]);
                l.spot = [x, y, z];
                l.spot_unit = math::unit(l.spot);
            }
            0x1205 if (0.0..=128.).contains(&v) => l.exponent = v,
            0x1206 if (0.0..=90.).contains(&v) || v == 180. => {
                l.cutoff = v;
                l.cosine = math::sin((90. - v).to_radians());
            }
            0x1207..=0x1209 if v >= 0. => l.attenuation[(name - 0x1207) as usize] = v,
            0x1205..=0x1209 => self.error(INVALID_VALUE),
            _ => self.error(INVALID_ENUM),
        }
    }

    pub(super) fn set_material(&mut self, face: u32, name: u32, p: Color) {
        if LegacyParameter::Material(face).width(name).is_none() {
            return self.error(INVALID_ENUM);
        }
        if name == 0x1601 && !(0.0..=128.).contains(&p[0]) {
            return self.error(INVALID_VALUE);
        }
        self.finish_directional();
        self.lighting.update(face, name, p);
        // An AMBIENT_AND_DIFFUSE write may affect just the untracked
        // component of one face. Restore the tracked fields independently.
        self.track_material();
    }

    pub(super) fn track_material(&mut self) {
        if self.flags & COLOR_MATERIAL != 0 {
            let [r, g, b] = self.color;
            let l = &mut self.lighting;
            l.update(l.face, l.track, [r, g, b, self.alpha]);
        }
    }
}
