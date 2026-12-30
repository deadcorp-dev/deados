//! Flat caption controls and a thin outline. See the LiberNT shell-frame
//! references in DESIGN-REFERENCES.txt for sizing, states and palette.
use super::*;
use deados_abi::{Appearance, system_colors_rgb};

pub(super) fn ink(appearance: Appearance, active: bool) -> u32 {
    system_colors_rgb(appearance)[if active { 9 } else { 19 }]
}

fn glyph(canvas: &mut impl Pixels, rect: Rect, button: u32, restore: bool, color: u32) {
    let x = (rect.left + rect.right - 10) / 2;
    let y = (rect.top + rect.bottom - 10) / 2;
    if rect.right - rect.left < 10 {
        return;
    }
    let mut line = |left, top, right, bottom| {
        fill(
            canvas,
            Rect {
                left: x + left,
                top: y + top,
                right: x + right,
                bottom: y + bottom,
            },
            color,
        );
    };
    match button {
        CLOSE => {
            for i in 0..10 {
                for col in [i, 9 - i] {
                    line(col, i, col + 1, i + 1);
                }
            }
        }
        MINIMIZE => line(0, 5, 10, 6),
        _ => {
            let d = if restore { 2 } else { 0 };
            if restore {
                line(2, 0, 10, 1);
                line(9, 1, 10, 8);
                line(8, 7, 9, 8);
                line(2, 1, 3, 2);
            }
            line(1, d, 9 - d, d + 1);
            line(0, d + 1, 1, 9);
            line(9 - d, d + 1, 10 - d, 9);
            line(1, 9, 9 - d, 10);
        }
    }
}

pub(super) fn paint(
    canvas: &mut impl Pixels,
    outer: Rect,
    appearance: Appearance,
    active: bool,
    system_menu: bool,
    close_enabled: bool,
    size_buttons: u32,
    maximized: bool,
    rounded: bool,
    hot: u32,
    pressed: u32,
) -> (Rect, i32) {
    let colors = system_colors_rgb(appearance);
    let face = colors[if active { 2 } else { 3 }];
    let border = colors[if active { 10 } else { 11 }];
    let mut inner = edge(canvas, outer, border, border);
    for _ in 1..FRAME_BORDER {
        inner = edge(canvas, inner, face, face);
    }
    let caption = Rect {
        top: 1,
        bottom: FRAME_BORDER + CAPTION_HEIGHT,
        ..inner
    };
    fill(
        canvas,
        Rect {
            left: 1,
            right: outer.right - 1,
            ..caption
        },
        face,
    );
    let mut right = caption.right - 6;
    if system_menu {
        for button in [CLOSE, MAXIMIZE, MINIMIZE] {
            if button != CLOSE && size_buttons == 0 {
                break;
            }
            let rect = button_rect(outer.right as u32, true, button);
            let enabled = if button == CLOSE {
                close_enabled
            } else {
                size_buttons & button != 0
            };
            let mut color = ink(appearance, active && enabled);
            if enabled && (pressed == button || pressed == 0 && hot == button) {
                let bg = if button == CLOSE {
                    color = 0xffffff;
                    if pressed == button {
                        0xb2281b
                    } else {
                        0xc42b1c
                    }
                } else {
                    color = ink(appearance, true);
                    match (appearance, pressed == button) {
                        (Appearance::Dark, true) => 0x303030,
                        (Appearance::Dark, false) => 0x393939,
                        (_, true) => 0xdcdcdc,
                        (_, false) => 0xe7e7e7,
                    }
                };
                fill(canvas, rect, bg);
            }
            glyph(canvas, rect, button, maximized, color);
            right = rect.left - 4;
        }
    }
    if rounded {
        // The compositor clips outside this contour, including at the
        // bottom where a live client starts three pixels from either edge.
        for (row, &inset) in CORNER.iter().enumerate() {
            let end = if row == 0 {
                8
            } else {
                CORNER[row - 1].max(inset + 1)
            };
            for y in [row as i32, outer.bottom - 1 - row as i32] {
                for x in inset..end {
                    for px in [x, outer.right - 1 - x] {
                        canvas.write(px as u32, y as u32, border);
                    }
                }
            }
        }
    }
    (caption, right)
}
