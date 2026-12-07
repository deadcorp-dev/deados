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
        for (row, line) in accumulator.cells.chunks_exact(stride).enumerate() {
            let mut sum = 0_i32;
            for (column, cell) in line[..width].iter().enumerate() {
                sum += cell;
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
                    emit(column as i32, (top + row) as i32, byte as u8);
                }
            }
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
        let x_at = |y: i32| {
            let (dx, dy) = (i64::from(low.x - high.x), i64::from(low.y - high.y));
            // |x| stays inside the box, so the quotient fits.
            #[allow(clippy::cast_possible_truncation, reason = "between the endpoints' x")]
            let offset = (dx * i64::from(y - high.y)).div_euclid(dy) as i32;
            high.x + offset
        };
        let mut row = first >> 8;
        while row * 256 < last {
            let row_top = first.max(row * 256);
            let row_bottom = last.min(row * 256 + 256);
            if row_top < row_bottom {
                self.row(
                    row - self.top,
                    [x_at(row_top), row_top - row * 256],
                    [x_at(row_bottom), row_bottom - row * 256],
                    direction,
                );
            }
            row += 1;
        }
    }

    /// One piece of a line inside a single row, from `from` to `to` (x in box
    /// 24.8 units, y in 0..=256 within the row), walked across its cells.
    fn row(&mut self, row: i32, from: [i32; 2], to: [i32; 2], direction: i32) {
        let [start_x, start_y] = from;
        let [end_x, end_y] = to;
        let first = start_x >> 8;
        let last = end_x >> 8;
        if first == last {
            self.cell(
                row,
                first,
                direction * (end_y - start_y),
                (start_x - first * 256) + (end_x - first * 256),
            );
            return;
        }
        let (dx, dy) = (i64::from(end_x - start_x), i64::from(end_y - start_y));
        // The y where the piece crosses the vertical line at `boundary`.
        #[allow(
            clippy::cast_possible_truncation,
            reason = "between the piece's y values, at most 256"
        )]
        let y_at = |boundary: i32| start_y + (dy * i64::from(boundary - start_x) / dx) as i32;
        let (mut x, mut y, mut column) = (start_x, start_y, first);
        let step = if last > first { 1 } else { -1 };
        while column != last {
            let boundary = if step > 0 {
                (column + 1) * 256
            } else {
                column * 256
            };
            let next_y = y_at(boundary);
            self.cell(
                row,
                column,
                direction * (next_y - y),
                (x - column * 256) + (boundary - column * 256),
            );
            (x, y, column) = (boundary, next_y, column + step);
        }
        self.cell(
            row,
            last,
            direction * (end_y - y),
            (x - last * 256) + (end_x - last * 256),
        );
    }

    /// Add a piece of height `height` (signed by direction) whose x positions
    /// inside cell `column` sum to `sum` (24.8): the cell gets the area right
    /// of the piece, every cell further right the full height.
    fn cell(&mut self, row: i32, column: i32, height: i32, sum: i32) {
        if height == 0 {
            return;
        }
        let (Ok(row), Ok(column)) = (usize::try_from(row), usize::try_from(column.max(0))) else {
            return;
        };
        let column = column.min(self.stride - 2);
        let at = row * self.stride + column;
        if let Some([cell, next]) = self
            .cells
            .get_mut(at..at + 2)
            .and_then(|pair| <&mut [i32; 2]>::try_from(pair).ok())
        {
            *cell += height * (512 - sum);
            *next += height * sum;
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
        let deviation = i64::from((from.x - 2 * control.x + point.x).abs())
            + i64::from((from.y - 2 * control.y + point.y).abs());
        let pieces = (isqrt(deviation / FLATNESS) + 1).min(MAX_PIECES);
        let squared = pieces * pieces;
        let at = |step: i64, p0: i32, p1: i32, p2: i32| {
            let rest = pieces - step;
            let value = i64::from(p0) * rest * rest
                + 2 * i64::from(p1) * step * rest
                + i64::from(p2) * step * step;
            // A weighted mean of the three coordinates.
            #[allow(clippy::cast_possible_truncation, reason = "a mean of i32 values")]
            let mean = ((value + squared / 2).div_euclid(squared)) as i32;
            mean
        };
        let mut previous = from;
        for step in 1..=pieces {
            let next = if step == pieces {
                point
            } else {
                Point {
                    x: at(step, from.x, control.x, point.x),
                    y: at(step, from.y, control.y, point.y),
                }
            };
            self.line(previous, next);
            previous = next;
        }
        self.current = point;
    }

    fn close(&mut self) {
        if self.current != self.start {
            self.line(self.current, self.start);
        }
        self.current = self.start;
    }
}

fn isqrt(value: i64) -> i64 {
    if value <= 0 {
        return 0;
    }
    let mut root = 0_i64;
    let mut bit = 1_i64 << 62;
    while bit > value {
        bit >>= 2;
    }
    let mut rest = value;
    while bit != 0 {
        if rest >= root + bit {
            rest -= root + bit;
            root = (root >> 1) + bit;
        } else {
            root >>= 1;
        }
        bit >>= 2;
    }
    root
}
