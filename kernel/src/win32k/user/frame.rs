//! USER nonclient drawing for Classic and Windows 11.
//! Insets and rendering share one session metric policy; applications do not
//! draw captions, frame edges or the system close control themselves.
use crate::win32k::gdi::{Font, Pixels, Rect, fill_rect};
use deados_abi::{CAPTION_BUTTON_WIDTH, CAPTION_HEIGHT, FRAME_BORDER, SYSTEM_COLORS_RGB as COLORS};
mod modern;

pub const CLOSE: u32 = 1;
pub const MAXIMIZE: u32 = 0x10000;
pub const MINIMIZE: u32 = 0x20000;

/// Horizontal inset of a rounded frame, measured from the nearest outer row.
/// The shape stays inside the border so no client pixels are lost.
pub const CORNER: [i32; 6] = [5, 3, 2, 1, 1, 0];

pub fn button_rect(width: u32, modern: bool, button: u32) -> Rect {
    if modern {
        // Keep all three buttons reachable even on narrow tool windows.
        let w = deados_abi::MODERN_BUTTON_WIDTH.min((width as i32 - 2).max(0) / 3);
        let right = width as i32
            - 1
            - w * match button {
                CLOSE => 0,
                MAXIMIZE => 1,
                _ => 2,
            };
        Rect {
            left: right - w,
            right,
            top: 1,
            bottom: FRAME_BORDER + CAPTION_HEIGHT,
        }
    } else if button == CLOSE {
        close_rect(width)
    } else {
        size_rect(width, button == MAXIMIZE)
    }
}

fn inset(r: Rect, n: i32) -> Rect {
    Rect {
        left: r.left + n,
        top: r.top + n,
        right: r.right - n,
        bottom: r.bottom - n,
    }
}
fn fill(canvas: &mut impl Pixels, rect: Rect, color: u32) {
    fill_rect(canvas, rect, color);
}
fn edge(canvas: &mut impl Pixels, r: Rect, light: u32, dark: u32) -> Rect {
    fill(
        canvas,
        Rect {
            right: r.left + 1,
            bottom: r.bottom - 1,
            ..r
        },
        light,
    );
    fill(
        canvas,
        Rect {
            bottom: r.top + 1,
            ..r
        },
        light,
    );
    fill(
        canvas,
        Rect {
            left: r.right - 1,
            top: r.top + 1,
            ..r
        },
        dark,
    );
    fill(
        canvas,
        Rect {
            top: r.bottom - 1,
            ..r
        },
        dark,
    );
    inset(r, 1)
}
pub fn close_rect(width: u32) -> Rect {
    Rect {
        left: width as i32 - FRAME_BORDER - (CAPTION_BUTTON_WIDTH - 2) - 2,
        right: width as i32 - FRAME_BORDER - 2,
        top: FRAME_BORDER + 2,
        bottom: FRAME_BORDER + CAPTION_HEIGHT - 3,
    }
}
/// Classic caption controls are adjacent except for the two-pixel gap
/// between Close and the minimize/maximize pair. Hit testing uses these too.
pub fn size_rect(width: u32, maximize: bool) -> Rect {
    let close = close_rect(width);
    let w = close.right - close.left;
    let right = close.left - 2 - if maximize { 0 } else { w };
    Rect {
        left: right - w,
        right,
        ..close
    }
}
/// ReactOS uses the 12-ppem Marlett 'r' strike inside its 16x14 classic
/// caption button. Original font authors and permission: licenses/reactos/Marlett.txt.
const CLOSE_INK: [u8; 7] = [0xc3, 0x66, 0x3c, 0x18, 0x3c, 0x66, 0xc3];

fn close_symbol(canvas: &mut impl Pixels, control: Rect, enabled: bool, pressed: bool) {
    let x = control.left + (control.right - control.left - 8) / 2 + i32::from(pressed);
    let y = control.top + (control.bottom - control.top - 8) / 2 + i32::from(pressed);
    let mut draw = |x: i32, y: i32, color: u32| {
        for (row, bits) in CLOSE_INK.into_iter().enumerate() {
            for col in 0..8 {
                if bits & (0x80 >> col) != 0 {
                    let px = x + col;
                    let py = y + row as i32;
                    if px >= control.left
                        && px < control.right
                        && py >= control.top
                        && py < control.bottom
                    {
                        canvas.write(px as u32, py as u32, color);
                    }
                }
            }
        }
    };
    if !enabled {
        draw(x + 1, y + 1, COLORS[20]);
    }
    draw(x, y, COLORS[if enabled { 18 } else { 17 }]);
}

fn size_button(
    canvas: &mut impl Pixels,
    r: Rect,
    maximize: bool,
    restore: bool,
    enabled: bool,
    pressed: bool,
) {
    fill(canvas, r, COLORS[15]);
    let r = edge(
        canvas,
        r,
        COLORS[if pressed { 16 } else { 20 }],
        COLORS[if pressed { 20 } else { 21 }],
    );
    let r = edge(
        canvas,
        r,
        COLORS[if pressed { 21 } else { 22 }],
        COLORS[if pressed { 22 } else { 16 }],
    );
    let color = COLORS[if enabled { 18 } else { 17 }];
    let x = r.left + 1 + i32::from(pressed);
    let y = r.top + 1 + i32::from(pressed);
    let box_rect = |canvas: &mut _, x, y, w, h| {
        fill(
            canvas,
            Rect {
                left: x,
                top: y,
                right: x + w,
                bottom: y + 2,
            },
            color,
        );
        fill(
            canvas,
            Rect {
                left: x,
                top: y + 2,
                right: x + 1,
                bottom: y + h,
            },
            color,
        );
        fill(
            canvas,
            Rect {
                left: x + w - 1,
                top: y + 2,
                right: x + w,
                bottom: y + h,
            },
            color,
        );
        fill(
            canvas,
            Rect {
                left: x,
                top: y + h - 1,
                right: x + w,
                bottom: y + h,
            },
            color,
        );
    };
    if !maximize {
        fill(
            canvas,
            Rect {
                left: x + 1,
                top: y + 6,
                right: x + 8,
                bottom: y + 8,
            },
            color,
        );
    } else if restore {
        box_rect(canvas, x + 3, y, 7, 6);
        fill(
            canvas,
            Rect {
                left: x,
                top: y + 3,
                right: x + 7,
                bottom: y + 9,
            },
            COLORS[15],
        );
        box_rect(canvas, x, y + 3, 7, 6);
    } else {
        box_rect(canvas, x + 1, y, 9, 8);
    }
}
pub fn additional_edges(
    canvas: &mut impl Pixels,
    caption: bool,
    border: usize,
    client_edge: bool,
    appearance: deados_abi::Appearance,
) {
    let modern = appearance.modern();
    let colors = deados_abi::system_colors_rgb(appearance);
    let (width, height) = canvas.dimensions();
    let base = border - if client_edge { 2 } else { 0 };
    let outer = Rect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    if !caption && base != 0 {
        edge(canvas, outer, colors[6], colors[6]);
    }
    if client_edge {
        let mut area = inset(outer, base as i32);
        if caption {
            area.top += CAPTION_HEIGHT;
        }
        if modern {
            let inner = edge(canvas, area, colors[16], colors[16]);
            edge(canvas, inner, colors[5], colors[5]);
        } else {
            let inner = edge(canvas, area, colors[16], colors[20]);
            edge(canvas, inner, colors[21], colors[22]);
        }
    }
}
pub fn paint(
    canvas: &mut impl Pixels,
    font: &mut Font<'_>,
    title: &[u16],
    icon: Option<&deados_abi::CaptionIcon>,
    active: bool,
    system_menu: bool,
    close_enabled: bool,
    close_pressed: bool,
    size_buttons: u32,
    maximized: bool,
    size_pressed: u32,
    appearance: deados_abi::Appearance,
    rounded: bool,
    hot: u32,
) {
    let modern = appearance.modern();
    let (width, height) = canvas.dimensions();
    let outer = Rect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    let (caption, right) = if modern {
        modern::paint(
            canvas,
            outer,
            appearance,
            active,
            system_menu,
            close_enabled,
            size_buttons,
            maximized,
            rounded,
            hot,
            if close_pressed { CLOSE } else { size_pressed },
        )
    } else {
        classic(
            canvas,
            outer,
            active,
            system_menu,
            close_enabled,
            close_pressed,
            size_buttons,
            maximized,
            size_pressed,
        )
    };
    let mut logical = deados_abi::LogicalFont {
        height: if modern { -12 } else { -11 },
        weight: if modern { 400 } else { 700 },
        ..deados_abi::LogicalFont::default()
    };
    let face: &[u8] = if modern { b"Selawik" } else { b"Tahoma" };
    for (out, byte) in logical.face.iter_mut().zip(face) {
        *out = u16::from(*byte);
    }
    if let Ok(selection) = font.resolve(&logical) {
        let cell = font.cell_height(selection).unwrap_or(16);
        // The text owner clips to this actual caption rectangle, including
        // the close control's reserved pixels, rather than a fixed title size.
        struct Clip<'a, P: Pixels> {
            pixels: &'a mut P,
            rect: Rect,
        }
        impl<P: Pixels> Pixels for Clip<'_, P> {
            fn dimensions(&self) -> (u32, u32) {
                self.pixels.dimensions()
            }
            fn read(&self, x: u32, y: u32) -> Option<u32> {
                if (x as i32) >= self.rect.left
                    && (x as i32) < self.rect.right
                    && (y as i32) >= self.rect.top
                    && (y as i32) < self.rect.bottom
                {
                    self.pixels.read(x, y)
                } else {
                    None
                }
            }
            fn write(&mut self, x: u32, y: u32, color: u32) {
                if self.read(x, y).is_some() {
                    self.pixels.write(x, y, color);
                }
            }
            fn blend(&mut self, x: u32, y: u32, color: u32, coverage: u8) {
                if (x as i32) >= self.rect.left
                    && (x as i32) < self.rect.right
                    && (y as i32) >= self.rect.top
                    && (y as i32) < self.rect.bottom
                {
                    self.pixels.blend(x, y, color, coverage);
                }
            }
        }
        let mut title_left = caption.left + if modern { 7 } else { 2 };
        let height = caption.bottom - caption.top;
        if let Some(image) = icon.filter(|_| right - title_left >= 16) {
            let ox = title_left;
            let oy = caption.top + (height - 16) / 2;
            for y in 0..16 {
                for x in 0..16 {
                    let pixel = image[y * 16 + x];
                    let (px, py) = ((ox + x as i32) as u32, (oy + y as i32) as u32);
                    let base = if pixel & 0x80000000 != 0 {
                        canvas.read(px, py).unwrap_or(0) & 0x00ffffff
                    } else {
                        0
                    };
                    canvas.write(px, py, base ^ (pixel & 0x00ffffff));
                }
            }
            title_left += if modern { 22 } else { 18 };
        }
        let rect = Rect {
            left: title_left,
            right,
            ..caption
        };
        let mut clip = Clip {
            pixels: canvas,
            rect,
        };
        font.draw_selected(
            &mut clip,
            title,
            rect.left,
            caption.top + (height - cell) / 2,
            selection,
            if modern {
                modern::ink(appearance, active)
            } else {
                COLORS[if active { 9 } else { 19 }]
            },
        );
    }
}

fn classic(
    canvas: &mut impl Pixels,
    outer: Rect,
    active: bool,
    system_menu: bool,
    close_enabled: bool,
    close_pressed: bool,
    size_buttons: u32,
    maximized: bool,
    size_pressed: u32,
) -> (Rect, i32) {
    let width = outer.right as u32;
    let inner = edge(canvas, outer, COLORS[20], COLORS[21]);
    let inner = edge(canvas, inner, COLORS[22], COLORS[16]);
    edge(canvas, inner, COLORS[15], COLORS[15]);
    let inner = inset(outer, FRAME_BORDER);
    let caption = Rect {
        bottom: inner.top + CAPTION_HEIGHT - 1,
        ..inner
    };
    let start = COLORS[if active { 2 } else { 3 }];
    let end = COLORS[if active { 27 } else { 28 }];
    let span = (caption.right - caption.left - 1).max(1) as u32;
    for x in caption.left..caption.right {
        let position = (x - caption.left) as u32;
        let mut color = 0;
        for shift in [0, 8, 16] {
            color |= ((((start >> shift) & 255) * (span - position)
                + ((end >> shift) & 255) * position)
                / span)
                << shift;
        }
        fill(
            canvas,
            Rect {
                left: x,
                right: x + 1,
                ..caption
            },
            color,
        );
    }
    fill(
        canvas,
        Rect {
            top: caption.bottom,
            bottom: caption.bottom + 1,
            ..caption
        },
        COLORS[15],
    );
    let mut right = caption.right - 2;
    if system_menu {
        let control = close_rect(width);
        fill(canvas, control, COLORS[15]);
        let button = edge(
            canvas,
            control,
            COLORS[if close_pressed { 16 } else { 20 }],
            COLORS[if close_pressed { 20 } else { 21 }],
        );
        edge(
            canvas,
            button,
            COLORS[if close_pressed { 21 } else { 22 }],
            COLORS[if close_pressed { 22 } else { 16 }],
        );
        close_symbol(canvas, control, close_enabled, close_pressed);
        right = control.left - 2;
        if size_buttons != 0 {
            for (maximize, flag) in [(true, 0x10000), (false, 0x20000)] {
                let rect = size_rect(width, maximize);
                size_button(
                    canvas,
                    rect,
                    maximize,
                    maximized,
                    size_buttons & flag != 0,
                    size_pressed == flag,
                );
                right = rect.left - 2;
            }
        }
    }
    (caption, right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32k::gdi::Surface;

    #[test]
    fn classic_close_ink_matches_marlett_and_tracks_pressed_and_disabled_states() {
        let r = close_rect(100);
        assert_eq!((r.right - r.left, r.bottom - r.top), (16, 14));
        let mut bytes = [0; 100 * 24 * 4];
        let mut surface = Surface::new(&mut bytes, 100, 24, 100 * 4).unwrap();
        for (enabled, pressed) in [(true, false), (true, true), (false, false), (false, true)] {
            fill(&mut surface, r, COLORS[15]);
            close_symbol(&mut surface, r, enabled, pressed);
            let x = r.left + 4 + i32::from(pressed);
            let y = r.top + 3 + i32::from(pressed);
            let ink = |x: i32, y: i32| {
                (0..8).contains(&x)
                    && (0..7).contains(&y)
                    && CLOSE_INK[y as usize] & (0x80 >> x) != 0
            };
            for py in r.top..r.bottom {
                for px in r.left..r.right {
                    let expected = if ink(px - x, py - y) {
                        COLORS[if enabled { 18 } else { 17 }]
                    } else if !enabled && ink(px - x - 1, py - y - 1) {
                        COLORS[20]
                    } else {
                        COLORS[15]
                    };
                    assert_eq!(surface.read(px as u32, py as u32), Some(expected));
                }
            }
        }
    }
}
