//! Exact-area antialiasing in 24.8 fixed point.
//!
//! Each line segment adds its signed area to the cells of the rows it crosses:
//! a cell gets the part of the pixel right of the segment, and every cell
//! further right gets the segment's full height. A running sum along each row
//! then gives the winding-weighted coverage of every pixel. This is the
//! accumulation scheme of FreeType's smooth rasterizer and font-rs, in integers.
use super::Error;

/// Coverage of a whole pixel in accumulator units: 256 (24.8 height) times
/// 512 (twice the 24.8 width).
const FULL_COVERAGE: i32 = 256 * 512;
/// Quadratic curves are flattened to within about 1/16 pixel.
const FLATNESS: i64 = 128;
const MAX_PIECES: i64 = 16;

const fn ceil_div_2_64(divisor: u64) -> u64 {
    (((1_u128 << 64) + divisor as u128 - 1) / divisor as u128) as u64
}

/// Exact fixed-point reciprocals `ceil(2^64 / n^2)` for `n in 2..=16`.
/// For any non-negative `x < 2^41`, `((x as u128 * QUAD_RECIP[n] as u128) >> 64)`
/// equals `x / (n * n)` exactly.
const QUAD_RECIP: [u64; 17] = [
    0,
    0,
    ceil_div_2_64(4),
    ceil_div_2_64(9),
    ceil_div_2_64(16),
    ceil_div_2_64(25),
    ceil_div_2_64(36),
    ceil_div_2_64(49),
    ceil_div_2_64(64),
    ceil_div_2_64(81),
    ceil_div_2_64(100),
    ceil_div_2_64(121),
    ceil_div_2_64(144),
    ceil_div_2_64(169),
    ceil_div_2_64(196),
    ceil_div_2_64(225),
    ceil_div_2_64(256),
];

/// A point in 24.8 fixed-point pixels, y downward.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub(crate) const fn midpoint(self, other: Self) -> Self {
        Self {
            x: (self.x + other.x) >> 1,
            y: (self.y + other.y) >> 1,
        }
    }
}

/// Receives a glyph outline as closed contours.
pub(crate) trait Sink {
    fn move_to(&mut self, point: Point);
    fn line_to(&mut self, point: Point);
    fn quad_to(&mut self, control: Point, point: Point);
    fn close(&mut self);
}

/// A glyph's pixel box relative to its pen position on the baseline: `left`
/// and `top` (negative above the baseline) are the first column and row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placement {
    /// First pixel column, relative to the pen position.
    pub left: i32,
    /// First pixel row, relative to the baseline (negative above it).
    pub top: i32,
    /// Columns in the box.
    pub width: u32,
    /// Rows in the box.
    pub height: u32,
}

/// The box around every outline point, control points included: a quadratic
/// curve stays inside the triangle of its points.
#[derive(Debug, Default)]
pub(crate) struct Bounds {
    box_: Option<[i32; 4]>,
}

impl Bounds {
    fn add(&mut self, point: Point) {
        let [left, top, right, bottom] = self
            .box_
            .get_or_insert([point.x, point.y, point.x, point.y]);
        *left = (*left).min(point.x);
        *top = (*top).min(point.y);
        *right = (*right).max(point.x);
        *bottom = (*bottom).max(point.y);
    }

    pub(crate) fn placement(&self) -> Option<Placement> {
        let [left, top, right, bottom] = self.box_?;
        let (left, top) = (left.div_euclid(256), top.div_euclid(256));
        let (right, bottom) = (-(-right).div_euclid(256), -(-bottom).div_euclid(256));
        Some(Placement {
            left,
            top,
            width: (right - left).max(1).unsigned_abs(),
            height: (bottom - top).max(1).unsigned_abs(),
        })
    }
}

impl Sink for Bounds {
    fn move_to(&mut self, point: Point) {
        self.add(point);
    }
    fn line_to(&mut self, point: Point) {
        self.add(point);
    }
    fn quad_to(&mut self, control: Point, point: Point) {
        self.add(control);
        self.add(point);
    }
    fn close(&mut self) {}
}

/// Render `placement` band by band: `walk` feeds the outline, in coordinates
/// relative to the box, to the band's accumulator; `emit` gets each touched
/// pixel as (column, row, coverage) within the box.
pub(crate) fn render(
    placement: &Placement,
    scratch: &mut [i32],
    mut walk: impl FnMut(&mut Accumulator<'_>) -> Result<(), Error>,
    mut emit: impl FnMut(i32, i32, u8),
) -> Result<(), Error> {
    let width = usize::try_from(placement.width).map_err(|_| Error::Capacity)?;
    let height = usize::try_from(placement.height).map_err(|_| Error::Capacity)?;
    let stride = width + 2;
    let band = scratch.len() / stride;
    if band == 0 {
        return Err(Error::Capacity);
    }
    let mut top = 0;
    while top < height {
        let rows = band.min(height - top);
        let cells = &mut scratch[..rows * stride];
        cells.fill(0);
        let mut accumulator = Accumulator {
            cells,
            stride,
            top: i32::try_from(top).map_err(|_| Error::Capacity)?,
            rows: i32::try_from(rows).map_err(|_| Error::Capacity)?,
            current: Point::default(),
            start: Point::default(),
        };
        walk(&mut accumulator)?;
        let mut row_start = 0;
        for row in 0..rows {
            let line = &accumulator.cells[row_start..row_start + width];
            let mut sum = 0_i32;
            #[allow(clippy::cast_possible_wrap, reason = "bounded by the box")]
            let y = (top + row) as i32;
            for (column, &cell) in line.iter().enumerate() {
                sum += cell;
                if sum != 0 {
                    let coverage = sum.unsigned_abs().min(FULL_COVERAGE.unsigned_abs());
                    let byte = (coverage * 255 + FULL_COVERAGE.unsigned_abs() / 2)
                        / FULL_COVERAGE.unsigned_abs();
                    if byte != 0 {
                        // Both fit: the box is at most `placement` pixels.
                        #[allow(
                            clippy::cast_possible_wrap,
                            clippy::cast_possible_truncation,
                            reason = "bounded by the box"
                        )]
                        emit(column as i32, y, byte as u8);
                    }
                }
            }
            row_start += stride;
        }
        top += rows;
    }
    Ok(())
}

/// Signed-area cells for the rows `top..top + rows` of a glyph box.
#[derive(Debug)]
pub(crate) struct Accumulator<'s> {
    cells: &'s mut [i32],
    stride: usize,
    top: i32,
    rows: i32,
    current: Point,
    start: Point,
}

impl Accumulator<'_> {
    fn line(&mut self, from: Point, to: Point) {
        if from.y == to.y {
            return;
        }
        let (direction, high, low) = if from.y < to.y {
            (1, from, to)
        } else {
            (-1, to, from)
        };
        let band_top = self.top * 256;
        let band_bottom = (self.top + self.rows) * 256;
        let first = high.y.max(band_top);
        let last = low.y.min(band_bottom);
        if first >= last {
            return;
        }
        let start_row = first >> 8;
        let end_row = (last - 1) >> 8;

        // Vertical segment: constant x, zero divisions.
        if high.x == low.x {
            let x_sub = high.x & 255;
            let right_w = x_sub * 2;
            let left_w = 512 - right_w;
            let col = if high.x < 0 {
                0
            } else {
                ((high.x >> 8) as usize).min(self.stride - 2)
            };
            let stride = self.stride;
            let max_at = self.cells.len().saturating_sub(1);
            let mut row = start_row;
            let mut row_top = first;
            while row <= end_row {
                let next_y = (row + 1) * 256;
                let row_bottom = last.min(next_y);
                let h = direction * (row_bottom - row_top);
                let r = row - self.top;
                if r >= 0 && (r as usize) < self.rows as usize {
                    let at = (r as usize) * stride + col;
                    if let Some(pair) = self.cells.get_mut(at..at + 2) {
                        pair[0] += h * left_w;
                        pair[1] += h * right_w;
                    } else if at < max_at {
                        unreachable!();
                    }
                }
                row_top = next_y;
                row += 1;
            }
            return;
        }

        let dx = i64::from(low.x - high.x);
        let dy = i64::from(low.y - high.y);
        // `dy > 0` because `high.y < low.y`.
        let div_rem_euclid = |num: i64| -> (i64, i64) {
            let mut q = num / dy;
            let mut r = num % dy;
            if r < 0 {
                r += dy;
                q -= 1;
            }
            (q, r)
        };

        // Single-row fast path: zero divisions when unclipped.
        if start_row == end_row {
            #[allow(clippy::cast_possible_truncation, reason = "between the endpoints' x")]
            let x_top = if first == high.y {
                high.x
            } else {
                high.x + div_rem_euclid(dx * i64::from(first - high.y)).0 as i32
            };
            #[allow(clippy::cast_possible_truncation, reason = "between the endpoints' x")]
            let x_bot = if last == low.y {
                low.x
            } else {
                high.x + div_rem_euclid(dx * i64::from(last - high.y)).0 as i32
            };
            self.row(
                start_row - self.top,
                [x_top, first - start_row * 256],
                [x_bot, last - start_row * 256],
                direction,
            );
            return;
        }

        // Multi-row path using exact Euclidean integer DDA across row boundaries.
        #[allow(clippy::cast_possible_truncation, reason = "between the endpoints' x")]
        let x0 = if first == high.y {
            high.x
        } else {
            high.x + div_rem_euclid(dx * i64::from(first - high.y)).0 as i32
        };
        let y1 = (start_row + 1) * 256;
        let (mut q, mut r) = div_rem_euclid(dx * i64::from(y1 - high.y));
        #[allow(clippy::cast_possible_truncation, reason = "between the endpoints' x")]
        let mut x_top = high.x + q as i32;
        self.row(
            start_row - self.top,
            [x0, first - start_row * 256],
            [x_top, 256],
            direction,
        );

        let need_step = end_row > start_row + 1 || last != low.y;
        let (step_q, step_r) = if need_step {
            div_rem_euclid(dx << 8)
        } else {
            (0, 0)
        };

        let mut row = start_row + 1;
        while row < end_row {
            q += step_q;
            r += step_r;
            if r >= dy {
                r -= dy;
                q += 1;
            }
            #[allow(clippy::cast_possible_truncation, reason = "between the endpoints' x")]
            let x_bot = high.x + q as i32;
            self.row(row - self.top, [x_top, 0], [x_bot, 256], direction);
            x_top = x_bot;
            row += 1;
        }

        #[allow(clippy::cast_possible_truncation, reason = "between the endpoints' x")]
        let x_last = if last == low.y {
            low.x
        } else {
            // `last == band_bottom == (end_row + 1) * 256`, exactly one full row step.
            q += step_q;
            r += step_r;
            if r >= dy {
                q += 1;
            }
            high.x + q as i32
        };
        self.row(
            end_row - self.top,
            [x_top, 0],
            [x_last, last - end_row * 256],
            direction,
        );
    }

    /// One piece of a line inside a single row, from `from` to `to` (x in box
    /// 24.8 units, y in 0..=256 within the row), walked across its cells.
    #[inline(always)]
    fn row(&mut self, row: i32, from: [i32; 2], to: [i32; 2], direction: i32) {
        let [start_x, start_y] = from;
        let [end_x, end_y] = to;
        let dy_i = end_y - start_y;
        if dy_i == 0 || row < 0 || row >= self.rows {
            return;
        }
        let first = start_x >> 8;
        let last = end_x >> 8;
        let row_base = (row as usize) * self.stride;
        let max_col = self.stride - 2;
        if first == last {
            let col = if first <= 0 {
                0
            } else {
                (first as usize).min(max_col)
            };
            let at = row_base + col;
            if let Some(pair) = self.cells.get_mut(at..at + 2) {
                let h = direction * dy_i;
                let sum = (start_x & 255) + (end_x & 255);
                pair[0] += h * (512 - sum);
                pair[1] += h * sum;
            }
            return;
        }
        self.row_multi(
            row_base,
            max_col,
            start_x,
            start_y,
            end_x,
            end_y,
            first,
            last,
            direction,
        );
    }

    #[allow(clippy::too_many_arguments, reason = "internal cold multi-column span")]
    #[inline(never)]
    fn row_multi(
        &mut self,
        row_base: usize,
        max_col: usize,
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
        first: i32,
        last: i32,
        direction: i32,
    ) {
        let dy_u = (end_y - start_y) as u32;
        let abs_dx = end_x.abs_diff(start_x);
        let right = last > first;
        let step = if right { 1 } else { -1 };
        let first_dist = if right {
            256 - (start_x & 255) as u32
        } else {
            (start_x & 255) as u32
        };
        let num0 = dy_u * first_dist;
        let mut q = num0 / abs_dx;
        let mut r = num0 % abs_dx;

        let mut y = start_y;
        #[allow(
            clippy::cast_possible_wrap,
            reason = "between the piece's y values, at most 256"
        )]
        let next_y = start_y + q as i32;
        let first_sum = (start_x & 255) + if right { 256 } else { 0 };
        self.add_cell_at(
            row_base,
            max_col,
            first,
            direction * (next_y - y),
            first_sum,
        );
        y = next_y;

        let mut column = first + step;
        if column != last {
            let step_num = dy_u << 8;
            let step_q = step_num / abs_dx;
            let step_r = step_num % abs_dx;
            let threshold = abs_dx - step_r;
            while column != last {
                q += step_q;
                if r >= threshold {
                    r -= threshold;
                    q += 1;
                } else {
                    r += step_r;
                }
                #[allow(
                    clippy::cast_possible_wrap,
                    reason = "between the piece's y values, at most 256"
                )]
                let next_y = start_y + q as i32;
                let h = direction * (next_y - y);
                if h != 0 {
                    let col = if column <= 0 {
                        0
                    } else {
                        (column as usize).min(max_col)
                    };
                    let at = row_base + col;
                    if let Some(pair) = self.cells.get_mut(at..at + 2) {
                        let half = h << 8;
                        pair[0] += half;
                        pair[1] += half;
                    }
                }
                y = next_y;
                column += step;
            }
        }

        let last_sum = (if right { 0 } else { 256 }) + (end_x & 255);
        self.add_cell_at(row_base, max_col, last, direction * (end_y - y), last_sum);
    }

    #[inline(always)]
    fn add_cell_at(&mut self, row_base: usize, max_col: usize, column: i32, height: i32, sum: i32) {
        if height == 0 {
            return;
        }
        let col = if column <= 0 {
            0
        } else {
            (column as usize).min(max_col)
        };
        let at = row_base + col;
        if let Some(pair) = self.cells.get_mut(at..at + 2) {
            pair[0] += height * (512 - sum);
            pair[1] += height * sum;
        }
    }
}

impl Sink for Accumulator<'_> {
    fn move_to(&mut self, point: Point) {
        self.current = point;
        self.start = point;
    }

    fn line_to(&mut self, point: Point) {
        self.line(self.current, point);
        self.current = point;
    }

    fn quad_to(&mut self, control: Point, point: Point) {
        let from = self.current;
        self.current = point;
        let band_top = self.top * 256;
        let band_bottom = (self.top + self.rows) * 256;
        let min_y = from.y.min(control.y).min(point.y);
        let max_y = from.y.max(control.y).max(point.y);
        if max_y <= band_top || min_y >= band_bottom || min_y == max_y {
            return;
        }
        let deviation = i64::from((from.x - 2 * control.x + point.x).abs())
            + i64::from((from.y - 2 * control.y + point.y).abs());
        if deviation < FLATNESS {
            self.line(from, point);
            return;
        }
        let q = (deviation >> 7) as u64;
        let pieces = if q >= 225 {
            MAX_PIECES
        } else {
            i64::from((q as u32).isqrt()) + 1
        };
        let squared = pieces * pieces;
        let recip = u128::from(QUAD_RECIP[pieces as usize]);

        let p0x = i64::from(from.x);
        let p1x = i64::from(control.x);
        let p2x = i64::from(point.x);
        let ax = p0x - 2 * p1x + p2x;
        let ddx = 2 * ax;
        let mut dx = 2 * pieces * (p1x - p0x) + ax;
        let mut vx = (p0x + (1_i64 << 32)) * squared + squared / 2;

        let p0y = i64::from(from.y);
        let p1y = i64::from(control.y);
        let p2y = i64::from(point.y);
        let ay = p0y - 2 * p1y + p2y;
        let ddy = 2 * ay;
        let mut dy = 2 * pieces * (p1y - p0y) + ay;
        let mut vy = (p0y + (1_i64 << 32)) * squared + squared / 2;

        let mut previous = from;
        for _ in 1..pieces {
            vx += dx;
            dx += ddx;
            vy += dy;
            dy += ddy;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "biased positive convex combination of i32 coordinates"
            )]
            let next = Point {
                x: ((u128::from(vx as u64) * recip) >> 64) as i32,
                y: ((u128::from(vy as u64) * recip) >> 64) as i32,
            };
            self.line(previous, next);
            previous = next;
        }
        self.line(previous, point);
    }

    fn close(&mut self) {
        if self.current != self.start {
            self.line(self.current, self.start);
        }
        self.current = self.start;
    }
}
