//! Device-independent retained rendering (deados_abi::graphics::frame).
//! The decoder checks every command's structure, enums and finite state
//! values before a backend sees it. Vertex values reach the device as
//! supplied: the device clips, and no value can address memory.
use super::device::{Error, Result};
use deados_abi::graphics::frame as f;

/// A nonempty copy region must fit before the backend resolves any offsets.
pub fn copy_fits([w, h]: [u32; 2], [x, y, width, height]: [u32; 4]) -> bool {
    width != 0
        && height != 0
        && x.checked_add(width).is_some_and(|right| right <= w)
        && y.checked_add(height).is_some_and(|bottom| bottom <= h)
}

/// Byte budget for backend objects, including inactive objects waiting
/// for reuse or for a destruction fence. The backend decides what to
/// charge. Failed insertions never consume credit.
pub struct Budget {
    limit: usize,
    current: usize,
    peak: usize,
}

impl Budget {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            current: 0,
            peak: 0,
        }
    }

    pub fn usage(&self) -> (usize, usize) {
        (self.current, self.peak)
    }

    /// Idle objects are expendable. Cap retention by both logical
    /// headroom and guest free RAM. This is not a host VRAM estimate.
    pub fn cache_target(&self, ceiling: usize, free_pages: usize) -> usize {
        ceiling
            .min((self.limit - self.current) / 4)
            .min(free_pages.saturating_mul(4096) / 16)
    }

    pub fn reserve<T>(&mut self, bytes: usize, insert: impl FnOnce() -> Option<T>) -> Option<T> {
        let next = self.current.checked_add(bytes)?;
        if next > self.limit {
            return None;
        }
        let value = insert()?;
        self.current = next;
        self.peak = self.peak.max(next);
        Some(value)
    }

    pub fn release(&mut self, bytes: usize) {
        self.current -= bytes;
    }
}

/// One validated STATE payload. The texture handle is unresolved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub flags: u32,
    pub blend: u32,
    pub alpha_ref: u32,
    /// Left, top, right and bottom, exclusive, in top-down rows.
    pub scissor: [u32; 4],
    pub offset: [u32; 2],
    pub texture: u32,
    pub second_texture: u32,
    pub sampler: u32,
    /// Present only for SEPARATE_SAMPLERS. Zero is a valid sampler.
    pub second_sampler: u32,
    pub border: [u32; 4],
    pub second_border: Option<[u32; 4]>,
    pub blend_color: [u32; 4],
    /// RGB8, red in the low byte; used with FOG.
    pub fog: u32,
    /// Two packed face states and the two 8-bit references.
    pub stencil: [u32; 3],
}

impl State {
    pub fn legacy_clamp(&self) -> bool {
        (self.flags & f::LIMIT_S != 0 && self.sampler & 3 == f::WRAP_BORDER)
            || (self.flags & f::LIMIT_T != 0 && self.sampler >> 2 & 3 == f::WRAP_BORDER)
            || (self.flags & f::SECOND_LIMIT_S != 0 && self.second_sampler & 3 == f::WRAP_BORDER)
            || (self.flags & f::SECOND_LIMIT_T != 0
                && self.second_sampler >> 2 & 3 == f::WRAP_BORDER)
    }

    pub fn depth_func(&self) -> u32 {
        (self.flags >> f::DEPTH_FUNC_SHIFT) & 7
    }
    pub fn alpha_func(&self) -> u32 {
        (self.flags >> f::ALPHA_FUNC_SHIFT) & 7
    }
    pub fn color_mask(&self) -> u32 {
        (self.flags >> f::COLOR_MASK_SHIFT) & 15
    }
    pub fn combine(&self) -> u32 {
        (self.flags >> f::COMBINE_SHIFT) & 15
    }
    /// Source RGB, destination RGB, source alpha and destination alpha
    /// factors, then the RGB and alpha equations.
    pub fn blend_terms(&self) -> [u32; 6] {
        let b = self.blend;
        [
            b & 15,
            (b >> 4) & 15,
            (b >> 8) & 15,
            (b >> 12) & 15,
            (b >> 16) & 7,
            (b >> 19) & 7,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    State(State),
    /// Buffers (1 color, 2 depth, 4 stencil with reference in bits 8..15), RGBA binary32 in [0, 1], depth
    /// binary64 in [0, 1] as low and high words.
    Clear {
        buffers: u32,
        color: [u32; 4],
        depth: [u32; 2],
    },
    /// Whole triangles with one vertex layout per command.
    Triangles(f::VertexColor, &'a [u32]),
    Directional(&'a [u32; f::DIRECTIONAL_WORDS], &'a [u32]),
}

fn finite(bits: u32) -> bool {
    bits & 0x7f80_0000 != 0x7f80_0000
}

/// Non-negative and at most one, compared on the IEEE-754 encoding.
fn unit(bits: u32) -> bool {
    bits <= 0x3f80_0000
}

pub fn decode_state(p: &[u32], width: u32, height: u32) -> Option<State> {
    let (p, second_border) = if p.first()? & f::SECOND_BORDER != 0 {
        let (words, color) = p.split_at_checked(f::SECOND_BORDER_COLOR)?;
        (words, Some(<[u32; 4]>::try_from(color).ok()?))
    } else {
        (p, None)
    };
    let (p, limits) = if p.len() > f::STATE_WORDS {
        if p.len() != f::PAIR_LIMITS + 1 || p[0] & f::SEPARATE_SAMPLERS == 0 {
            return None;
        }
        (&p[..f::STATE_WORDS], p[f::PAIR_LIMITS])
    } else {
        (p, 0)
    };
    let (base, extra) = p.split_at_checked(f::BASE_STATE_WORDS)?;
    let (extra, border) = if p.len() == f::STATE_WORDS {
        let (stencil, rgba) = extra.split_at(3);
        (stencil, <[u32; 4]>::try_from(rgba).ok()?)
    } else {
        (extra, [0; 4])
    };
    let stencil = match extra {
        [] | [0, 0, 0] => [0; 3],
        &[cw, ccw, refs] if cw & ccw & 1 != 0 && (cw | ccw) >> 29 == 0 && refs >> 16 == 0 => {
            [cw, ccw, refs]
        }
        _ => return None,
    };
    let &[
        flags,
        blend,
        alpha_ref,
        lt,
        rb,
        factor,
        units,
        texture,
        sampler,
        r,
        g,
        b,
        a,
        fog,
    ] = base
    else {
        return None;
    };
    let pair = f::texture_pair(flags >> f::COMBINE_SHIFT & 15);
    let (sampler, second_sampler) = if flags & f::SEPARATE_SAMPLERS != 0 {
        if !pair {
            return None;
        }
        (
            sampler & 0xffff | limits << 16,
            sampler >> 16 | limits & 0xffff_0000,
        )
    } else {
        (sampler, 0)
    };
    let s = State {
        flags,
        blend,
        alpha_ref,
        scissor: [lt & 0xffff, lt >> 16, rb & 0xffff, rb >> 16],
        offset: [factor, units],
        texture,
        sampler,
        second_sampler,
        border,
        second_border,
        blend_color: [r, g, b, a],
        fog: if pair { 0 } else { fog },
        second_texture: if pair { fog } else { 0 },
        stencil,
    };
    let [sr, dr, sa, da, er, ea] = s.blend_terms();
    let [left, top, right, bottom] = s.scissor;
    // A limited border is only equivalent to legacy clamp when both
    // spatial filters are linear. Nearest would need edge addressing.
    let axis = |sampler, limit, wrap| {
        flags & limit == 0
            || texture != 0
                && match wrap {
                    f::WRAP_MIRROR => true,
                    f::WRAP_BORDER => {
                        let both = f::MIN_LINEAR | f::MAG_LINEAR;
                        sampler & both == both
                    }
                    _ => false,
                }
    };
    let valid = flags & !f::FLAGS_MASK == 0
        && axis(sampler, f::LIMIT_S, sampler & 3)
        && axis(sampler, f::LIMIT_T, sampler >> 2 & 3)
        && axis(second_sampler, f::SECOND_LIMIT_S, second_sampler & 3)
        && axis(second_sampler, f::SECOND_LIMIT_T, second_sampler >> 2 & 3)
        && second_border.is_none_or(|rgba| {
            f::uses_border(sampler)
                && f::uses_border(second_sampler)
                && rgba.into_iter().all(finite)
        })
        && s.combine() < f::COMBINES
        && f::samples_texture(s.combine()) == (texture != 0)
        && (s.combine() != f::COMBINE_PRODUCT || flags & f::FOG == 0 && sampler == 0)
        && blend >> 22 == 0
        && [sr, dr, sa, da].iter().all(|&k| k <= f::INV_CONST_ALPHA)
        && er <= f::MAX
        && ea <= f::MAX
        && unit(alpha_ref)
        && left <= right
        && right <= width
        && top <= bottom
        && bottom <= height
        && finite(factor)
        && finite(units)
        && f::valid_sampler(sampler)
        && f::valid_sampler(second_sampler)
        && (border == [0; 4]
            || texture != 0
                && (f::uses_border(sampler) || f::uses_border(second_sampler))
                && border.into_iter().all(finite))
        && s.blend_color.iter().all(|&c| unit(c))
        && s.fog >> 24 == 0
        && (flags & f::FILTER_UNORM8 == 0
            || flags & (f::FOG | f::LIMIT_S | f::LIMIT_T) == 0
                && (f::COMBINE_MODULATE..=f::COMBINE_REPLACE_ALPHA).contains(&s.combine())
                && sampler & (f::MIN_LINEAR | f::MAG_LINEAR) != 0
                && sampler >> f::MIP_SHIFT & 3 == f::MIP_NONE)
        && (!pair
            || s.second_texture != 0
                && flags & f::FOG == 0
                && (flags & f::SEPARATE_SAMPLERS != 0
                    || flags & (f::LIMIT_S | f::LIMIT_T) == 0
                        && sampler >> f::MIP_SHIFT & 3 == f::MIP_NONE));
    valid.then_some(s)
}

/// Iterate over one submission. Any malformed command ends the stream
/// with an error. Commands before it have already been returned.
/// Every stream must set state before its first triangles: device state
/// left by an earlier stream can belong to another process.
pub struct Decoder<'a> {
    words: &'a [u32],
    width: u32,
    height: u32,
    state: bool,
    stencil: bool,
    directional: bool,
}

impl<'a> Decoder<'a> {
    pub fn new(words: &'a [u32], width: u32, height: u32) -> Self {
        Self {
            words,
            width,
            height,
            state: false,
            stencil: false,
            directional: false,
        }
    }

    /// Backends that only accept completed vertex colors must reject the
    /// entire stream before encoding any draws.
    pub fn with_directional(mut self) -> Self {
        self.directional = true;
        self
    }

    /// Recognize an entire one-triangle pass, never a prefix of a batch.
    pub fn surface_triangle(mut self) -> Option<(State, &'a [u32])> {
        let Command::State(s) = self.next()?.ok()? else {
            return None;
        };
        let Command::Triangles(f::VertexColor::Unorm8, vertices) = self.next()?.ok()? else {
            return None;
        };
        (self.words.is_empty()
            && vertices.len() == 3 * f::VERTEX_WORDS
            && s.combine() == f::COMBINE_REPLACE
            && s.texture & f::SURFACE_VIEW != 0)
            .then_some((s, vertices))
    }

    pub fn for_surface(words: &'a [u32], width: u32, height: u32, kind: f::DepthFormat) -> Self {
        Self {
            stencil: kind == f::DepthFormat::Unorm24Stencil8,
            ..Self::new(words, width, height)
        }
    }
}

impl<'a> Iterator for Decoder<'a> {
    type Item = Result<Command<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        let (&header, rest) = self.words.split_first()?;
        let n = (header >> 8) as usize;
        let Some((payload, rest)) = (n <= rest.len()).then(|| rest.split_at(n)) else {
            self.words = &[];
            return Some(Err(Error::InvalidParameter));
        };
        self.words = rest;
        let command = match header & 255 {
            f::STATE => {
                self.state = true;
                decode_state(payload, self.width, self.height)
                    .filter(|s| self.stencil || s.stencil == [0; 3])
                    .map(Command::State)
            }
            f::CLEAR => match *payload {
                [buffers, r, g, b, a, lo, hi]
                    if ((1..=3).contains(&buffers)
                        || self.stencil && buffers & 4 != 0 && buffers & !0xff07 == 0)
                        && [r, g, b, a].iter().all(|&c| unit(c))
                        && (u64::from(hi) << 32 | u64::from(lo)) <= 0x3ff0_0000_0000_0000 =>
                {
                    Some(Command::Clear {
                        buffers,
                        color: [r, g, b, a],
                        depth: [lo, hi],
                    })
                }
                _ => None,
            },
            f::TRIANGLES_LIT if self.directional && self.state => payload
                .split_first_chunk::<{ f::DIRECTIONAL_WORDS }>()
                .and_then(|(lights, data)| {
                    (!data.is_empty()
                        && data.len() % (3 * f::FLOAT_VERTEX_WORDS) == 0
                        && matches!(lights[3], 0 | 0x3f80_0000)
                        && matches!(lights[7], 0 | 0x3f80_0000)
                        && lights.iter().copied().all(f::lighting_value)
                        && data
                            .chunks_exact(f::FLOAT_VERTEX_WORDS)
                            .all(|v| v[7] == 0 && v[4..7].iter().copied().all(f::lighting_value)))
                    .then_some(Command::Directional(lights, data))
                }),
            f::TRIANGLES if self.state && n != 0 && n % (3 * f::VERTEX_WORDS) == 0 => {
                Some(Command::Triangles(f::VertexColor::Unorm8, payload))
            }
            f::TRIANGLES_F32
                if self.state
                    && n != 0
                    && n % (3 * f::FLOAT_VERTEX_WORDS) == 0
                    && payload.chunks_exact(f::FLOAT_VERTEX_WORDS).all(|v| {
                        v[4..8]
                            .iter()
                            .all(|&bits| unit(bits) || bits == 0x8000_0000)
                    }) =>
            {
                Some(Command::Triangles(f::VertexColor::Float32, payload))
            }
            _ => None,
        };
        if command.is_none() {
            self.words = &[];
        }
        Some(command.ok_or(Error::InvalidParameter))
    }
}

/// Process-owned handles. A handle value is never reused while the table
/// lives, so a stale handle cannot name a later object. The slot index
/// selects fixed device names, which a backend may reuse after release.
pub struct Table<T, S> {
    slots: S,
    serial: u32,
    _value: core::marker::PhantomData<T>,
}

/// Only a retired slot can relieve a quota or table shortage. A parked
/// object still owns its device names until destruction has completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Vacant(usize),
    Evict(usize),
    Blocked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Slot<T> {
    pub owner: u32,
    pub id: u32,
    pub value: T,
}

impl<T: Copy + Default, S: AsMut<[Slot<T>]> + AsRef<[Slot<T>]>> Table<T, S> {
    /// Every slot must start empty: a zero owner marks a free slot.
    pub fn new(slots: S) -> Self {
        Self {
            slots,
            serial: 0,
            _value: core::marker::PhantomData,
        }
    }

    /// Rebuilt devices must never recycle a name from a lost context.
    pub fn last_handle(&self) -> u32 {
        self.serial
    }

    pub fn resume_after(&mut self, serial: u32) {
        self.serial = self.serial.max(serial);
    }

    pub fn into_slots(self) -> S {
        self.slots
    }

    /// A process at quota can only benefit from retiring its own
    /// storage. Prefer its own cache even on global slot exhaustion.
    pub fn admission(&self, owner: u32, quota: usize) -> Admission {
        if owner == 0 || quota == 0 || self.serial >= 0x7fff_ffff {
            return Admission::Blocked;
        }
        let slots = self.slots.as_ref();
        let used = slots.iter().filter(|s| s.owner == owner).count();
        if used < quota
            && let Some(i) = slots.iter().position(|s| s.owner == 0)
        {
            return Admission::Vacant(i);
        }
        if let Some((i, ..)) = self.parked(Some(owner)) {
            return Admission::Evict(i);
        }
        if used < quota
            && let Some((i, ..)) = self.parked(None)
        {
            return Admission::Evict(i);
        }
        Admission::Blocked
    }

    pub fn insert(&mut self, owner: u32, value: T, quota: usize) -> Option<(u32, usize)> {
        let Admission::Vacant(index) = self.admission(owner, quota) else {
            return None;
        };
        Some(self.assign(index, owner, value))
    }

    /// The backend may rank free storage by reuse cost. It cannot
    /// override ownership, quota or generation checks.
    pub fn insert_ranked<K: Ord>(
        &mut self,
        owner: u32,
        value: T,
        quota: usize,
        mut cost: impl FnMut(usize) -> K,
    ) -> Option<(u32, usize)> {
        let Admission::Vacant(_) = self.admission(owner, quota) else {
            return None;
        };
        let index = self
            .slots
            .as_ref()
            .iter()
            .enumerate()
            .filter(|(_, s)| s.owner == 0)
            .min_by_key(|(i, _)| cost(*i))?
            .0;
        Some(self.assign(index, owner, value))
    }

    fn assign(&mut self, index: usize, owner: u32, value: T) -> (u32, usize) {
        self.serial += 1;
        self.slots.as_mut()[index] = Slot {
            owner,
            id: self.serial,
            value,
        };
        (self.serial, index)
    }

    pub fn find(&self, owner: u32, id: u32) -> Option<(usize, T)> {
        if owner == 0 || id == 0 {
            return None;
        }
        self.slots
            .as_ref()
            .iter()
            .position(|s| s.owner == owner && s.id == id)
            .map(|i| (i, self.slots.as_ref()[i].value))
    }

    /// Drop the public name but keep the device slot charged to its owner.
    /// No client lookup can address id zero. Only the same owner may revive
    /// an exact match, with a new generation and ordered device access.
    pub fn park(&mut self, owner: u32, id: u32) -> Option<usize> {
        let (index, _) = self.find(owner, id)?;
        self.slots.as_mut()[index].id = 0;
        Some(index)
    }

    pub fn parked(&self, owner: Option<u32>) -> Option<(usize, u32, T)> {
        self.slots
            .as_ref()
            .iter()
            .enumerate()
            .find(|(_, s)| s.owner != 0 && s.id == 0 && owner.is_none_or(|pid| s.owner == pid))
            .map(|(i, s)| (i, s.owner, s.value))
    }

    pub fn revive(&mut self, owner: u32, value: T) -> Option<(u32, usize)>
    where
        T: Eq,
    {
        if owner == 0 || self.serial >= 0x7fff_ffff {
            return None;
        }
        let index = self
            .slots
            .as_ref()
            .iter()
            .position(|s| s.owner == owner && s.id == 0 && s.value == value)?;
        self.serial += 1;
        self.slots.as_mut()[index].id = self.serial;
        Some((self.serial, index))
    }

    pub fn discard_parked(&mut self, index: usize) -> Option<T> {
        let s = self.slots.as_mut().get_mut(index)?;
        if s.owner == 0 || s.id != 0 {
            return None;
        }
        Some(core::mem::take(s).value)
    }

    /// Resolve a texture operand without allowing a live surface view
    /// to alias the current output, another owner or a retired handle.
    pub fn sampled_slot<U: Copy + Default, R: AsMut<[Slot<U>]> + AsRef<[Slot<U>]>>(
        &self,
        owner: u32,
        handle: u32,
        surfaces: &Table<U, R>,
        target: usize,
        surface_sampling: bool,
    ) -> Option<usize> {
        if handle & f::SURFACE_VIEW == 0 {
            return self.find(owner, handle).map(|(slot, _)| slot);
        }
        let (slot, _) = surfaces.find(owner, handle ^ f::SURFACE_VIEW)?;
        (surface_sampling && slot != target).then(|| self.slots.as_ref().len() + slot)
    }

    pub fn set(&mut self, index: usize, value: T) {
        self.slots.as_mut()[index].value = value;
    }

    pub fn remove(&mut self, owner: u32, id: u32) -> Option<(usize, T)> {
        let (index, value) = self.find(owner, id)?;
        self.slots.as_mut()[index] = Slot::default();
        Some((index, value))
    }

    /// Parked slots have no public name, but still require device teardown.
    pub fn owns_storage(&self, owner: u32) -> bool {
        owner != 0 && self.slots.as_ref().iter().any(|s| s.owner == owner)
    }

    /// The next slot held by the owner, for teardown one at a time.
    pub fn first(&self, owner: u32) -> Option<(usize, u32, T)> {
        if owner == 0 {
            return None;
        }
        let slots = self.slots.as_ref();
        let i = slots.iter().position(|s| s.owner == owner && s.id != 0)?;
        Some((i, slots[i].id, slots[i].value))
    }

    pub fn used(&self) -> usize {
        self.slots.as_ref().iter().filter(|s| s.owner != 0).count()
    }

    pub fn occupied(&self, index: usize) -> bool {
        self.slots.as_ref().get(index).is_some_and(|s| s.owner != 0)
    }
}

/// Binary32 encodings of n / 255, built without kernel FP state.
pub const UNORM8: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i as f32 / 255.0).to_bits();
        i += 1;
    }
    table
};

/// Fog color of a STATE as binary32 RGBA with opaque alpha.
pub fn fog_color(s: &State) -> [u32; 4] {
    let channel = |shift: u32| UNORM8[(s.fog >> shift & 0xff) as usize];
    [channel(0), channel(8), channel(16), UNORM8[255]]
}

/// Exact binary32 encoding of n / 2 for 1 <= n < 2^24, without the FPU.
pub fn half_bits(n: u32) -> u32 {
    debug_assert!(n != 0 && n < 1 << 24);
    let e = 31 - n.leading_zeros();
    let mantissa = (n << (23 - e)) & 0x7f_ffff;
    // n has exponent e. Halving lowers the biased exponent by one.
    ((126 + e) << 23) | mantissa
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    #[test]
    fn copy_bounds_include_the_last_pixel_and_reject_wraparound() {
        assert!(copy_fits([67, 7], [0, 0, 67, 7]));
        assert!(copy_fits([67, 7], [66, 6, 1, 1]));
        for rect in [
            [0, 0, 0, 1],
            [1, 1, 1, 0],
            [1, 0, 67, 7],
            [0, 1, 67, 7],
            [u32::MAX, 0, 1, 1],
            [0, 6, 1, u32::MAX],
        ] {
            assert!(!copy_fits([67, 7], rect));
        }
    }

    fn state(flags: u32, texture: u32) -> Vec<u32> {
        let mut words = vec![
            f::STATE | (f::STATE_WORDS as u32) << 8,
            flags,
            0,
            0,
            0,
            64 | 48 << 16,
        ];
        words.resize(1 + f::STATE_WORDS, 0);
        words[8] = texture;
        words
    }

    #[test]
    fn rounded_spatial_filters_require_one_base_level_and_an_ordinary_combine() {
        let flags = f::FILTER_UNORM8 | f::COMBINE_MODULATE << f::COMBINE_SHIFT;
        let mut words = state(flags, 7);
        let parse = |w: &[u32]| decode_state(&w[1..], 64, 48);
        assert!(parse(&words).is_none());
        words[9] = f::MAG_LINEAR | f::WRAP_MIRROR;
        assert!(parse(&words).is_some());
        for extra in [f::FOG, f::LIMIT_S] {
            words[1] = flags | extra;
            assert!(parse(&words).is_none());
        }
        words[1] = flags;
        words[9] |= f::MIP_NEAREST << f::MIP_SHIFT;
        assert!(parse(&words).is_none());
        words[9] = f::MIN_LINEAR;
        words[1] = f::FILTER_UNORM8 | f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT;
        words[1 + f::SECOND_TEXTURE] = 11;
        assert!(parse(&words).is_none());
    }

    #[test]
    fn sampler_limits_validate_both_halves_before_device_submission() {
        let flags = f::SEPARATE_SAMPLERS | f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT;
        let mut words = state(flags, 7);
        words[1 + f::SECOND_TEXTURE] = 9;
        words[0] = f::STATE | ((f::PAIR_LIMITS + 1) as u32) << 8;
        let a = f::MIP_LINEAR << f::MIP_SHIFT | 0xf8 << f::LOD_BIAS_SHIFT;
        let b = f::MIP_NEAREST << f::MIP_SHIFT | 4 << f::LOD_BIAS_SHIFT;
        words[9] = a | b << 16;
        words.push(4 | 9 << 8 | 12 << 16 | 21 << 24);
        let parse = |w: &[u32]| match Decoder::new(w, 64, 48).next()? {
            Ok(Command::State(s)) => Some(s),
            _ => None,
        };
        let s = parse(&words).unwrap();
        assert_eq!(s.sampler, a | 4 << 16 | 9 << 24);
        assert_eq!(s.second_sampler, b | 12 << 16 | 21 << 24);
        for shift in [0, 16] {
            for bits in [8 | 8 << 8, f::LAST_LOD + 1, (f::LAST_LOD + 2) << 8] {
                words[1 + f::PAIR_LIMITS] = bits << shift;
                assert!(parse(&words).is_none());
            }
            words[9] = a | b << 16;
            words[9] &= !(3 << (shift + f::MIP_SHIFT));
            words[1 + f::PAIR_LIMITS] = 1 << (shift + 8);
            assert!(parse(&words).is_none());
            words[9] = a | b << 16;
        }
        words[1] &= !f::SEPARATE_SAMPLERS;
        words[9] = 0;
        assert!(parse(&words).is_none());
        assert!(parse(&words[..words.len() - 1]).is_none());
    }

    #[test]
    fn paired_coordinates_and_borders_are_validated_per_unit() {
        let flags = f::SEPARATE_SAMPLERS | f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT;
        let mut words = state(flags | f::LIMIT_S | f::SECOND_LIMIT_T | f::SECOND_BORDER, 2);
        words[1 + f::SECOND_TEXTURE] = 4;
        let first = f::WRAP_MIRROR | f::WRAP_BORDER << 2;
        let second = f::WRAP_BORDER << 2 | f::MIN_LINEAR | f::MAG_LINEAR;
        words[9] = first | second << 16;
        words[1 + f::BORDER_COLOR] = 1f32.to_bits();
        words.push(0);
        let color = [0., 0.5, 0.75, 1.].map(f32::to_bits);
        words.extend_from_slice(&color);
        let parse = |w: &[u32]| decode_state(&w[1..], 64, 48);
        let s = parse(&words).unwrap();
        assert_eq!(s.second_border, Some(color));
        for n in 1..words.len() {
            assert!(parse(&words[..n]).is_none());
        }
        for (index, bad) in [
            (1, words[1] ^ f::SECOND_BORDER),
            (1, words[1] ^ f::SEPARATE_SAMPLERS),
            (1, words[1] | f::FOG),
            (1, words[1] | f::SECOND_LIMIT_S),
            (9, words[9] ^ (f::MIN_LINEAR << 16)),
            (9, words[9] ^ (f::MAG_LINEAR << 16)),
            (9, words[9] ^ (f::WRAP_BORDER << 2)),
            (1 + f::BORDER_COLOR, f32::INFINITY.to_bits()),
            (1 + f::SECOND_BORDER_COLOR + 3, f32::NAN.to_bits()),
        ] {
            let mut malformed = words.clone();
            malformed[index] = bad;
            assert!(parse(&malformed).is_none());
        }
        words.truncate(1 + f::STATE_WORDS);
        words[1] &= !f::SECOND_BORDER;
        assert_eq!(parse(&words).unwrap().second_border, None);
        words[1] = f::COMBINE_REPLACE << f::COMBINE_SHIFT | f::SECOND_LIMIT_T;
        words[9] = first;
        assert!(parse(&words).is_none());
    }

    #[test]
    fn separate_samplers_need_two_views_and_validate_each_filter() {
        let flags = f::SEPARATE_SAMPLERS | f::COMBINE_TEXTURE_MUL << f::COMBINE_SHIFT;
        let mut words = state(flags, 7);
        let parse = |w: &[u32]| decode_state(&w[1..], 64, 48);
        words[1 + f::SECOND_TEXTURE] = 7;
        let first = f::MIN_LINEAR | 0xf8 << f::LOD_BIAS_SHIFT;
        let second = f::MAG_LINEAR | f::WRAP_BORDER | 8 << f::LOD_BIAS_SHIFT;
        words[9] = first | second << 16;
        words[1 + f::BORDER_COLOR] = 1f32.to_bits();
        let s = parse(&words).unwrap();
        assert_eq!((s.sampler, s.second_sampler), (first, second));
        assert_eq!(
            (f::lod_bias(s.sampler), f::lod_bias(s.second_sampler)),
            (-8, 8)
        );
        let nearest = f::MIP_NEAREST << f::MIP_SHIFT;
        for (a, b) in [(nearest, 0), (0, nearest), (nearest, nearest)] {
            words[9] = first | a | (second | b) << 16;
            let s = parse(&words).unwrap();
            assert_eq!((s.sampler, s.second_sampler), (first | a, second | b));
        }
        for shift in [0, 16] {
            words[9] = first | second << 16 | 3 << (shift + f::MIP_SHIFT);
            assert!(parse(&words).is_none());
        }
        words[9] = first;
        assert!(parse(&words).is_none());
        words[1 + f::BORDER_COLOR] = 0;
        assert_eq!(parse(&words).unwrap().second_sampler, 0);
        words[1] = f::SEPARATE_SAMPLERS | f::COMBINE_REPLACE << f::COMBINE_SHIFT;
        words[1 + f::SECOND_TEXTURE] = 0;
        assert!(parse(&words).is_none());
    }

    #[test]
    fn shared_sampler_requires_both_handles_and_base_level_sampling() {
        for mode in [
            f::COMBINE_TEXTURE_ADD,
            f::COMBINE_TEXTURE_MUL,
            f::COMBINE_TEXTURE_ADD_RGB,
            f::COMBINE_MODULATE_TEXTURE,
            f::COMBINE_TEXTURE_MUL_COLOR,
        ] {
            let mut words = state(mode << f::COMBINE_SHIFT, 7);
            let parse = |w: &[u32]| decode_state(&w[1..], 64, 48);
            assert!(parse(&words).is_none());
            words[1 + f::SECOND_TEXTURE] = 0xff00_0017;
            let s = parse(&words).unwrap();
            assert_eq!((s.texture, s.second_texture, s.fog), (7, 0xff00_0017, 0));
            for (i, value) in [
                (8, 0),
                (1, words[1] | f::FOG),
                (9, f::MIP_NEAREST << f::MIP_SHIFT),
            ] {
                let mut bad = words.clone();
                bad[i] = value;
                assert!(parse(&bad).is_none());
            }
            words[9] = f::WRAP_MIRROR;
            words[1] |= f::LIMIT_S;
            assert!(parse(&words).is_none());
        }
    }

    #[test]
    fn product_uses_both_varyings_without_sampling_or_fog() {
        let mut words = [0; f::STATE_WORDS];
        let mode = f::COMBINE_PRODUCT << f::COMBINE_SHIFT;
        words[0] = mode;
        let decode = |words: &[u32]| decode_state(words, 32, 32);
        assert_eq!(decode(&words).unwrap().combine(), f::COMBINE_PRODUCT);
        for (i, value) in [
            (0, mode | f::FOG),
            (0, mode | f::LIMIT_T),
            (0, f::COMBINES << f::COMBINE_SHIFT),
            (7, 42),
            (8, f::MIN_LINEAR),
        ] {
            let mut bad = words;
            bad[i] = value;
            assert!(decode(&bad).is_none());
        }
    }

    #[test]
    fn coordinate_limits_require_a_compatible_textured_axis() {
        let flags = f::COMBINE_REPLACE << f::COMBINE_SHIFT;
        for (limit, shift) in [(f::LIMIT_S, 0), (f::LIMIT_T, 2)] {
            let mut words = state(flags | limit, 1);
            let draw = &mut words[1..];
            let decode = |payload: &[u32]| decode_state(payload, 64, 48);
            for mode in [f::WRAP_EDGE, f::WRAP_REPEAT] {
                draw[8] = mode << shift;
                assert!(decode(draw).is_none());
            }
            draw[8] = f::WRAP_MIRROR << shift;
            assert!(!decode(draw).unwrap().legacy_clamp());
            for filter in [0, f::MIN_LINEAR, f::MAG_LINEAR] {
                draw[8] = f::WRAP_BORDER << shift | filter;
                assert!(decode(draw).is_none());
            }
            draw[8] |= f::MIN_LINEAR;
            assert!(decode(draw).unwrap().legacy_clamp());
            draw[0] = limit;
            draw[7] = 0;
            assert!(decode(draw).is_none());
        }
    }

    #[test]
    fn border_requires_a_textured_sampler_and_four_finite_channels() {
        let mut words = state(f::COMBINE_MODULATE << f::COMBINE_SHIFT, 1);
        let payload = &mut words[1..];
        payload[8] = f::WRAP_BORDER << 2;
        let decode = |p: &[u32]| decode_state(p, 64, 48);
        for n in [14, 17, 21] {
            assert_eq!(decode(&payload[..n]).unwrap().border, [0; 4]);
        }
        for n in [15, 16, 18, 19, 20] {
            assert!(decode(&payload[..n]).is_none());
        }
        let rgba = [-0.5f32, 0.25, 1., 0.].map(f32::to_bits);
        payload[f::BORDER_COLOR..].copy_from_slice(&rgba);
        assert_eq!(decode(payload).unwrap().border, rgba);
        for i in 0..4 {
            payload[f::BORDER_COLOR + i] = f32::NAN.to_bits();
            assert!(decode(payload).is_none());
            payload[f::BORDER_COLOR + i] = rgba[i];
        }
        payload[8] = f::WRAP_MIRROR;
        assert!(decode(payload).is_none());
        payload[8] = f::WRAP_BORDER;
        payload[0] = 0;
        payload[7] = 0;
        assert!(decode(payload).is_none());
    }

    #[test]
    fn directional_triangles_require_state_constants_and_complete_normals() {
        let mut words = state(0, 0);
        let at = words.len();
        let data = at + 1 + f::DIRECTIONAL_WORDS;
        let n = f::DIRECTIONAL_WORDS + 36;
        words.push(f::TRIANGLES_LIT | (n as u32) << 8);
        words.resize(data + 36, 0);
        words[at + 4] = 1f32.to_bits();
        words[data + 6] = (-1f32).to_bits();
        let valid = |w: &[u32]| {
            Decoder::new(w, 64, 48)
                .with_directional()
                .all(|c| c.is_ok())
        };
        assert!(valid(&words));
        words[at + 8] = 1f32.to_bits();
        assert!(valid(&words));
        assert!(!valid(&words[at..]));
        assert!(Decoder::new(&words, 64, 48).last().unwrap().is_err());
        for (i, bad) in [
            (at + 4, 2f32),
            (at + 8, 0.5),
            (data - 1, f32::INFINITY),
            (data + 4, f32::NAN),
            (data + 7, 1.),
            (data + 30, -65537.),
        ] {
            let old = core::mem::replace(&mut words[i], bad.to_bits());
            assert!(!valid(&words));
            words[i] = old;
        }
        for len in [
            0,
            f::DIRECTIONAL_WORDS - 1,
            f::DIRECTIONAL_WORDS,
            n - 1,
            n + 1,
        ] {
            words[at] = f::TRIANGLES_LIT | (len as u32) << 8;
            words.resize(at + 1 + len, 0);
            assert!(!valid(&words));
        }
    }

    #[test]
    fn mixed_vertex_colors_preserve_layout_and_require_whole_triangles() {
        let mut words = state(0, 0);
        let at = words.len();
        words.push(f::TRIANGLES_F32 | 36 << 8);
        words.extend_from_slice(&[0; 36]);
        words[at + 5] = 0.003f32.to_bits();
        words[at + 32] = 1f32.to_bits();
        let decode = |stream: &[u32]| Decoder::new(stream, 64, 48).all(|cmd| cmd.is_ok());
        assert!(!decode(&words[at..]));
        assert!(decode(&words));
        for n in [0, 27, 35, 37] {
            let mut short = words[..=at].to_vec();
            short[at] = f::TRIANGLES_F32 | n << 8;
            short.resize(at + 1 + n as usize, 0);
            assert!(!decode(&short));
        }
        words.push(f::TRIANGLES | 27 << 8);
        words.extend_from_slice(&[0; 27]);
        let commands: Vec<_> = Decoder::new(&words, 64, 48).collect::<Result<_>>().unwrap();
        assert!(
            matches!(commands[1], Command::Triangles(f::VertexColor::Float32, t)
            if t.len() == 36 && t[4] == 0.003f32.to_bits())
        );
        assert!(
            matches!(commands[2], Command::Triangles(f::VertexColor::Unorm8, t) if t.len() == 27)
        );
        for value in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
            words[at + 32] = value.to_bits();
            assert!(!decode(&words));
        }
    }

    #[test]
    fn decoder_accepts_complete_commands_in_order() {
        let mut words = state(f::DEPTH_TEST | 3 << f::DEPTH_FUNC_SHIFT, 0);
        words.extend_from_slice(&[
            f::CLEAR | 7 << 8,
            3,
            0,
            0x3f80_0000,
            0,
            0x3f80_0000,
            0,
            0x3ff0_0000,
        ]);
        words.push(f::TRIANGLES | 27 << 8);
        words.extend((0..27).map(|i| i as u32));
        let commands: Vec<_> = Decoder::new(&words, 64, 48).collect::<Result<_>>().unwrap();
        let Command::State(s) = commands[0] else {
            panic!("state");
        };
        assert_eq!(s.depth_func(), 3);
        assert_eq!(s.scissor, [0, 0, 64, 48]);
        assert!(matches!(
            commands[1],
            Command::Clear {
                buffers: 3,
                depth: [0, 0x3ff0_0000],
                ..
            }
        ));
        assert!(
            matches!(commands[2], Command::Triangles(f::VertexColor::Unorm8, t) if t.len() == 27 && t[26] == 26)
        );
    }

    #[test]
    fn stencil_requires_a_packed_surface_and_both_valid_faces() {
        let valid =
            |words: &[u32], kind| Decoder::for_surface(words, 64, 48, kind).all(|c| c.is_ok());
        let packed = f::DepthFormat::Unorm24Stencil8;
        let mut words = state(0, 0);
        let mut old = words[..1 + f::BASE_STATE_WORDS].to_vec();
        old[0] = f::STATE | (f::BASE_STATE_WORDS as u32) << 8;
        assert!(valid(&old, packed));
        words[1 + f::STENCIL_CW] = f::stencil_face(2, [0, 1, 2], 15, 240);
        assert!(!valid(&words, packed));
        words[1 + f::STENCIL_CCW] = f::stencil_face(6, [3, 4, 5], 255, 0);
        words[1 + f::STENCIL_REFS] = 0xff80;
        assert!(valid(&words, packed));
        assert!(!valid(&words, f::DepthFormat::Unorm16));
        assert!(!valid(&words, f::DepthFormat::Float32));
        for (i, bit) in [
            (f::STENCIL_CW, 29),
            (f::STENCIL_CCW, 31),
            (f::STENCIL_REFS, 16),
        ] {
            let mut bad = words.clone();
            bad[1 + i] |= 1 << bit;
            assert!(!valid(&bad, packed));
        }
        let clear = |mask| [f::CLEAR | 7 << 8, mask, 0, 0, 0, 0, 0, 0];
        assert!(valid(&clear(0xa507), packed));
        assert!(!valid(&clear(0xa504), f::DepthFormat::Float32));
        for mask in [0x10004, 0xa502, 0x0c, 0] {
            assert!(!valid(&clear(mask), packed));
        }
    }

    #[test]
    fn decoder_rejects_malformed_commands_and_stops() {
        let truncated = [f::TRIANGLES | 27 << 8, 0, 0];
        let mut d = Decoder::new(&truncated, 8, 8);
        assert_eq!(d.next(), Some(Err(Error::InvalidParameter)));
        assert_eq!(d.next(), None);
        // Partial triangle, out-of-range scissor, texture without combine,
        // clear depth above one and an unknown opcode.
        let partial = [f::TRIANGLES | 18 << 8; 19];
        let mut wide = state(0, 0);
        wide[5] = 65 | 48 << 16;
        let unbound = state(0, 7);
        let far = [f::CLEAR | 7 << 8, 2, 0, 0, 0, 0, 0, 0x3ff0_0001];
        let unknown = [9];
        // Whole triangles still need this stream's own state first.
        let mut stateless = vec![f::TRIANGLES | 27 << 8];
        stateless.extend([0; 27]);
        for words in [&partial[..], &wide, &unbound, &far, &unknown, &stateless] {
            assert!(Decoder::new(words, 64, 48).any(|c| c.is_err()));
        }
        let mut textured = state(f::COMBINE_MODULATE << f::COMBINE_SHIFT, 7);
        assert!(Decoder::new(&textured, 64, 48).all(|c| c.is_ok()));
        // Signed bias is independent of both unsigned limits.
        textured[9] = f::WRAP_MIRROR
            | f::WRAP_MIRROR << 2
            | f::MIP_LINEAR << f::MIP_SHIFT
            | 0xf8 << f::LOD_BIAS_SHIFT;
        assert!(Decoder::new(&textured, 64, 48).all(|c| c.is_ok()));
        assert_eq!(f::lod_bias(textured[9]), -8);
        let mip = textured[9];
        assert_eq!((f::lod_min(mip), f::lod_max(mip)), (0, f::LAST_LOD));
        textured[9] |= 12 << f::LOD_MIN_SHIFT | 21 << f::LOD_MAX_SHIFT;
        assert!(Decoder::new(&textured, 64, 48).all(|c| c.is_ok()));
        assert_eq!(
            (
                f::lod_bias(textured[9]),
                f::lod_min(textured[9]),
                f::lod_max(textured[9])
            ),
            (-8, 12, 20)
        );
        for sampler in [
            3 << f::MIP_SHIFT,
            1 << f::LOD_MIN_SHIFT,
            mip | 1 << f::LOD_MIN_SHIFT | 1 << f::LOD_MAX_SHIFT,
            mip | (f::LAST_LOD + 1) << f::LOD_MIN_SHIFT,
            mip | (f::LAST_LOD + 2) << f::LOD_MAX_SHIFT,
        ] {
            textured[9] = sampler;
            assert!(Decoder::new(&textured, 64, 48).any(|c| c.is_err()));
        }
        textured[9] = 0;
        // Fog takes an RGB8 color; the top byte stays zero.
        textured[1] |= f::FOG;
        textured[14] = 0x00ff_8040;
        let commands: Vec<_> = Decoder::new(&textured, 64, 48)
            .collect::<Result<_>>()
            .unwrap();
        assert!(matches!(commands[0], Command::State(s) if s.fog == 0x00ff_8040));
        textured[14] = 0xff00_0000;
        assert!(Decoder::new(&textured, 64, 48).any(|c| c.is_err()));
        textured[14] = 0;
        textured[1] = 1 << 24 | f::COMBINE_MODULATE << f::COMBINE_SHIFT;
        assert!(Decoder::new(&textured, 64, 48).any(|c| c.is_err()));
        textured[1] = f::COMBINE_MODULATE << f::COMBINE_SHIFT;
        textured[3] = 0x7fc0_0000; // NaN alpha reference
        assert!(Decoder::new(&textured, 64, 48).any(|c| c.is_err()));
    }

    #[test]
    fn surface_views_are_scoped_to_owner_and_exclude_the_draw_target() {
        let mut textures = Table::new([Slot::default(); 4]);
        let mut surfaces = Table::new([Slot::default(); 2]);
        let texture = textures.insert(1, (), 4).unwrap().0;
        let (source, slot) = surfaces.insert(1, (), 2).unwrap();
        let (_, target) = surfaces.insert(1, (), 2).unwrap();
        assert_eq!(texture, source);
        let view = source | f::SURFACE_VIEW;
        assert_eq!(
            textures.sampled_slot(1, texture, &surfaces, slot, false),
            Some(0)
        );
        assert_eq!(
            textures.sampled_slot(1, view, &surfaces, target, true),
            Some(4 + slot)
        );
        for (owner, output, enabled) in [(2, target, true), (1, slot, true), (1, target, false)] {
            assert_eq!(
                textures.sampled_slot(owner, view, &surfaces, output, enabled),
                None
            );
        }
        assert!(textures.remove(1, view).is_none());
        surfaces.remove(1, source).unwrap();
        assert_eq!(surfaces.insert(1, (), 2).unwrap().1, slot);
        assert_eq!(
            textures.sampled_slot(1, view, &surfaces, target, true),
            None
        );
    }

    #[test]
    fn queued_surface_triangle_requires_the_whole_pass() {
        let mut words = state(f::COMBINE_REPLACE << f::COMBINE_SHIFT, f::SURFACE_VIEW | 2);
        let n = 3 * f::VERTEX_WORDS;
        words.push(f::TRIANGLES | (n as u32) << 8);
        words.resize(words.len() + n, 0);
        let eligible = |w: &[u32]| Decoder::new(w, 64, 48).surface_triangle().is_some();
        assert!(eligible(&words));
        words[8] = 2;
        assert!(!eligible(&words));
        words[8] |= f::SURFACE_VIEW;
        words.push(0);
        assert!(!eligible(&words));
        words.pop();
        words.extend_from_within(..);
        assert!(!eligible(&words));
    }

    #[test]
    fn table_handles_are_owned_and_never_reused() {
        let mut t = Table::new([Slot::<u32>::default(); 3]);
        let (a, ia) = t.insert(5, 10, 2).unwrap();
        let (b, _) = t.insert(5, 11, 2).unwrap();
        assert_eq!(t.insert(5, 12, 2), None, "quota");
        assert_eq!(t.find(6, a), None, "owner");
        assert_eq!(t.remove(5, a), Some((ia, 10)));
        let (c, ic) = t.insert(5, 13, 2).unwrap();
        assert_eq!(ic, ia);
        assert!(c != a && c != b);
        assert_eq!(t.find(5, a), None);
        assert_eq!(t.first(5).map(|s| s.2), Some(13));
    }

    #[test]
    fn retention_tracks_free_pages_and_respects_live_charges() {
        let mut budget = Budget::new(1 << 30);
        let limit = 16 << 20;
        assert_eq!(budget.cache_target(limit, usize::MAX), limit);
        assert_eq!(budget.cache_target(limit, 4096), 1 << 20);
        assert_eq!(budget.cache_target(limit, 0), 0);
        budget.reserve((1 << 30) - 4096, || Some(())).unwrap();
        assert_eq!(budget.cache_target(limit, 4096), 1024);
        budget.release((1 << 30) - 4096);
        assert_eq!(budget.cache_target(limit, 65536), limit);
    }

    #[test]
    fn budget_only_charges_successful_insertions_until_final_release() {
        let mut budget = Budget::new(1024);
        assert_eq!(budget.reserve(800, || Some(1)), Some(1));
        assert_eq!(budget.reserve(225, || panic!()), None::<u8>);
        assert_eq!(budget.reserve(usize::MAX, || panic!()), None::<u8>);
        assert_eq!(budget.reserve(224, || None::<u8>), None);
        assert_eq!(budget.usage(), (800, 800));
        assert!(budget.reserve(224, || Some(())).is_some());
        budget.release(800);
        assert_eq!(budget.usage(), (224, 1024));
        budget.release(224);
        assert_eq!(budget.usage(), (0, 1024));
    }

    #[test]
    fn rebuilt_table_rejects_live_and_parked_names_from_lost_device() {
        let mut old = Table::new([Slot::default(); 2]);
        let (a, _) = old.insert(1, 42u32, 2).unwrap();
        let (b, _) = old.insert(1, 43u32, 2).unwrap();
        old.park(1, b).unwrap();
        let mut rebuilt = Table::new([Slot::default(); 2]);
        rebuilt.resume_after(old.last_handle());
        let (c, _) = rebuilt.insert(1, 44u32, 2).unwrap();
        assert!(c > b);
        rebuilt.resume_after(a);
        assert!(rebuilt.find(1, a).is_none() && rebuilt.find(1, b).is_none());
        assert_eq!(rebuilt.last_handle(), c);
        rebuilt.resume_after(0x7fff_ffff);
        assert!(rebuilt.insert(1, 44, 2).is_none());
    }

    #[test]
    fn quota_pressure_never_trims_an_unrelated_cache() {
        let mut t = Table::new([Slot::<u32>::default(); 4]);
        let (other, a) = t.insert(2, 7, 2).unwrap();
        t.park(2, other).unwrap();
        let (live, _) = t.insert(1, 8, 2).unwrap();
        let (mine, b) = t.insert(1, 9, 2).unwrap();
        assert_eq!(t.admission(1, 2), Admission::Blocked);
        assert!(t.insert(1, 10, 2).is_none());
        t.park(1, mine).unwrap();
        assert_eq!(t.admission(1, 2), Admission::Evict(b));
        assert_eq!(t.admission(3, 2), Admission::Vacant(3));
        t.insert(3, 11, 2).unwrap();
        assert_eq!(t.admission(1, 3), Admission::Evict(b));
        assert_eq!(t.admission(3, 2), Admission::Evict(a));
        assert_eq!(t.discard_parked(b), Some(9));
        let (next, slot) = t.insert(1, 12, 2).unwrap();
        assert_eq!(slot, b);
        assert!(next > mine);
        assert!(t.find(1, mine).is_none());
        assert_eq!(t.find(1, live).unwrap().1, 8);
        assert_eq!(t.revive(2, 7).unwrap().1, a);
        assert_eq!(t.admission(0, 2), Admission::Blocked);
        assert_eq!(t.admission(3, 0), Admission::Blocked);
        t.park(1, next).unwrap();
        t.resume_after(0x7fff_ffff);
        assert_eq!(t.admission(1, 2), Admission::Blocked);
    }

    #[test]
    fn parked_storage_is_charged_and_reused_only_for_exact_private_matches() {
        let mut t = Table::new([Slot::<u32>::default(); 2]);
        let (id, slot) = t.insert(7, 42, 1).unwrap();
        assert!(t.owns_storage(7));
        assert!(!t.owns_storage(0));
        assert_eq!(t.park(8, id), None);
        assert_eq!(t.park(7, id), Some(slot));
        assert_eq!(t.find(7, id), None);
        assert_eq!(t.find(7, 0), None);
        assert_eq!(t.first(7), None);
        assert!(t.owns_storage(7));
        assert!(!t.owns_storage(8));
        assert_eq!(t.insert(7, 42, 1), None);
        assert_eq!(t.revive(0, 0), None);
        assert_eq!(t.revive(8, 42), None);
        assert_eq!(t.revive(7, 41), None);
        let (next, reused) = t.revive(7, 42).unwrap();
        assert_eq!(slot, reused);
        assert_ne!(id, next);
        assert_eq!(t.discard_parked(slot), None);
        assert_eq!(t.park(7, next), Some(slot));
        assert_eq!(t.parked(Some(8)), None);
        assert_eq!(t.parked(Some(7)), Some((slot, 7, 42)));
        assert_eq!(t.discard_parked(slot), Some(42));
        assert!(!t.owns_storage(7));
        assert_eq!(t.used(), 0);
    }

    #[test]
    fn half_bits_matches_float_halves() {
        for n in [1u32, 2, 3, 7, 640, 641, 1023, 2048, 4095] {
            assert_eq!(half_bits(n), (n as f32 / 2.).to_bits(), "{n}");
        }
    }
}
