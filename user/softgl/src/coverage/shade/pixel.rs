//! Evaluate straight-line fragment color expressions on the same
//! SIMD16 engine as compute. Only samples with matching coverage enter
//! this stage. Keep all four results in binary32 until the output merger.
use super::{CoverageSource, SampleTiles, Shaded};
use alloc::vec::Vec;

#[derive(Clone, Copy)]
pub enum PixelOp {
    Add,
    Mul,
}

impl PixelOp {
    fn code(self) -> u32 {
        match self {
            Self::Add => 128,
            Self::Mul => 184,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Selection {
    channel: u8,
    negate: bool,
}

impl Selection {
    fn gather(self, rgba: [f32; 4]) -> f32 {
        let v = rgba[self.channel as usize];
        if self.negate { -v } else { v }
    }
}

#[derive(Clone, Copy)]
pub struct PixelExpr {
    // A constant has no source instruction. Otherwise first identifies
    // the accumulator and second identifies the optional read-only input.
    first: Option<usize>,
    second: Option<usize>,
    select: [[Selection; 4]; 2],
    constant: [f32; 4],
    ops: [[[u32; 2]; 8]; 4],
    // The first prefix operations transform B independently. The rest
    // transform A and may read the completed B. Both share eight slots.
    prefix: usize,
    count: usize,
}

impl PixelExpr {
    pub fn constant(value: [f32; 4]) -> Self {
        Self {
            first: None,
            second: None,
            select: [core::array::from_fn(|i| Selection {
                channel: i as u8,
                negate: false,
            }); 2],
            constant: value,
            ops: [[[0; 2]; 8]; 4],
            prefix: 0,
            count: 0,
        }
    }

    pub fn sample(pc: usize) -> Self {
        Self {
            first: Some(pc),
            ..Self::constant([0.; 4])
        }
    }

    /// Recognize a single RGBA operation on two unmodified samples.
    /// Masked writes can select different channels or operations per lane.
    pub fn sample_pair(&self) -> Option<(usize, usize, PixelOp)> {
        if self.count != 1 || self.prefix != 0 || self.select != Self::sample(0).select {
            return None;
        }
        let first = self.first?;
        let second = self.second?;
        [PixelOp::Add, PixelOp::Mul].into_iter().find_map(|op| {
            self.ops
                .iter()
                .all(|lane| lane[0] == [op.code() | 512, 0])
                .then_some((first, second, op))
        })
    }

    /// Four two-bit source components, low component first. Permute
    /// the entire chain so an intermediate shuffle also moves constants
    /// and the selection from the second independent texture.
    pub fn swizzle(mut self, code: u8) -> Self {
        let lanes: [usize; 4] = core::array::from_fn(|i| ((code >> (2 * i)) & 3) as usize);
        self.constant = lanes.map(|i| self.constant[i]);
        self.select = self.select.map(|s| lanes.map(|i| s[i]));
        self.ops = lanes.map(|i| self.ops[i]);
        self
    }

    /// Fold the sign at the gather boundary only. A negation after
    /// arithmetic would have to execute after that operation.
    pub fn negated(mut self) -> Option<Self> {
        if self.count != 0 {
            return None;
        }
        if self.first.is_none() {
            self.constant = self.constant.map(|v| -v);
        } else {
            for s in &mut self.select[0] {
                s.negate = !s.negate;
            }
        }
        Some(self)
    }

    /// Shader validators check definite assignment before lowering.
    /// A first partial write may leave unused lanes unspecified. Merge
    /// subsequent writes only if the block shares a pair of sample
    /// instructions and the same lengths for both stages.
    pub fn masked(mut self, previous: Option<Self>, mask: u8) -> Option<Self> {
        let Some(old) = previous.filter(|_| mask != 15) else {
            return Some(self);
        };
        if (self.first, self.second, self.prefix, self.count)
            != (old.first, old.second, old.prefix, old.count)
        {
            return None;
        }
        for i in 0..4 {
            if mask & (1 << i) == 0 {
                self.constant[i] = old.constant[i];
                self.select[0][i] = old.select[0][i];
                self.select[1][i] = old.select[1][i];
                self.ops[i] = old.ops[i];
            }
        }
        Some(self)
    }

    /// ADD and MUL commute on the admitted finite operands. Keep the
    /// longer expression on the left. Never reassociate its operations.
    pub fn binary(mut self, op: PixelOp, mut rhs: Self) -> Option<Self> {
        if self.first.is_none() || rhs.count > self.count {
            core::mem::swap(&mut self, &mut rhs);
        }
        if self.first.is_none() || self.count + rhs.count >= 8 || rhs.second.is_some() {
            return None;
        }
        // The private word ABI uses bit 7 for floats, bit 9 for column B.
        let kind = op.code();
        if let Some(pc) = rhs.first {
            if let Some(prev) = self.second {
                // A later reference to the original sample cannot use a
                // column which now contains its transformed value.
                if self.prefix != 0
                    || rhs.count != 0
                    || prev != pc
                    || self.select[1] != rhs.select[0]
                {
                    return None;
                }
            } else if rhs.count != 0 {
                for (ops, right) in self.ops.iter_mut().zip(&rhs.ops) {
                    ops.copy_within(..self.count, rhs.count);
                    ops[..rhs.count].copy_from_slice(&right[..rhs.count]);
                }
                self.prefix = rhs.count;
                self.count += rhs.count;
            }
            self.second = Some(pc);
            self.select[1] = rhs.select[0];
            for channel in &mut self.ops {
                channel[self.count] = [kind | 512, 0];
            }
        } else {
            for (channel, k) in self.ops.iter_mut().zip(rhs.constant) {
                if k != 0. && !k.is_normal() {
                    return None;
                }
                channel[self.count] = [kind, k.to_bits()];
            }
        }
        self.count += 1;
        Some(self)
    }
}

/// Compact output ordered by tile, row and set bit. An arbitrarily
/// narrow triangle pays for its covered pixels and one offset per row.
pub struct PixelColors<'a> {
    mask: &'a Shaded,
    starts: Vec<u32>,
    colors: Vec<[f32; 4]>,
}

impl PixelColors<'_> {
    pub fn color(&self, x: usize, y: usize) -> Option<[f32; 4]> {
        let i = self.mask.index(x, y)?;
        let before = self.mask.rows[i / 64] & ((1u64 << (i % 64)) - 1);
        let index = self.starts[i / 64] + before.count_ones();
        Some(self.colors[index as usize])
    }
}

impl SampleTiles {
    pub(super) fn lookup(&self, pc: usize) -> Option<&Shaded> {
        if self.first.0 == pc {
            return Some(&self.first.1);
        }
        let (id, tile) = self.second.as_ref()?;
        (*id == pc).then_some(tile)
    }
}

impl CoverageSource {
    pub fn with_pixel_report(mut self, report: fn(bool)) -> Self {
        self.report_pixel = Some(report);
        self
    }

    /// Never publish a partial expression. If sampling failed, an input
    /// was ineligible or a tile is missing, the caller runs its ordinary
    /// program. Report the two-source path separately from texture reads.
    pub fn pixel_colors<'a>(
        &mut self,
        tiles: Option<&'a SampleTiles>,
        lower: impl FnOnce() -> Option<PixelExpr>,
    ) -> Option<PixelColors<'a>> {
        if self.report_pixel.is_none() && (tiles.is_none() || !self.accepts_words()) {
            return None;
        }
        let expr = lower()?;
        if expr.count == 0 {
            return None;
        }
        let paired = expr.second.is_some();
        let result = tiles.and_then(|tiles| self.evaluate_pixels(tiles, &expr));
        if paired
            && (result.is_some()
                || self.sample.is_none()
                || self.words[3].is_none()
                || (expr.prefix != 0 && self.words[2].is_none()))
            && let Some(report) = self.report_pixel
        {
            report(result.is_some());
        }
        result
    }

    fn evaluate_pixels<'a>(
        &mut self,
        tiles: &'a SampleTiles,
        expr: &PixelExpr,
    ) -> Option<PixelColors<'a>> {
        let first = tiles.lookup(expr.first?)?;
        let second = match expr.second {
            Some(pc) => Some(tiles.lookup(pc)?),
            None => None,
        };
        // Check both transports before submitting anything, including
        // after a rejection disabled one of them on a previous triangle.
        self.words[2 + usize::from(second.is_some())]?;
        if expr.prefix != 0 {
            self.words[2]?;
        }
        // Each stage takes four requests per 256 covered pixels.
        let count: usize = first.rows.iter().map(|r| r.count_ones() as usize).sum();
        let stages = if expr.prefix == 0 { 1 } else { 2 };
        if count == 0 || count.div_ceil(256) * 4 * stages > 4096 {
            return None;
        }
        let mut starts = Vec::new();
        starts.try_reserve_exact(first.rows.len()).ok()?;
        let mut colors = Vec::new();
        colors.try_reserve_exact(count).ok()?;
        let mut indices = [0usize; 256];
        let mut used = 0;
        for (row, &mask) in first.rows.iter().enumerate() {
            starts.push((colors.len() + used) as u32);
            let mut bits = mask;
            while bits != 0 {
                indices[used] = row * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                used += 1;
                if used == 256 || colors.len() + used == count {
                    self.pixel_block(expr, first, second, &indices[..used], &mut colors)?;
                    used = 0;
                }
            }
        }
        Some(PixelColors {
            mask: first,
            starts,
            colors,
        })
    }

    #[inline(never)]
    fn pixel_block(
        &mut self,
        expr: &PixelExpr,
        first: &Shaded,
        second: Option<&Shaded>,
        indices: &[usize],
        colors: &mut Vec<[f32; 4]>,
    ) -> Option<()> {
        let base = colors.len();
        let mut other = [[0.; 4]; 256];
        for (lane, &i) in indices.iter().enumerate() {
            // Gather before any result overwrites the accumulator. A
            // replicated or swapped channel may need its old value later.
            let value = first.unpack(i);
            colors.push(expr.select[0].map(|s| s.gather(value)));
            if let Some(tile) = second {
                let value = tile.unpack(i);
                other[lane] = expr.select[1].map(|s| s.gather(value));
            }
        }
        let mut a = [0; 256];
        let mut b = [0; 256];
        let mut result = [0; 256];
        for c in 0..4 {
            for (i, pixel) in colors[base..].iter().enumerate() {
                a[i] = pixel[c].to_bits();
                b[i] = other[i][c].to_bits();
            }
            let ops = &expr.ops[c];
            let mut main = [[0; 2]; 8];
            let chain = if expr.prefix == 0 {
                ops
            } else {
                let (prefix, rest) = ops[..expr.count].split_at(expr.prefix);
                let mut pre = [[0; 2]; 8];
                pre[..prefix.len()].copy_from_slice(prefix);
                self.words(base as u32, &pre, &b, None, &mut result)?;
                // Preserve intermediate binary32 bits without converting
                // through a render target. Keep the unused lanes at zero.
                b[..indices.len()].copy_from_slice(&result[..indices.len()]);
                main[..rest.len()].copy_from_slice(rest);
                &main
            };
            self.words(base as u32, chain, &a, second.map(|_| &b), &mut result)?;
            for (pixel, bits) in colors[base..].iter_mut().zip(result) {
                pixel[c] = f32::from_bits(bits);
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn only_a_uniform_operation_on_unmodified_samples_can_use_the_pair_program() {
        use PixelOp::{Add, Mul};
        let a = PixelExpr::sample(3);
        let b = PixelExpr::sample(8);
        let sum = a.binary(Add, b).unwrap();
        let product = b.binary(Mul, a).unwrap();
        assert!(matches!(sum.sample_pair(), Some((3, 8, Add))));
        assert!(matches!(product.sample_pair(), Some((8, 3, Mul))));
        assert!(
            a.binary(Mul, b)
                .unwrap()
                .masked(Some(sum), 7)
                .unwrap()
                .sample_pair()
                .is_none()
        );
        assert!(sum.swizzle(0xc6).sample_pair().is_none());
        assert!(
            a.binary(Add, b.negated().unwrap())
                .unwrap()
                .sample_pair()
                .is_none()
        );
        let scaled = a.binary(Mul, PixelExpr::constant([0.5; 4])).unwrap();
        assert!(scaled.sample_pair().is_none());
        assert!(scaled.binary(Add, b).unwrap().sample_pair().is_none());
    }

    #[test]
    fn pixel_chain_requires_an_accumulator_and_at_most_two_sources() {
        let a = PixelExpr::sample(1);
        let b = PixelExpr::sample(2);
        let k = PixelExpr::constant([0.25, 1., 2., -0.125]);
        let product = k.binary(PixelOp::Mul, a).unwrap();
        let sum = b.binary(PixelOp::Add, product).unwrap();
        assert_eq!(sum.first, Some(1));
        assert_eq!(sum.second, Some(2));
        assert_eq!(sum.ops[3][0], [184, (-0.125f32).to_bits()]);
        assert_eq!(sum.ops[3][1], [640, 0]);
        assert!(sum.binary(PixelOp::Add, PixelExpr::sample(3)).is_none());
        assert!(sum.binary(PixelOp::Add, product).is_none());
        assert!(
            a.binary(PixelOp::Mul, PixelExpr::constant([f32::NAN; 4]))
                .is_none()
        );
        let mut chain = sum;
        for _ in 2..8 {
            chain = chain.binary(PixelOp::Mul, k).unwrap();
        }
        assert!(chain.binary(PixelOp::Add, k).is_none());
    }

    #[test]
    fn independent_stages_keep_their_order_and_share_the_instruction_limit() {
        use PixelOp::{Add, Mul};
        let a = PixelExpr::sample(3);
        let b = PixelExpr::sample(4);
        let k = PixelExpr::constant([1., 2., 3., 4.]);
        let x = a.binary(Mul, k).unwrap().binary(Add, k).unwrap();
        let y = b.binary(Add, k).unwrap();
        let sum = y.binary(Add, x).unwrap();
        assert_eq!((sum.prefix, sum.count), (1, 4));
        assert!(sum.binary(Mul, b).is_none());
        assert!(sum.binary(Add, y).is_none());
        let direct = x.binary(Add, b).unwrap().binary(Mul, k).unwrap();
        assert!(sum.masked(Some(direct), 3).is_none());
        let alt = x.binary(Mul, y.swizzle(0)).unwrap();
        let merged = alt.masked(Some(sum), 5).unwrap().swizzle(0x1b);
        assert_eq!(
            merged.ops[0][..4],
            [
                [128, 4f32.to_bits()],
                [184, 4f32.to_bits()],
                [128, 4f32.to_bits()],
                [640, 0]
            ]
        );
        assert_eq!(merged.ops[1][0], [128, 1f32.to_bits()]);
        assert_eq!(merged.ops[1][3], [696, 0]);
        let long = x.binary(Mul, k).unwrap().binary(Add, k).unwrap();
        let short = y.binary(Mul, k).unwrap().binary(Add, k).unwrap();
        assert_eq!(long.binary(Mul, short).unwrap().count, 8);
        assert!(long.binary(Add, long).is_none());
    }

    #[test]
    fn selected_channels_match_their_signed_operand_and_mask() {
        let a = PixelExpr::sample(3);
        let b = PixelExpr::sample(4).swizzle(0);
        let sum = a.binary(PixelOp::Add, b).unwrap();
        assert!(sum.binary(PixelOp::Mul, b).is_some());
        assert!(sum.binary(PixelOp::Mul, b.negated().unwrap()).is_none());
        assert!(sum.binary(PixelOp::Mul, PixelExpr::sample(4)).is_none());
        assert!(sum.negated().is_none());
        assert!(sum.masked(Some(a), 5).is_none());
        let signed = b.negated().unwrap();
        let delta = a.binary(PixelOp::Add, signed).unwrap();
        let split = delta.masked(Some(sum), 5).unwrap().swizzle(0x1b);
        for (i, s) in split.select[1].into_iter().enumerate() {
            assert_eq!(
                s.gather([2., 3., 5., 7.]),
                if i % 2 == 0 { 2. } else { -2. }
            );
        }
        assert_eq!(signed.select[0][0].gather([0.; 4]).to_bits(), 0x80000000);
    }

    #[test]
    fn failed_alpha_of_last_block_cannot_publish_rgb() {
        static CALLS: AtomicU32 = AtomicU32::new(0);
        let mut coverage = CoverageSource::default()
            .with_sampler(|_, _, _, out| {
                out.fill(0x80402010);
                let mut rows = [0; 64];
                rows[..4].fill(u64::MAX);
                rows[63] = 1 << 63;
                Some(crate::Coverage { sequence: 1, rows })
            })
            .with_words(|base, _, _, _, out| {
                let call = CALLS.fetch_add(1, Ordering::Relaxed);
                assert_eq!(base, 256 * (call / 4));
                out.fill(0xdeadbeef);
                (call < 7).then_some(2 + call)
            });
        let tiles = coverage
            .sample_inputs([(3, ())].into_iter(), |provider, ()| {
                provider.sample([[0., 0.], [64., 0.], [0., 64.]], [[0.; 2]; 3], |_, _| 0)
            })
            .unwrap();
        let k = PixelExpr::constant([0.5; 4]);
        let lower = || PixelExpr::sample(3).binary(PixelOp::Mul, k);
        assert!(
            coverage
                .pixel_colors(Some(&tiles), || PixelExpr::sample(2)
                    .binary(PixelOp::Mul, k))
                .is_none()
        );
        assert_eq!(CALLS.load(Ordering::Relaxed), 0);
        assert!(coverage.pixel_colors(Some(&tiles), lower).is_none());
        assert_eq!(CALLS.load(Ordering::Relaxed), 8);
        assert!(coverage.pixel_colors(Some(&tiles), lower).is_none());
        assert_eq!(CALLS.load(Ordering::Relaxed), 8);
        assert_eq!(
            tiles.color(3, 63, 63),
            Some([64., 32., 16., 128.].map(|v| v / 255.))
        );
    }
}
