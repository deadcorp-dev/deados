//! Classic USER nonclient drawing adapted from the original nonclient owner.
//! Insets and rendering share one session metric policy; applications do not
//! draw captions, frame edges or the system close control themselves.
use crate::win32k::gdi::{Font, Pixels, Rect, fill_rect};
use deados_abi::{CAPTION_BUTTON_WIDTH, CAPTION_HEIGHT, FRAME_BORDER, SYSTEM_COLORS_RGB as COLORS};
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
        left: width as i32 - FRAME_BORDER - CAPTION_BUTTON_WIDTH - 2,
        right: width as i32 - FRAME_BORDER - 2,
        top: FRAME_BORDER + 2,
        bottom: FRAME_BORDER + CAPTION_HEIGHT - 3,
    }
}
pub fn additional_edges(canvas: &mut impl Pixels, caption: bool, border: usize, client_edge: bool) {
    let (width, height) = canvas.dimensions();
    let base = border - if client_edge { 2 } else { 0 };
    let outer = Rect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    if !caption && base != 0 {
        edge(canvas, outer, COLORS[6], COLORS[6]);
    }
    if client_edge {
        let mut area = inset(outer, base as i32);
        if caption {
            area.top += CAPTION_HEIGHT;
        }
        let inner = edge(canvas, area, COLORS[16], COLORS[20]);
        edge(canvas, inner, COLORS[21], COLORS[22]);
    }
}
pub fn paint(
    canvas: &mut impl Pixels,
    font: &mut Font<'_>,
    title: &[u16],
    active: bool,
    system_menu: bool,
    close_enabled: bool,
    close_pressed: bool,
) {
    let (width, height) = canvas.dimensions();
    let outer = Rect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    let inner = edge(canvas, outer, COLORS[22], COLORS[21]);
    let inner = edge(canvas, inner, COLORS[20], COLORS[16]);
    edge(canvas, inner, COLORS[15], COLORS[15]);
    let inner = inset(outer, FRAME_BORDER);
    let caption = Rect {
        bottom: inner.top + CAPTION_HEIGHT - 1,
        ..inner
    };
    fill(canvas, caption, COLORS[if active { 2 } else { 3 }]);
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
        let size = ((control.right - control.left).min(control.bottom - control.top) - 6).max(1);
        let x = control.left + (control.right - control.left - size) / 2 + i32::from(close_pressed);
        let y = control.top + (control.bottom - control.top - size) / 2 + i32::from(close_pressed);
        for row in 0..size {
            fill(
                canvas,
                Rect {
                    left: x + row,
                    top: y + row,
                    right: x + row + 1,
                    bottom: y + row + 1,
                },
                COLORS[if close_enabled { 18 } else { 17 }],
            );
            fill(
                canvas,
                Rect {
                    left: x + size - 1 - row,
                    top: y + row,
                    right: x + size - row,
                    bottom: y + row + 1,
                },
                COLORS[if close_enabled { 18 } else { 17 }],
            );
        }
        right = control.left - 2;
    }
    let mut logical = deados_abi::LogicalFont {
        height: 16,
        weight: 700,
        ..deados_abi::LogicalFont::default()
    };
    for (out, byte) in logical.face.iter_mut().zip(b"System") {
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
        }
        let rect = Rect {
            left: caption.left + 2,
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
            caption.top + (CAPTION_HEIGHT - 1 - cell) / 2,
            selection,
            COLORS[if active { 9 } else { 19 }],
        );
    }
}
