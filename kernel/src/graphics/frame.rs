//! Device-independent retained rendering (deados_abi::graphics::frame).
//! The decoder checks every command's structure, enums and finite state
//! values before a backend sees it. Vertex values reach the device as
//! supplied: the device clips, and no value can address memory.
use super::device::{Error, Result};
use deados_abi::graphics::frame as f;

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
    pub sampler: u32,
    pub blend_color: [u32; 4],
    /// RGB8, red in the low byte; used with FOG.
    pub fog: u32,
}

impl State {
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
    /// Buffers (1 color, 2 depth), RGBA binary32 in [0, 1], depth
    /// binary64 in [0, 1] as low and high words.
    Clear {
        buffers: u32,
        color: [u32; 4],
        depth: [u32; 2],
    },
    /// Whole triangles of VERTEX_WORDS each.
    Triangles(&'a [u32]),
}

fn finite(bits: u32) -> bool {
    bits & 0x7f80_0000 != 0x7f80_0000
}

/// Non-negative and at most one, compared on the IEEE-754 encoding.
fn unit(bits: u32) -> bool {
    bits <= 0x3f80_0000
}

pub fn decode_state(p: &[u32], width: u32, height: u32) -> Option<State> {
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
    ] = p
    else {
        return None;
    };
    let s = State {
        flags,
        blend,
        alpha_ref,
        scissor: [lt & 0xffff, lt >> 16, rb & 0xffff, rb >> 16],
        offset: [factor, units],
        texture,
        sampler,
        blend_color: [r, g, b, a],
        fog,
    };
    let [sr, dr, sa, da, er, ea] = s.blend_terms();
    let [left, top, right, bottom] = s.scissor;
    let wrap_ok = |w: u32| w <= f::WRAP_BORDER;
    let valid = flags & !f::FLAGS_MASK == 0
        && s.combine() < f::COMBINES
        && (s.combine() == f::COMBINE_COLOR) == (texture == 0)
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
        && sampler & !f::SAMPLER_MASK == 0
        && wrap_ok(sampler & 3)
        && wrap_ok((sampler >> 2) & 3)
        && (sampler >> f::MIP_SHIFT) & 3 <= f::MIP_LINEAR
        && s.blend_color.iter().all(|&c| unit(c))
        && fog >> 24 == 0;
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
}

impl<'a> Decoder<'a> {
    pub fn new(words: &'a [u32], width: u32, height: u32) -> Self {
        Self {
            words,
            width,
            height,
            state: false,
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
                decode_state(payload, self.width, self.height).map(Command::State)
            }
            f::CLEAR => match *payload {
                [buffers, r, g, b, a, lo, hi]
                    if (1..=3).contains(&buffers)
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
            f::TRIANGLES if self.state && n != 0 && n % (3 * f::VERTEX_WORDS) == 0 => {
                Some(Command::Triangles(payload))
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

    pub fn into_slots(self) -> S {
        self.slots
    }

    /// Returns the new handle and its slot. Each owner keeps one slot free
    /// for others when it would otherwise take the last one.
    pub fn insert(&mut self, owner: u32, value: T, quota: usize) -> Option<(u32, usize)> {
        let slots = self.slots.as_mut();
        let used = slots.iter().filter(|s| s.owner == owner).count();
        if owner == 0 || used >= quota || self.serial >= 0x7fff_ffff {
            return None;
        }
        let index = slots.iter().position(|s| s.owner == 0)?;
        self.serial += 1;
        slots[index] = Slot {
            owner,
            id: self.serial,
            value,
        };
        Some((self.serial, index))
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

    pub fn set(&mut self, index: usize, value: T) {
        self.slots.as_mut()[index].value = value;
    }

    pub fn remove(&mut self, owner: u32, id: u32) -> Option<(usize, T)> {
        let (index, value) = self.find(owner, id)?;
        self.slots.as_mut()[index] = Slot::default();
        Some((index, value))
    }

    /// The next slot held by the owner, for teardown one at a time.
    pub fn first(&self, owner: u32) -> Option<(usize, u32, T)> {
        if owner == 0 {
            return None;
        }
        let slots = self.slots.as_ref();
        let i = slots.iter().position(|s| s.owner == owner)?;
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

    fn state(flags: u32, texture: u32) -> Vec<u32> {
        let mut words = vec![
            f::STATE | (f::STATE_WORDS as u32) << 8,
            flags,
            0,
            0,
            0,
            64 | 48 << 16,
        ];
        words.extend_from_slice(&[0, 0, texture, 0, 0, 0, 0, 0, 0]);
        words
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
        assert!(matches!(commands[2], Command::Triangles(t) if t.len() == 27 && t[26] == 26));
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
        // A negative LOD bias is accepted; a fourth mip mode and bits
        // above the bias are not.
        textured[9] = f::MIP_LINEAR << f::MIP_SHIFT | 0xf8 << f::LOD_BIAS_SHIFT;
        assert!(Decoder::new(&textured, 64, 48).all(|c| c.is_ok()));
        assert_eq!(f::lod_bias(textured[9]), -8);
        for sampler in [3 << f::MIP_SHIFT, 1 << 16] {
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
        textured[1] = 1 << 21 | f::COMBINE_MODULATE << f::COMBINE_SHIFT;
        assert!(Decoder::new(&textured, 64, 48).any(|c| c.is_err()));
        textured[1] = f::COMBINE_MODULATE << f::COMBINE_SHIFT;
        textured[3] = 0x7fc0_0000; // NaN alpha reference
        assert!(Decoder::new(&textured, 64, 48).any(|c| c.is_err()));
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
    fn half_bits_matches_float_halves() {
        for n in [1u32, 2, 3, 7, 640, 641, 1023, 2048, 4095] {
            assert_eq!(half_bits(n), (n as f32 / 2.).to_bits(), "{n}");
        }
    }
}
