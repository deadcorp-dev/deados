//! Original 32-pixel desktop artwork for the classic DeadOS shell.
use crate::{colorref, dib_pixel};

#[derive(Clone, Copy)]
pub enum Icon {
    Computer,
    Documents,
    Network,
    RecycleBin,
    CommandPrompt,
    Install,
}
const DARK: u32 = colorref(58, 57, 55);
const SHADOW: u32 = colorref(116, 117, 119);
const SILVER: u32 = colorref(194, 194, 188);
const FACE: u32 = colorref(222, 219, 206);
const LIGHT: u32 = colorref(248, 246, 234);
const BLUE: u32 = colorref(43, 91, 149);
const CYAN: u32 = colorref(148, 193, 227);
const GREEN: u32 = colorref(43, 143, 65);

struct Canvas([u32; 32 * 32]);
impl Canvas {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in y.max(0)..(y + h).min(32) {
            for xx in x.max(0)..(x + w).min(32) {
                self.0[yy as usize * 32 + xx as usize] = dib_pixel(c);
            }
        }
    }
    fn bevel(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.rect(x, y, w, h, DARK);
        self.rect(x + 1, y + 1, w - 2, h - 2, FACE);
        self.rect(x + 1, y + 1, w - 2, 1, LIGHT);
        self.rect(x + 1, y + 2, 1, h - 3, LIGHT);
        self.rect(x + w - 2, y + 2, 1, h - 3, SHADOW);
        self.rect(x + 2, y + h - 2, w - 3, 1, SHADOW);
    }
    fn monitor(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.bevel(x, y, w, h);
        self.rect(x + 3, y + 3, w - 6, h - 7, DARK);
        self.rect(x + 4, y + 4, w - 8, h - 9, BLUE);
        self.rect(x + 4, y + 4, w - 8, 2, CYAN);
        self.rect(x + 4, y + 6, 2, h - 11, CYAN);
        self.rect(x + w - 6, y + h - 3, 2, 1, GREEN);
        self.rect(x + w / 2 - 2, y + h, 4, 3, DARK);
        self.bevel(x + w / 2 - 5, y + h + 3, 10, 3);
    }
}

pub fn render(icon: Icon, background: u32, out: &mut [u32; 32 * 32]) {
    let mut c = Canvas([dib_pixel(background); 32 * 32]);
    match icon {
        Icon::Documents => {
            let gold = colorref(211, 146, 40);
            let paper = colorref(255, 232, 150);
            c.rect(2, 4, 11, 6, DARK);
            c.rect(3, 5, 9, 4, paper);
            c.rect(2, 7, 27, 21, DARK);
            c.rect(3, 8, 25, 19, gold);
            c.rect(7, 2, 17, 21, DARK);
            c.rect(8, 3, 15, 19, LIGHT);
            for y in [5, 8, 11] {
                c.rect(10, y, 11, 1, BLUE);
            }
            c.rect(1, 13, 30, 16, DARK);
            c.rect(2, 14, 28, 14, gold);
            c.rect(2, 14, 27, 13, paper);
            c.rect(2, 14, 27, 1, LIGHT);
            c.rect(11, 18, 10, 4, gold);
            c.rect(12, 19, 8, 2, LIGHT);
        }
        Icon::Computer => {
            // Tower with two drives, monitor and a shallow keyboard.
            c.bevel(23, 4, 8, 23);
            c.rect(25, 7, 4, 2, SHADOW);
            c.rect(25, 11, 4, 2, DARK);
            c.rect(25, 23, 2, 2, GREEN);
            c.monitor(1, 2, 23, 19);
            c.bevel(2, 28, 23, 4);
            for x in (4..24).step_by(3) {
                c.rect(x, 29, 2, 1, SHADOW);
            }
        }
        Icon::Network => {
            // Two workstations connected by a visible cable.
            c.monitor(1, 2, 19, 16);
            c.rect(9, 24, 2, 7, DARK);
            c.rect(11, 29, 15, 2, DARK);
            c.rect(11, 29, 14, 1, SILVER);
            c.monitor(13, 9, 19, 16);
        }
        Icon::RecycleBin => {
            // Classic tapered wastebasket with rim, ribs and a green mark.
            for y in 7..29 {
                let inset = (y - 7) / 7;
                let x = 4 + inset;
                let width = 24 - 2 * inset;
                c.rect(x, y, width, 1, DARK);
                c.rect(x + 1, y, width - 2, 1, SILVER);
                c.rect(x + 2, y, 2, 1, LIGHT);
                c.rect(x + width - 3, y, 1, 1, SHADOW);
            }
            c.bevel(3, 3, 26, 6);
            c.rect(8, 5, 16, 2, SHADOW);
            c.rect(9, 29, 14, 1, DARK);
            for x in [10, 21] {
                c.rect(x, 11, 1, 15, SHADOW);
                c.rect(x + 1, 11, 1, 15, LIGHT);
            }
            c.rect(14, 14, 5, 2, GREEN);
            c.rect(17, 16, 2, 6, GREEN);
            c.rect(13, 20, 4, 2, GREEN);
            c.rect(13, 17, 2, 3, GREEN);
            c.rect(12, 16, 4, 2, GREEN);
        }
        Icon::Install => {
            for y in 0..9 {
                let x = 6 - y / 2;
                c.rect(x, 12 + y, 32 - 2 * x, 1, DARK);
                c.rect(x + 1, 13 + y, 30 - 2 * x, 1, SILVER);
            }
            c.bevel(2, 21, 28, 9);
            c.rect(6, 24, 13, 2, DARK);
            c.rect(23, 24, 4, 3, SHADOW);
            c.rect(23, 24, 3, 2, GREEN);
            c.rect(11, 1, 10, 11, DARK);
            c.rect(12, 2, 8, 10, GREEN);
            c.rect(12, 2, 2, 10, colorref(142, 236, 119));
            for i in 0..10 {
                c.rect(6+i, 10+i, 20-2*i, 1, DARK);
                if i < 8 {
                    c.rect(8+i, 11+i, 16-2*i, 1, GREEN);
                }
            }
            c.rect(12, 10, 8, 2, GREEN);
            for i in 0..7 {
                c.rect(9+i, 11+i, 2, 1, colorref(142, 236, 119));
            }
        }
        Icon::CommandPrompt => {
            c.bevel(1, 3, 30, 25);
            c.rect(4, 6, 24, 18, DARK);
            c.rect(5, 7, 22, 16, colorref(18, 34, 24));
            for i in 0..5 {
                c.rect(8 + i, 10 + i, 2, 2, LIGHT);
                c.rect(12 - i, 15 + i, 2, 2, LIGHT);
            }
            c.rect(15, 19, 8, 2, LIGHT);
            c.rect(9, 28, 14, 2, SHADOW);
        }
    }
    *out = c.0;
}
