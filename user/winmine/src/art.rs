//! Original pixel artwork for DeadOS Minefield. All colors here are packed
//! 0xRRGGBB for a top-down 32-bit DIB; no game bitmap resources are reused.
use crate::{Board, Cell, Phase, Visibility};
use alloc::{vec, vec::Vec};

pub const CELL: usize = 16;
pub const BORDER: usize = 2;
pub const READOUT_W: usize = 44;
pub const READOUT_H: usize = 26;

const FACE: u32 = 0xcccccc;
const FIELD: u32 = 0xbebebe;
const GRID: u32 = 0x828282;
const WHITE: u32 = 0xffffff;
const SHEEN: u32 = 0xe9e9e9;
const SHADOW: u32 = 0x777777;
const HALF_SHADOW: u32 = 0xa4a4a4;
const INK: u32 = 0x24262a;
const RED: u32 = 0xe02424;

// Taller, heavy, original seven-column numerals. Pixel glyphs avoid
// dependence on small-font hinting and remain crisp at a one-pixel scale.
const DIGITS: [[u8; 10]; 9] = [
    [0; 10],
    [
        0b0011000, 0b0111000, 0b1111000, 0b0011000, 0b0011000, 0b0011000, 0b0011000, 0b0011000,
        0b1111110, 0b1111110,
    ],
    [
        0b0111110, 0b1111111, 0b0000011, 0b0000011, 0b0111110, 0b1111100, 0b1100000, 0b1100000,
        0b1111111, 0b1111111,
    ],
    [
        0b1111110, 0b1111111, 0b0000011, 0b0000011, 0b0111110, 0b0111110, 0b0000011, 0b0000011,
        0b1111111, 0b1111110,
    ],
    [
        0b0001100, 0b0011100, 0b0111100, 0b1101100, 0b1101100, 0b1111111, 0b1111111, 0b0001100,
        0b0001100, 0b0001100,
    ],
    [
        0b1111111, 0b1111111, 0b1100000, 0b1111110, 0b0000011, 0b0000011, 0b0000011, 0b1100011,
        0b1111110, 0b0111100,
    ],
    [
        0b0011110, 0b0110000, 0b1100000, 0b1111110, 0b1100011, 0b1100011, 0b1100011, 0b1100011,
        0b0111110, 0b0011100,
    ],
    [
        0b1111111, 0b1111111, 0b0000011, 0b0000110, 0b0000110, 0b0001100, 0b0001100, 0b0011000,
        0b0011000, 0b0011000,
    ],
    [
        0b0111110, 0b1100011, 0b1100011, 0b0111110, 0b0111110, 0b1100011, 0b1100011, 0b1100011,
        0b0111110, 0b0011100,
    ],
];
const NUMBER_COLORS: [u32; 9] = [
    0, 0x0000c9, 0x008000, 0xc80000, 0x61158d, 0x8c2100, 0x007a80, 0x202020, 0x515151,
];

fn rect(pixels: &mut [u32], stride: usize, x: usize, y: usize, w: usize, h: usize, color: u32) {
    for row in y..y + h {
        pixels[row * stride + x..row * stride + x + w].fill(color);
    }
}

pub fn tile(cell: Cell, phase: Phase, pressed: bool, keyboard: bool) -> [u32; CELL * CELL] {
    let open = cell.visibility == Visibility::Open || (phase == Phase::Lost && cell.mine);
    let down = pressed
        && cell.visibility == Visibility::Covered
        && matches!(phase, Phase::Ready | Phase::Playing);
    let mut pixels = [if open || down { FIELD } else { FACE }; CELL * CELL];
    if open || down {
        rect(&mut pixels, CELL, 0, 0, CELL, 1, GRID);
        rect(&mut pixels, CELL, 0, 0, 1, CELL, GRID);
        if open && cell.mine && cell.visibility == Visibility::Open {
            rect(&mut pixels, CELL, 1, 1, CELL - 1, CELL - 1, 0xe59385);
        }
    } else {
        // Strong two-pixel highlights and shadows, no heavy black grid on
        // covered squares. Exposed squares retain a single grid line.
        rect(&mut pixels, CELL, 0, 0, CELL, 1, WHITE);
        rect(&mut pixels, CELL, 0, 0, 1, CELL, WHITE);
        rect(&mut pixels, CELL, 1, 1, CELL - 2, 1, SHEEN);
        rect(&mut pixels, CELL, 1, 1, 1, CELL - 2, SHEEN);
        rect(&mut pixels, CELL, CELL - 1, 0, 1, CELL, SHADOW);
        rect(&mut pixels, CELL, 0, CELL - 1, CELL, 1, SHADOW);
        rect(&mut pixels, CELL, CELL - 2, 1, 1, CELL - 2, HALF_SHADOW);
        rect(&mut pixels, CELL, 1, CELL - 2, CELL - 2, 1, HALF_SHADOW);
    }

    if open && cell.mine {
        // Original diamond-bodied hazard with a small highlight.
        for y in 3usize..14 {
            for x in 3usize..14 {
                if x.abs_diff(8) + y.abs_diff(8) <= 5 {
                    pixels[y * CELL + x] = INK;
                }
            }
        }
        rect(&mut pixels, CELL, 6, 6, 3, 2, 0x7c858c);
        rect(&mut pixels, CELL, 8, 2, 1, 2, INK);
        rect(&mut pixels, CELL, 7, 2, 1, 1, 0xe3b130);
    } else if cell.visibility == Visibility::Flagged {
        // Original right-pointing triangular pennant, drawn on a
        // clearly visible metal mast and a two-step foot.
        rect(&mut pixels, CELL, 5, 3, 1, 10, INK);
        for (row, width) in [2, 4, 6, 8, 6, 4, 2].into_iter().enumerate() {
            rect(
                &mut pixels,
                CELL,
                6,
                3 + row,
                width,
                1,
                if row >= 5 { 0xb82121 } else { RED },
            );
        }
        // Highlight at the hoist; no stray pixels outside the silhouette.
        rect(&mut pixels, CELL, 6, 3, 1, 2, 0xff8880);
        rect(&mut pixels, CELL, 4, 12, 5, 1, INK);
        rect(&mut pixels, CELL, 3, 13, 8, 1, INK);
        if phase == Phase::Lost && !cell.mine {
            for i in 3..13 {
                pixels[i * CELL + i] = RED;
                pixels[i * CELL + 15 - i] = RED;
            }
        }
    } else if open && (1..=8).contains(&cell.adjacent) {
        let digit = cell.adjacent as usize;
        for (y, &row) in DIGITS[digit].iter().enumerate() {
            for x in 0..7 {
                if row & (0x40 >> x) != 0 {
                    pixels[(y + 3) * CELL + x + 5] = NUMBER_COLORS[digit];
                }
            }
        }
    }
    if keyboard {
        for i in (2..CELL - 2).step_by(2) {
            pixels[2 * CELL + i] = INK;
            pixels[(CELL - 3) * CELL + i] = INK;
            pixels[i * CELL + 2] = INK;
            pixels[i * CELL + CELL - 3] = INK;
        }
    }
    pixels
}

pub fn board_image(
    board: &Board,
    pressed: Option<usize>,
    keyboard: Option<usize>,
) -> (usize, usize, Vec<u32>) {
    let w = board.width * CELL + 2 * BORDER;
    let h = board.height * CELL + 2 * BORDER;
    let mut image = vec![FACE; w * h];
    rect(&mut image, w, 0, 0, w, 1, SHADOW);
    rect(&mut image, w, 0, 0, 1, h, SHADOW);
    rect(&mut image, w, 0, h - 1, w, 1, WHITE);
    rect(&mut image, w, w - 1, 0, 1, h, WHITE);
    rect(&mut image, w, 1, 1, w - 2, h - 2, GRID);
    for (i, &cell) in board.cells.iter().enumerate() {
        let x = BORDER + (i % board.width) * CELL;
        let y = BORDER + (i / board.width) * CELL;
        let tile = tile(cell, board.phase, pressed == Some(i), keyboard == Some(i));
        for dy in 0..CELL {
            image[(y + dy) * w + x..(y + dy) * w + x + CELL]
                .copy_from_slice(&tile[dy * CELL..(dy + 1) * CELL]);
        }
    }
    (w, h, image)
}

// Seven-segment codes, top/right-upper/right-lower/bottom/left-lower/
// left-upper/middle. The rectangular segment geometry and warm red-orange
// phosphor are original; these are not bitmaps from another game.
const SEG: [u8; 11] = [
    0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f, 0x40,
];
const BRIGHT: u32 = 0xff3415;
const DIM: u32 = 0x391412;
pub fn counter(value: i32) -> [u32; READOUT_W * READOUT_H] {
    let mut image = [0x150d0b; READOUT_W * READOUT_H];
    rect(&mut image, READOUT_W, 0, 0, READOUT_W, 1, SHADOW);
    rect(&mut image, READOUT_W, 0, 0, 1, READOUT_H, SHADOW);
    rect(&mut image, READOUT_W, 0, READOUT_H - 1, READOUT_W, 1, WHITE);
    rect(&mut image, READOUT_W, READOUT_W - 1, 0, 1, READOUT_H, WHITE);
    let n = value.clamp(-99, 999);
    let unsigned = n.unsigned_abs() as usize;
    let digits = [
        if n < 0 { 10 } else { unsigned / 100 },
        (unsigned / 10) % 10,
        unsigned % 10,
    ];
    for (i, d) in digits.into_iter().enumerate() {
        let x = 4 + i * 12;
        let y = 3;
        let mask = SEG[d];
        for (bit, (dx, dy, w, h)) in [
            (1, 0, 9, 2),
            (9, 2, 2, 7),
            (9, 11, 2, 7),
            (1, 18, 9, 2),
            (0, 11, 2, 7),
            (0, 2, 2, 7),
            (1, 9, 9, 2),
        ]
        .into_iter()
        .enumerate()
        {
            rect(
                &mut image,
                READOUT_W,
                x + dx,
                y + dy,
                w,
                h,
                if mask & (1 << bit) != 0 { BRIGHT } else { DIM },
            );
        }
    }
    image
}

pub fn reset_badge(phase: Phase, pressed: bool, background: u32) -> [u32; 16 * 16] {
    let mut pixels = [background; 16 * 16];
    let (face, shade, shine) = match phase {
        Phase::Won => (0x7fd56b, 0x3a8c43, 0xc5f6b4),
        Phase::Lost => (0xf58e73, 0xb34a38, 0xffc0a8),
        _ => (0xf5ca54, 0xba8c26, 0xffedac),
    };
    for y in 0..16 {
        for x in 0..16 {
            let dx = 2 * x as i32 - 15;
            let dy = 2 * y as i32 - 15;
            let radius = dx * dx + dy * dy;
            if radius <= 225 {
                pixels[y * 16 + x] = if radius > 185 {
                    INK
                } else if radius > 130 && dx + dy > 4 {
                    shade
                } else if radius > 130 && dx + dy < -5 {
                    shine
                } else {
                    face
                };
            }
        }
    }
    // A cheerful, independently drawn little face. Broad open smile,
    // white tooth highlight and colored cheeks distinguish the artwork.
    // It also reacts when the player holds a square down.
    let cheek = match phase {
        Phase::Lost => 0xd16d5d,
        Phase::Won => 0x68b45a,
        _ => 0xe7a44b,
    };
    rect(&mut pixels, 16, 3, 8, 2, 1, cheek);
    rect(&mut pixels, 16, 11, 8, 2, 1, cheek);
    match (phase, pressed) {
        (Phase::Lost, _) => {
            // Sad brows and a downturned mouth.
            for (x, y) in [
                (4, 5),
                (5, 4),
                (6, 5),
                (9, 5),
                (10, 4),
                (11, 5),
                (5, 11),
                (6, 10),
                (7, 9),
                (8, 9),
                (9, 10),
                (10, 11),
            ] {
                pixels[y * 16 + x] = INK;
            }
            rect(&mut pixels, 16, 5, 6, 1, 2, INK);
            rect(&mut pixels, 16, 10, 6, 1, 2, INK);
        }
        (Phase::Won, _) => {
            // Closed, happy eyes and a wide grin.
            for (x, y) in [(4, 6), (5, 5), (6, 6), (9, 6), (10, 5), (11, 6)] {
                pixels[y * 16 + x] = INK;
            }
            rect(&mut pixels, 16, 5, 9, 6, 1, INK);
            rect(&mut pixels, 16, 6, 10, 4, 2, INK);
            rect(&mut pixels, 16, 6, 9, 4, 1, WHITE);
        }
        (_, true) => {
            rect(&mut pixels, 16, 4, 5, 2, 2, INK);
            rect(&mut pixels, 16, 10, 5, 2, 2, INK);
            rect(&mut pixels, 16, 7, 9, 2, 1, INK);
            rect(&mut pixels, 16, 6, 10, 4, 2, INK);
            rect(&mut pixels, 16, 7, 12, 2, 1, INK);
            rect(&mut pixels, 16, 7, 10, 2, 2, shade);
        }
        _ => {
            rect(&mut pixels, 16, 4, 5, 2, 2, INK);
            rect(&mut pixels, 16, 10, 5, 2, 2, INK);
            rect(&mut pixels, 16, 5, 9, 6, 1, INK);
            rect(&mut pixels, 16, 5, 10, 6, 1, INK);
            rect(&mut pixels, 16, 6, 11, 4, 1, INK);
            rect(&mut pixels, 16, 6, 9, 4, 1, WHITE);
            rect(&mut pixels, 16, 7, 10, 2, 1, 0xc55d32);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    fn square(visibility: Visibility, adjacent: u8) -> Cell {
        Cell {
            visibility,
            adjacent,
            mine: false,
        }
    }
    #[test]
    fn tiles_have_distinct_states_and_bold_digits() {
        let hidden = tile(square(Visibility::Covered, 8), Phase::Playing, false, false);
        let other_hidden = tile(square(Visibility::Covered, 1), Phase::Playing, false, false);
        assert_eq!(hidden, other_hidden);
        assert_eq!(hidden[0], WHITE);
        let down = tile(square(Visibility::Covered, 8), Phase::Playing, true, false);
        assert_eq!(down[8 * CELL + 8], FIELD);
        let opened = tile(square(Visibility::Open, 1), Phase::Playing, false, false);
        assert_ne!(hidden, opened);
        assert!(opened.iter().filter(|&&c| c == NUMBER_COLORS[1]).count() >= 25);
        assert_eq!(opened[0], GRID);
        let flag = tile(square(Visibility::Flagged, 0), Phase::Playing, false, false);
        assert!(flag.contains(&RED));
        assert_eq!(flag[6 * CELL + 13], RED);
        assert_ne!(flag[3 * CELL + 13], RED);
        let two = tile(square(Visibility::Open, 2), Phase::Playing, false, false);
        assert!(two.iter().filter(|&&c| c == NUMBER_COLORS[2]).count() >= 35);
    }
    #[test]
    fn two_and_three_have_even_pixel_strokes() {
        for number in [2u8, 3] {
            let p = tile(
                square(Visibility::Open, number),
                Phase::Playing,
                false,
                false,
            );
            let color = NUMBER_COLORS[number as usize];
            // The upper and lower bars are broad, with two-pixel right stems.
            for row in [5, 6] {
                assert_eq!(p[row * CELL + 10], color);
                assert_eq!(p[row * CELL + 11], color);
            }
            assert!(p[4 * CELL + 5..4 * CELL + 12].iter().all(|&v| v == color));
            assert!(p[11 * CELL + 5..11 * CELL + 12].iter().all(|&v| v == color));
            let lower = if number == 2 { 5 } else { 10 };
            assert_eq!(p[9 * CELL + lower], color);
            assert_eq!(p[10 * CELL + lower + 1], color);
        }
    }
    #[test]
    fn board_dimensions_and_counters() {
        let b = Board::new(30, 16, 99, 25);
        let (w, h, pixels) = board_image(&b, None, None);
        assert_eq!((w, h), (484, 260));
        assert_eq!(pixels.len(), w * h);
        assert_ne!(counter(0), counter(9));
        assert_ne!(counter(-1), counter(1));
        assert_eq!(counter(1000), counter(999));
        assert_eq!(counter(-100), counter(-99));
        assert_eq!(counter(888).len(), 44 * 26);
        assert!(counter(888).iter().filter(|&&px| px == BRIGHT).count() > 300);
        assert_ne!(
            reset_badge(Phase::Playing, false, FACE),
            reset_badge(Phase::Playing, true, FACE)
        );
        assert_ne!(
            reset_badge(Phase::Won, false, FACE),
            reset_badge(Phase::Lost, false, FACE)
        );
    }
}
