//! Optional device coverage for exactly representable screen triangles.
//! Optional shading returns verified opaque samples. Depth stays with the caller.

/// One verified tile. Bit x of row y covers the pixel centered at (x+.5, y+.5).
pub struct Coverage {
    pub sequence: u32,
    pub rows: [u64; 64],
}

mod reduce;
pub use reduce::MipFilter;
mod shade;
pub use shade::{PixelColors, PixelExpr, PixelOp, SampleTiles, Shaded};
type Words =
    fn(u32, &[[u32; 2]; 8], &[u32; 256], Option<&[u32; 256]>, &mut [u32; 256]) -> Option<u32>;
type Sample = fn([[i32; 2]; 3], [[i32; 3]; 3], &[u32; 256], &mut [u32]) -> Option<Coverage>;
type Paint = fn([[i32; 2]; 3], [[i32; 3]; 3], &mut [u32]) -> Option<u32>;
type RasterizeTile = fn([[i32; 2]; 3]) -> Option<Coverage>;
type Rasterize = fn([[u16; 2]; 3]) -> Option<Coverage>;

/// Keep B in a register when supported. Older transports require a
/// separate B transform before submitting the paired operation.
pub struct WordStages {
    pub pre: Option<[[u32; 2]; 8]>,
    pub main: [[u32; 2]; 8],
}

impl WordStages {
    pub fn new(mut ops: [[u32; 2]; 8], prefix: usize, fuse: bool) -> Self {
        let pre = if prefix == 0 {
            None
        } else if fuse {
            for op in &mut ops[..prefix] {
                op[0] |= deados_abi::WORD_WRITE_SECOND;
            }
            None
        } else {
            let mut pre = [[0; 2]; 8];
            pre[..prefix].copy_from_slice(&ops[..prefix]);
            ops.copy_within(prefix.., 0);
            ops[8 - prefix..].fill([0; 2]);
            Some(pre)
        };
        Self { pre, main: ops }
    }
}

#[derive(Default)]
pub struct CoverageSource {
    rasterize: Option<Rasterize>,
    tiled: Option<RasterizeTile>,
    paint: Option<Paint>,
    sample: Option<Sample>,
    linear: Option<Sample>,
    mip: [Option<Sample>; 2],
    reduction: Option<(Sample, fn(bool))>,
    fetch: Option<(Sample, fn(bool))>,
    report_multi: Option<fn(bool)>,
    report_pixel: Option<fn(bool)>,
    report_srgb: Option<fn(bool)>,
    report_depth: Option<fn(bool, bool)>,
    report_blocks: Option<fn(bool)>,
    project: Option<Sample>,
    project_linear: Option<Sample>,
    truncate: bool,
    words: [Option<Words>; 4],
    word_prefix: bool,
    pub(crate) stream: Option<crate::stream::Transport>,
    fused_tiles: u64,
    sequence: u32,
    tiles: u64,
    unavailable: [bool; 2],
}

pub struct Mask {
    origin: [usize; 2],
    columns: usize,
    first: [u64; 64],
    // Row-major tiles. Keep the usual single tile allocation-free.
    rest: alloc::vec::Vec<[u64; 64]>,
}

impl Mask {
    fn new(origin: [usize; 2], first: [u64; 64]) -> Self {
        Self {
            origin,
            columns: 1,
            first,
            rest: alloc::vec::Vec::new(),
        }
    }

    fn word(&self, column: usize, y: usize) -> Option<u64> {
        if column >= self.columns {
            return None;
        }
        let y = y.checked_sub(self.origin[1])?;
        let i = (y / 64).checked_mul(self.columns)?.checked_add(column)?;
        let rows = if i == 0 {
            &self.first
        } else {
            self.rest.get(i - 1)?
        };
        Some(rows[y % 64])
    }

    pub(super) fn words(&self, y: usize) -> impl Iterator<Item = (usize, u64)> + '_ {
        (0..self.columns).filter_map(move |col| {
            let bits = self.word(col, y)?;
            (bits != 0).then_some((self.origin[0] + 64 * col, bits))
        })
    }

    /// The intersection of a triangle and a scanline is contiguous.
    pub fn span(&self, y: usize) -> Option<(usize, usize)> {
        let mut words = self.words(y);
        let first = words.next()?;
        let last = words.last().unwrap_or(first);
        Some((
            first.0 + first.1.trailing_zeros() as usize,
            last.0 + 63 - last.1.leading_zeros() as usize,
        ))
    }

    /// Quad helper lanes can lie just outside either edge of the tile.
    pub fn contains(&self, x: usize, y: usize) -> bool {
        let x = x.wrapping_sub(self.origin[0]);
        self.word(x / 64, y)
            .is_some_and(|bits| bits & (1 << (x % 64)) != 0)
    }
}

impl CoverageSource {
    pub fn with_multi_report(mut self, report: fn(bool)) -> Self {
        self.report_multi = Some(report);
        self
    }

    pub fn with_depth_report(mut self, report: fn(bool, bool)) -> Self {
        self.report_depth = Some(report);
        self
    }

    pub(crate) fn report_depth_sampling(&self, shadow: bool, result: &Option<Shaded>) {
        if let Some(report) = self.report_depth {
            report(shadow, result.is_some())
        }
    }

    pub fn with_srgb_report(mut self, report: fn(bool)) -> Self {
        self.report_srgb = Some(report);
        self
    }

    pub fn report_srgb_sampling(&self, result: &Option<Shaded>) {
        if let Some(report) = self.report_srgb {
            report(result.is_some())
        }
    }

    pub fn with_block_report(mut self, report: fn(bool)) -> Self {
        self.report_blocks = Some(report);
        self
    }

    /// The caller has already decoded the blocks. Report only the
    /// subsequent sampling operation, after every tile has returned.
    pub fn report_block_sampling(&self, result: &Option<Shaded>) {
        if let Some(report) = self.report_blocks {
            report(result.is_some())
        }
    }

    pub fn new(source: Option<Rasterize>) -> Self {
        Self {
            rasterize: source,
            ..Self::default()
        }
    }

    /// Optional 64x64 coverage with signed 24.8 screen coordinates.
    pub fn with_tiles(mut self, submit: RasterizeTile) -> Self {
        self.tiled = Some(submit);
        self
    }

    pub fn stats(&self) -> (u64, u32) {
        (self.tiles, self.sequence)
    }

    // Restrict offload to exactly representable positions. Never snap GL
    // vertices or change the shared-edge rule to accommodate a device.
    pub fn tile(&mut self, tri: [[f32; 2]; 3]) -> Option<Mask> {
        if let Some(render) = self.rasterize
            && let Some((points, origin, wide)) = Self::compact(tri)
        {
            let index = usize::from(wide);
            if self.unavailable[index] {
                return None;
            }
            let Some(tile) = render(points) else {
                // Older images and smaller reservations may support just one size.
                self.unavailable[index] = true;
                return None;
            };
            return Some(Mask::new(origin, self.accept(tile)?));
        }
        let submit = self.tiled?;
        let (points, origin, [cols, rows]) = Self::grid(tri)?;
        let mut mask = Mask::new(origin, [0; 64]);
        mask.columns = cols;
        mask.rest.try_reserve_exact(cols * rows - 1).ok()?;
        // Never expose a partial mask. A missing tile returns this entire
        // primitive to the caller's ordinary software rasterizer.
        for row in 0..rows {
            for col in 0..cols {
                let local =
                    points.map(|[x, y]| [x - col as i32 * 64 * 256, y - row as i32 * 64 * 256]);
                let bits = if outside(local) {
                    [0; 64]
                } else {
                    let Some(tile) = submit(local) else {
                        self.tiled = None;
                        return None;
                    };
                    self.accept(tile)?
                };
                if row == 0 && col == 0 {
                    mask.first = bits;
                } else {
                    mask.rest.push(bits);
                }
            }
        }
        Some(mask)
    }

    fn accept(&mut self, tile: Coverage) -> Option<[u64; 64]> {
        self.complete(tile.sequence)?;
        Some(tile.rows)
    }

    pub fn with_fetch(mut self, submit: Sample, report: fn(bool)) -> Self {
        self.fetch = Some((submit, report));
        self
    }

    pub fn accepts_fetch(&self) -> bool {
        self.fetch.is_some()
    }

    /// Nearest sampling at 16 by 16 texel centers in a 64-wide readback.
    /// The caller can cache the top-left square only after all lanes pass.
    pub fn fetch(&mut self, texels: &[u32; 256], out: &mut [u32]) -> Option<()> {
        let (submit, report) = self.fetch?;
        if out.len() != 4096 {
            return None;
        }
        let points = [[0, 0], [32 * 256, 0], [0, 32 * 256]];
        let planes = [[65536, 0, 32768], [0, 65536, 32768], [0; 3]];
        let ok = submit(points, planes, texels, out)
            .and_then(|tile| self.accept(tile))
            .is_some_and(|rows| rows[..16].iter().all(|row| row & 0xffff == 0xffff));
        report(ok);
        if !ok {
            self.fetch = None;
        }
        ok.then_some(())
    }

    /// Word tiles share the render engine and its completion sequence.
    pub fn with_words(mut self, submit: Words) -> Self {
        self.words = [Some(submit); 4];
        self
    }
    pub fn accepts_words(&self) -> bool {
        self.words.iter().any(Option::is_some)
    }
    pub fn with_word_prefix(mut self, supported: bool) -> Self {
        self.word_prefix = supported;
        self
    }
    pub fn accepts_word_prefix(&self) -> bool {
        self.word_prefix
    }
    pub fn with_stream(mut self, call: crate::stream::Transport) -> Self {
        self.stream = Some(call);
        self
    }
    pub fn fused_tiles(&self) -> u64 {
        self.fused_tiles
    }
    pub fn words(
        &mut self,
        base: u32,
        ops: &[[u32; 2]; 8],
        values: &[u32; 256],
        second: Option<&[u32; 256]>,
        result: &mut [u32; 256],
    ) -> Option<()> {
        // Older kernels accept only integer chains. A rejected float
        // request must leave both integer transports usable.
        let index = usize::from(second.is_some()) + 2 * usize::from(ops[0][0] & 128 != 0);
        let Some(sequence) = self.words[index]?(base, ops, values, second, result) else {
            self.words[index] = None;
            return None;
        };
        self.complete(sequence)?;
        if ops[0][0] & deados_abi::WORD_WRITE_SECOND != 0 {
            self.fused_tiles += 1;
        }
        Some(())
    }

    fn complete(&mut self, sequence: u32) -> Option<()> {
        // Every path uses the same device completion sequence.
        if sequence <= self.sequence {
            self.sample = None;
            self.linear = None;
            self.mip = [None; 2];
            self.reduction = None;
            self.fetch = None;
            self.project = None;
            self.project_linear = None;
            self.words = [None; 4];
            self.paint = None;
            self.rasterize = None;
            self.tiled = None;
            return None;
        }
        self.tiles += 1;
        self.sequence = sequence;
        Some(())
    }

    fn grid(tri: [[f32; 2]; 3]) -> Option<([[i32; 2]; 3], [usize; 2], [usize; 2])> {
        let mut points = [[0; 2]; 3];
        let mut origin = [0; 2];
        let mut size = [0; 2];
        for axis in 0..2 {
            let mut min = i32::MAX;
            let mut max = i32::MIN;
            for (p, v) in points.iter_mut().zip(tri) {
                let f = v[axis] * 256.;
                if !(-1048576.0..=8388608.0).contains(&f) || f != f as i32 as f32 {
                    return None;
                }
                p[axis] = f as i32;
                min = min.min(p[axis]);
                max = max.max(p[axis]);
            }
            let start = min.max(0) / 256;
            let extent = max - start * 256;
            if extent <= 0 || extent > 4096 * 256 || max - min > 4096 * 256 {
                return None;
            }
            origin[axis] = start as usize;
            size[axis] = (extent as usize).div_ceil(64 * 256);
            for p in &mut points {
                p[axis] -= start * 256;
            }
        }
        let [[x, y], [u, v], [p, q]] = points.map(|xy| xy.map(i64::from));
        if (u - x) * (q - y) <= (v - y) * (p - x) {
            return None;
        }
        Some((points, origin, size))
    }

    fn compact(tri: [[f32; 2]; 3]) -> Option<([[u16; 2]; 3], [usize; 2], bool)> {
        let mut points = [[0u16; 2]; 3];
        let mut wide = false;
        let mut origin = [0; 2];
        for axis in 0..2 {
            let mut scaled = [0; 3];
            for (i, v) in tri.iter().enumerate() {
                let f = v[axis] * 8.;
                if !(1.0..=262144.).contains(&f) || f != f as usize as f32 {
                    return None;
                }
                scaled[i] = f as usize;
            }
            origin[axis] = (scaled[0].min(scaled[1]).min(scaled[2]) - 1) / 8;
            for i in 0..3 {
                let local = scaled[i] - origin[axis] * 8;
                if local >= 512 {
                    return None;
                }
                wide |= local >= 256;
                points[i][axis] = local as u16;
            }
        }
        let [[x, y], [u, v], [p, q]] = points.map(|xy| xy.map(i32::from));
        if (u - x) * (q - y) <= (v - y) * (p - x) {
            return None;
        }
        for i in 0..3 {
            let [x, y] = points[i].map(i32::from);
            let [u, v] = points[(i + 1) % 3].map(i32::from);
            if ((u - x) * (4 - y) - (v - y) * (4 - x)) % 8 == 0 {
                return None;
            }
        }
        Some((points, origin, wide))
    }
}

// Reject a tile only when its most favorable sample is strictly
// outside an edge. Leave all boundary decisions to the rasterizer.
fn outside(p: [[i32; 2]; 3]) -> bool {
    const LAST: i64 = 63 * 256 + 128;
    (0..3).any(|i| {
        let [a, b] = p[i].map(i64::from);
        let [c, d] = p[(i + 1) % 3].map(i64::from);
        let x = if d < b { LAST } else { 128 };
        let y = if c > a { LAST } else { 128 };
        (c - a) * (y - b) < (d - b) * (x - a)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const TRI: [[f32; 2]; 3] = [[8.125, 9.], [39.625, 9.125], [9.125, 39.75]];

    #[test]
    fn exact_mask_uses_local_coordinates_and_retires_stale_source() {
        let mut source = CoverageSource::new(Some(|points| {
            assert_eq!(points, [[1, 8], [253, 9], [9, 254]]);
            let mut rows = [0; 64];
            rows[0] = 1;
            rows[31] = 1 << 31;
            Some(Coverage { sequence: 42, rows })
        }));
        let mask = source.tile(TRI).unwrap();
        assert_eq!(source.stats(), (1, 42));
        assert_eq!(mask.span(7), None);
        assert_eq!(mask.span(8), Some((8, 8)));
        assert_eq!(mask.span(9), None);
        assert_eq!(mask.span(39), Some((39, 39)));
        assert_eq!(mask.span(40), None);
        for y in 0..48 {
            for x in 0..48 {
                assert_eq!(mask.contains(x, y), matches!((x, y), (8, 8) | (39, 39)));
            }
        }
        assert!(source.tile(TRI).is_none());
        assert!(source.rasterize.is_none());
        assert_eq!(source.stats(), (1, 42));
    }

    const QUAD_HALF: [[f32; 2]; 3] = [[0., 0.], [128., 0.], [128., 128.]];

    #[test]
    fn failed_second_tile_discards_whole_primitive() {
        let mut source = CoverageSource::new(Some(|_| {
            Some(Coverage {
                sequence: 8,
                rows: [0; 64],
            })
        }))
        .with_tiles(|points| match points[0] {
            [0, 0] => Some(Coverage {
                sequence: 7,
                rows: [u64::MAX; 64],
            }),
            [-16384, 0] => None,
            _ => panic!("request after failed tile"),
        });
        assert!(source.tile(QUAD_HALF).is_none());
        assert_eq!(source.stats(), (1, 7));
        assert!(source.tile(QUAD_HALF).is_none());
        assert!(source.tile(TRI).is_some());
        assert_eq!(source.stats(), (2, 8));
    }

    #[test]
    fn stale_second_tile_retires_all_paths() {
        let mut source =
            CoverageSource::new(Some(|_| panic!("reused stale source"))).with_tiles(|_| {
                Some(Coverage {
                    sequence: 42,
                    rows: [0; 64],
                })
            });
        assert!(source.tile(QUAD_HALF).is_none());
        assert!(source.tile(TRI).is_none());
        assert!(source.tile(WIDE).is_none());
        assert!(source.tile(QUAD_HALF).is_none());
        assert_eq!(source.stats(), (1, 42));
    }

    #[test]
    fn unsupported_grids_never_submit() {
        let mut source = CoverageSource::new(None).with_tiles(|_| panic!("unsupported"));
        let [a, b, c] = QUAD_HALF;
        for t in [
            [a, c, b],
            [a, a, c],
            [[0., 1. / 512.], b, c],
            [[f32::NAN, 0.], b, c],
            [[f32::NEG_INFINITY, 0.], b, c],
            [a, [4096. + 1. / 256., 0.], c],
            [[-4096., 0.], b, c],
            [[32768., 0.], [32769., 0.], [32768., 1.]],
        ] {
            assert!(source.tile(t).is_none());
        }
    }

    const WIDE: [[f32; 2]; 3] = [[8.125, 9.], [71.625, 9.125], [9.125, 47.75]];

    #[test]
    fn canvas_and_tile_share_sequence_and_reject_a_replay() {
        let mut source = CoverageSource::new(Some(|points| {
            let mut rows = [0; 64];
            if points[1][0] > 255 {
                assert_eq!(points, [[1, 8], [509, 9], [9, 318]]);
                rows[34] = 0xf000_0000_0000_0000;
                rows[63] = 1;
            }
            Some(Coverage { sequence: 42, rows })
        }));
        let mask = source.tile(WIDE).unwrap();
        assert_eq!(mask.span(42), Some((68, 71)));
        assert!(mask.contains(71, 42));
        assert!(mask.contains(8, 71));
        assert!(!mask.contains(8, 72));
        assert!(source.tile(TRI).is_none());
        assert!(source.rasterize.is_none());
        assert_eq!(source.stats(), (1, 42));
    }

    #[test]
    fn missing_canvas_does_not_disable_small_tiles() {
        let mut source = CoverageSource::new(Some(|points| {
            (points[1][0] < 256).then_some(Coverage {
                sequence: 1,
                rows: [0; 64],
            })
        }));
        assert!(source.tile(WIDE).is_none());
        assert_eq!(source.unavailable, [false, true]);
        assert!(source.tile(TRI).is_some());
        assert_eq!(source.stats(), (1, 1));
    }

    #[test]
    fn incomplete_mip_mask_discards_an_earlier_tile() {
        let mut source = CoverageSource::default().with_reduction(
            |_, _, texels, out| {
                // A sentinel in the first tile distinguishes a full software
                // restart from keeping the already written left half.
                out.fill(0xdeadbeef);
                let mut rows = [u64::MAX; 64];
                if texels[0] == 16 {
                    rows[0] &= !1;
                }
                Some(Coverage {
                    sequence: 1 + texels[0],
                    rows,
                })
            },
            |ok| assert!(!ok),
        );
        let pixels: [u32; 32] = core::array::from_fn(|i| i as u32);
        let mut out = [0; 16];
        source
            .reduce([32, 1], &pixels, &mut out, MipFilter::Linear)
            .unwrap();
        assert_eq!(out, core::array::from_fn(|i| (2 * i + 1) as u32));
        assert_eq!(source.stats(), (2, 17));
        assert!(source.reduction.is_none());
    }

    #[test]
    fn mip_replay_retires_all_shared_callbacks() {
        let mut source = CoverageSource::new(Some(|_| panic!("retired rasterizer")))
            .with_reduction(
                |_, _, _, out| {
                    out.fill(0xdeadbeef);
                    Some(Coverage {
                        sequence: 7,
                        rows: [!0; 64],
                    })
                },
                |ok| assert!(!ok),
            );
        source.complete(7).unwrap();
        let mut out = [0];
        source
            .reduce([2, 2], &[0, 1, 1, 0], &mut out, MipFilter::LinearEven)
            .unwrap();
        assert_eq!(out, [0]);
        assert_eq!(source.stats(), (1, 7));
        assert!(source.rasterize.is_none() && source.reduction.is_none());
    }

    #[test]
    fn rejected_shapes_do_not_consume_a_device_request() {
        let mut source = CoverageSource::new(Some(|_| panic!("ineligible triangle")));
        let [a, b, c] = TRI;
        for t in [
            [a, c, b],
            [a, b, b],
            [[8.125 + 1. / 256., 9.], b, c],
            [[0., 9.], b, c],
            [a, [72.125, 9.125], c],
            [[8., 8.], [20., 8.], [8., 20.]],
            [[f32::NAN, 0.], b, c],
        ] {
            assert!(source.tile(t).is_none());
        }
        assert!(source.rasterize.is_some());
        assert_eq!(source.stats(), (0, 0));
    }
}
