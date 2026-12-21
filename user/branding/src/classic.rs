//! Small, original DeadOS classic shell glyphs. Integer pixel primitives
//! keep the 16-pixel variants crisp and make the palette independent of DPI.
use super::{blend, colorref, dib_pixel};

#[derive(Clone, Copy)]
pub enum Icon {
    Programs,
    Documents,
    Settings,
    Search,
    Help,
    Run,
    Logoff,
    Shutdown,
    Window,
    Desktop,
    UsbStorage,
    Ethernet,
    EthernetOffline,
    WirelessOffline,
    Wireless,
    Refresh,
}
const TRANSPARENT: u32 = 0x01000000;
const DARK: u32 = colorref(62, 62, 62);
const SHADOW: u32 = colorref(130, 130, 130);
const LIGHT: u32 = colorref(240, 240, 235);
const WHITE: u32 = colorref(255, 255, 255);
const BLUE: u32 = colorref(54, 97, 157);
const PALE: u32 = colorref(162, 199, 232);
const GOLD: u32 = colorref(229, 177, 69);
const CREAM: u32 = colorref(255, 230, 143);
const RED: u32 = colorref(180, 45, 42);
type Pixels = [u32; 256];
fn rect(p: &mut Pixels, x: i32, y: i32, w: i32, h: i32, c: u32) {
    for yy in y.max(0)..(y + h).min(16) {
        for xx in x.max(0)..(x + w).min(16) {
            p[(yy * 16 + xx) as usize] = c;
        }
    }
}
fn frame(p: &mut Pixels, x: i32, y: i32, w: i32, h: i32, c: u32) {
    rect(p, x, y, w, h, DARK);
    rect(p, x + 1, y + 1, w - 2, h - 2, c);
    rect(p, x + 1, y + 1, w - 2, 1, WHITE);
    rect(p, x + 1, y + 1, 1, h - 2, LIGHT);
}
fn disk(p: &mut Pixels, cx: i32, cy: i32, r: i32, c: u32) {
    for y in (cy - r).max(0)..=(cy + r).min(15) {
        for x in (cx - r).max(0)..=(cx + r).min(15) {
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r {
                p[(y * 16 + x) as usize] = c;
            }
        }
    }
}
fn gear(p: &mut Pixels, x: i32, y: i32, r: i32) {
    for (dx, dy) in [
        (0, -r),
        (-r, 0),
        (r, 0),
        (0, r),
        (-r + 1, -r + 1),
        (r - 1, -r + 1),
        (-r + 1, r - 1),
        (r - 1, r - 1),
    ] {
        rect(p, x + dx - 1, y + dy - 1, 3, 3, DARK);
        rect(p, x + dx - 1, y + dy - 1, 2, 2, LIGHT);
    }
    disk(p, x, y, r, DARK);
    disk(p, x, y, r - 1, LIGHT);
    disk(p, x, y, (r / 2).max(1), SHADOW);
    if r >= 4 {
        disk(p, x - 1, y - 1, 1, WHITE);
    }
}
fn window(p: &mut Pixels, x: i32, y: i32, w: i32, h: i32) {
    frame(p, x, y, w, h, LIGHT);
    rect(p, x + 1, y + 1, w - 2, 3, BLUE);
    rect(p, x + 2, y + 2, w - 6, 1, PALE);
    rect(p, x + w - 3, y + 2, 1, 1, WHITE);
    rect(p, x + 2, y + 5, w - 4, h - 7, WHITE);
}
fn artwork(icon: Icon) -> Pixels {
    let mut p = [TRANSPARENT; 256];
    match icon {
        Icon::Programs => {
            rect(&mut p, 1, 3, 6, 3, DARK);
            frame(&mut p, 1, 5, 14, 9, GOLD);
            rect(&mut p, 2, 6, 12, 7, CREAM);
            window(&mut p, 5, 4, 10, 10);
        }
        Icon::Documents => {
            frame(&mut p, 3, 1, 10, 13, LIGHT);
            frame(&mut p, 1, 3, 10, 12, WHITE);
            for y in [6, 8, 10] {
                rect(&mut p, 3, y, 6, 1, SHADOW);
            }
            disk(&mut p, 11, 10, 5, DARK);
            disk(&mut p, 11, 10, 4, PALE);
            disk(&mut p, 11, 10, 3, WHITE);
            rect(&mut p, 11, 7, 1, 4, BLUE);
            rect(&mut p, 11, 10, 3, 1, BLUE);
        }
        Icon::Settings => {
            window(&mut p, 1, 2, 13, 12);
            gear(&mut p, 11, 10, 4);
        }
        Icon::Search => {
            for i in 0..6 {
                rect(&mut p, 8 + i, 8 + i, 3, 2, DARK);
                rect(&mut p, 9 + i, 8 + i, 1, 1, LIGHT);
            }
            disk(&mut p, 6, 6, 5, DARK);
            disk(&mut p, 6, 6, 4, SHADOW);
            disk(&mut p, 6, 6, 3, PALE);
            rect(&mut p, 4, 4, 2, 1, WHITE);
        }
        Icon::Help => {
            disk(&mut p, 7, 7, 7, DARK);
            disk(&mut p, 7, 7, 6, BLUE);
            disk(&mut p, 6, 6, 4, colorref(79, 131, 193));
            rect(&mut p, 5, 3, 5, 1, WHITE);
            rect(&mut p, 4, 4, 1, 2, WHITE);
            rect(&mut p, 9, 4, 1, 3, WHITE);
            rect(&mut p, 7, 6, 3, 1, WHITE);
            rect(&mut p, 6, 7, 2, 2, WHITE);
            rect(&mut p, 6, 11, 2, 2, WHITE);
        }
        Icon::Run => {
            gear(&mut p, 5, 5, 4);
            gear(&mut p, 10, 11, 4);
        }
        Icon::Logoff => {
            frame(&mut p, 2, 1, 9, 14, LIGHT);
            rect(&mut p, 4, 2, 5, 11, SHADOW);
            rect(&mut p, 7, 8, 1, 1, WHITE);
            rect(&mut p, 8, 7, 7, 3, RED);
            for i in 0..4 {
                rect(&mut p, 7 + i, 5 + i / 2, 1, 7 - i, RED);
            }
        }
        Icon::Shutdown => {
            frame(&mut p, 2, 1, 12, 14, LIGHT);
            disk(&mut p, 8, 8, 5, DARK);
            disk(&mut p, 8, 8, 3, SHADOW);
            rect(&mut p, 7, 2, 2, 6, WHITE);
            rect(&mut p, 7, 3, 1, 4, DARK);
        }
        Icon::Window => window(&mut p, 0, 1, 16, 14),
        Icon::UsbStorage => {
            // Metal plug, blue casing and a green activity light.
            frame(&mut p, 4, 0, 8, 7, LIGHT);
            for x in [6, 9] {
                rect(&mut p, x, 2, 1, 2, DARK);
            }
            frame(&mut p, 3, 5, 10, 10, BLUE);
            rect(&mut p, 4, 7, 2, 6, PALE);
            rect(&mut p, 4, 14, 8, 2, DARK);
            rect(&mut p, 5, 14, 6, 1, BLUE);
            rect(&mut p, 6, 10, 5, 3, DARK);
            rect(&mut p, 7, 11, 3, 1, colorref(127, 255, 97));
        }
        Icon::Ethernet | Icon::EthernetOffline | Icon::WirelessOffline | Icon::Wireless => {
            if matches!(icon, Icon::WirelessOffline | Icon::Wireless) {
                for bar in 0..5 {
                    let h = 3 + bar * 3;
                    rect(&mut p, 1 + bar * 3, 15 - h, 3, h, DARK);
                    rect(&mut p, 2 + bar * 3, 16 - h, 1, h - 2, LIGHT);
                }
            } else {
                frame(&mut p, 0, 1, 14, 11, SHADOW);
                rect(&mut p, 2, 3, 10, 7, BLUE);
                rect(&mut p, 2, 3, 10, 3, PALE);
                rect(&mut p, 5, 12, 4, 2, DARK);
                rect(&mut p, 3, 14, 8, 1, DARK);
            }
            if matches!(icon, Icon::Ethernet) {
                rect(&mut p, 12, 11, 2, 5, DARK);
                frame(&mut p, 9, 7, 7, 6, GOLD);
                rect(&mut p, 11, 8, 3, 2, CREAM);
                rect(&mut p, 11, 11, 3, 1, DARK);
            } else if !matches!(icon, Icon::Wireless) {
                for (width, color) in [(4, WHITE), (2, RED)] {
                    for i in 0..6 {
                        for x in [9 + i, 14 - i] {
                            rect(
                                &mut p,
                                x + 1 - width / 2,
                                9 + i + 1 - width / 2,
                                width,
                                width,
                                color,
                            );
                        }
                    }
                }
            }
        }
        Icon::Refresh => {
            for i in 0..2 {
                let x = if i == 0 { 0 } else { 15 };
                let d = if i == 0 { 1 } else { -1 };
                let color = if i == 0 { BLUE } else { colorref(42, 127, 71) };
                for j in 0..4 {
                    rect(
                        &mut p,
                        x + d * (9 + j),
                        x + d * 4 - 3 + j,
                        1,
                        7 - 2 * j,
                        color,
                    );
                }
                rect(&mut p, 4, x + d * 4 - i, 5, 2, color);
                rect(&mut p, x + d * 3 - i, x + d * 6 - i, 2, 2, color);
            }
        }
        Icon::Desktop => {
            frame(&mut p, 0, 1, 16, 12, BLUE);
            rect(&mut p, 2, 3, 12, 8, PALE);
            rect(&mut p, 3, 4, 7, 5, BLUE);
            rect(&mut p, 6, 13, 4, 2, DARK);
            rect(&mut p, 3, 15, 10, 1, SHADOW);
        }
    }
    p
}
/// Render an icon into the caller's exact top-down 32bpp DIB. The opaque
/// background is supplied by the control; disabled icons use a muted palette.
pub fn render(icon: Icon, size: usize, background: u32, enabled: bool, output: &mut [u32]) -> bool {
    if !(1..=32).contains(&size) || output.len() != size * size {
        return false;
    }
    let p = artwork(icon);
    for y in 0..size {
        for x in 0..size {
            let c = p[y * 16 / size * 16 + x * 16 / size];
            output[y * size + x] = dib_pixel(if c == TRANSPARENT {
                background
            } else if enabled {
                c
            } else {
                blend(background, c, 115)
            });
        }
    }
    true
}
