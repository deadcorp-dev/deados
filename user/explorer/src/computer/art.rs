//! Original shell pixel art. Coordinates and colors are in top-down DIB order.
use super::*;

pub(super) const COMPUTER: u16 = 200;
pub(super) const DRIVE: u16 = 201;
pub(super) const FOLDER: u16 = 202;
pub(super) const FILE: u16 = 203;
pub(super) const TEXT: u16 = 204;
pub(super) const APP: u16 = 205;
pub(super) const PICTURE: u16 = 206;
pub(super) const MUSIC: u16 = 207;
pub(super) const BIN_ICON: u16 = 208;
pub(super) const PANEL: u16 = 209;
pub(super) const DISPLAY: u16 = 210;
pub(super) const DEVICES: u16 = 211;

const K: u32 = 0x202126;
const G: u32 = 0x797b80;
const S: u32 = 0xc6c7cb;
const W: u32 = 0xffffff;
const BLUE: u32 = 0x164597;
const SKY: u32 = 0x7fbdf7;
const RED: u32 = 0xdb2821;
const GOLD: u32 = 0xe6a638;
const CREAM: u32 = 0xffea9c;

static BIN_SMALL: branding::program::Art = branding::program::Art {
    rows: [
        "                ",
        " kkkkkkkkkkkkkk ",
        " kwwwwwwwwwwwwk ",
        " kggggggggggggk ",
        "  kwggggggggsk  ",
        "  kwggwwwgggsk  ",
        "  kwgwbbbwggsk  ",
        "   kwggbbwggk   ",
        "   kwgbgbggsk   ",
        "   kwgbbbwgsk   ",
        "   kwggwwggsk   ",
        "    kwggggsk    ",
        "    kwggggsk    ",
        "    kssssssk    ",
        "     kkkkkk     ",
        "                ",
    ],
    palette: &[(b'k', K), (b'w', W), (b'g', S), (b'b', 0x15862e), (b's', G)],
};
static PC_SMALL: branding::program::Art = branding::program::Art {
    rows: [
        "  kkkkkkkkkkk   ",
        "  kwwwwwwwwgk   ",
        "  kwkkkkkkkgk   ",
        "  kwkbbbbskgk   ",
        "  kwkbbbsskgk   ",
        "  kwkbbssskgk   ",
        "  kwkbsssskgk   ",
        "  kwkkkkkkkgk   ",
        "  kwwwwwwgggk   ",
        "  kkkkkkkkkkk   ",
        "    kwwwwgk     ",
        " kkkkkkkkkkkkkk ",
        " kwwwwwwwwwwwgk ",
        " kwgkkkkggggbgk ",
        " kggggggggggggk ",
        " kkkkkkkkkkkkkk ",
    ],
    palette: &[(b'k', K), (b'w', W), (b'g', S), (b'b', BLUE), (b's', SKY)],
};
static DISK_SMALL: branding::program::Art = branding::program::Art {
    rows: [
        "................",
        "................",
        "................",
        "...kkkkkkkkkk...",
        "...kwwwwwwwwk...",
        "..kwggggggggwk..",
        "..kwggggggggwk..",
        ".kwggggggggggwk.",
        ".kwwwwwwwwwwwwk.",
        "kkkkkkkkkkkkkkkk",
        "kwwwwwwwwwwwwwsk",
        "kgskkkkkkkggbbsk",
        "kgggggggggggggsk",
        "kssssssssssssssk",
        "kkkkkkkkkkkkkkkk",
        "................",
    ],
    palette: &[(b'k', K), (b'w', W), (b'g', S), (b'b', 0x15862e), (b's', G)],
};

const SMALL: [(u16, &branding::program::Art); 5] = [
    (COMPUTER, &PC_SMALL),
    (DRIVE, &DISK_SMALL),
    (FOLDER, &branding::program::FOLDER),
    (BIN_ICON, &BIN_SMALL),
    (PANEL, &branding::program::CONTROL_PANEL),
];

pub(super) fn small_index(kind: u16) -> i32 {
    SMALL.iter().position(|(id, _)| *id == kind).unwrap_or(0) as i32
}

pub(super) fn caption(w: Handle, kind: u16) {
    let icon = SMALL[small_index(kind) as usize].1;
    gui::caption_icon(w, &icon.rows, icon.palette);
}

pub(super) fn small(dc: Handle, kind: u16, x: i32, y: i32) {
    let icon = SMALL[small_index(kind) as usize].1;
    let face = branding::dib_pixel(unsafe { GetSysColor(15) });
    crate::desktop::blit(dc, x, y, 16, 16, &icon.pixels(face));
}

pub(super) fn tree_images() -> Handle {
    unsafe {
        let width = 16 * SMALL.len();
        let info = BitmapInfoHeader::top_down_32(width as i32, 16);
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            return null_mut();
        }
        if bits.is_null() {
            DeleteObject(bitmap);
            return null_mut();
        }
        // The 32-bit top-down strip has exactly width pixels per scanline.
        let strip = core::slice::from_raw_parts_mut(bits.cast::<u32>(), width * 16);
        for (i, (_, icon)) in SMALL.iter().enumerate() {
            let pixels = icon.pixels(0xff00ff);
            for (dest, src) in strip.chunks_exact_mut(width).zip(pixels.chunks_exact(16)) {
                dest[i * 16..][..16].copy_from_slice(src);
            }
        }
        let list = ImageList_Create(16, 16, 0x21, SMALL.len() as i32, 1);
        let copied = !list.is_null() && ImageList_AddMasked(list, bitmap, 0xff00ff) == 0;
        DeleteObject(bitmap);
        if !list.is_null() && !copied {
            ImageList_Destroy(list);
            return null_mut();
        }
        list
    }
}

struct Art([u32; 1024]);
impl Art {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for j in y.max(0)..(y + h).min(32) {
            for i in x.max(0)..(x + w).min(32) {
                self.0[(j * 32 + i) as usize] = c;
            }
        }
    }
    fn box3(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.rect(x, y, w, h, K);
        self.rect(x + 1, y + 1, w - 2, h - 2, W);
        self.rect(x + 2, y + 2, w - 3, h - 3, G);
        self.rect(x + 2, y + 2, w - 4, h - 4, c);
    }
    fn paper(&mut self, x: i32, y: i32, w: i32, h: i32, lines: bool) {
        self.rect(x, y, w, h, K);
        self.rect(x + 1, y + 1, w - 2, h - 2, W);
        self.rect(x + 2, y + h - 2, w - 3, 1, S);
        for i in 0..5 {
            self.rect(x + w - 5 + i, y + i, 5 - i, 1, K);
            if i > 0 {
                self.rect(x + w - 5, y + i, i, 1, S);
            }
            self.rect(x + w - 4 + i, y + i, 4 - i, 1, 0x1000000);
        }
        self.rect(x + w - 6, y + 5, 6, 1, K);
        self.rect(x + w - 6, y, 1, 6, K);
        if lines {
            for j in (7..h - 3).step_by(3) {
                self.rect(x + 3, y + j, w - 6 - (j % 2) * 2, 1, BLUE);
            }
        }
    }
    fn folder(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.rect(x + 2, y, w / 3, 2, 0x885508);
        self.rect(x + 1, y + 1, w / 3 + 2, 3, 0x986500);
        self.rect(x + 2, y + 1, w / 3, 3, 0xffffb1);
        self.rect(x, y + 3, w, h - 3, 0x754716);
        self.rect(x + 1, y + 4, w - 2, h - 5, GOLD);
        self.rect(x + 1, y + 4, w - 2, 1, 0xfffcbb);
        self.rect(x + 1, y + 6, w - 2, 1, 0xa5660c);
        self.rect(x + 1, y + 7, w - 2, h - 8, 0xffdc74);
        self.rect(x + 1, y + 7, w - 2, 1, W);
        self.rect(x + 1, y + 8, 1, h - 9, 0xffffc0);
        self.rect(x + 2, y + 8, w - 5, h - 10, CREAM);
        self.rect(x + 2, y + h - 2, w - 3, 1, GOLD);
    }
    fn disk(&mut self) {
        for i in 0..12 {
            let x = 6 - i / 2;
            self.rect(x, 7 + i, 32 - 2 * x, 1, K);
            if i > 0 {
                self.rect(
                    x + 1,
                    7 + i,
                    30 - 2 * x,
                    1,
                    if i == 1 { W } else { 0xd7d8d8 },
                );
            }
        }
        self.rect(10, 10, 12, 6, G);
        self.rect(10, 10, 11, 5, W);
        self.rect(11, 11, 9, 1, BLUE);
        self.rect(11, 13, 5, 1, S);
        self.box3(1, 18, 30, 10, S);
        self.rect(4, 21, 19, 3, G);
        self.rect(5, 22, 17, 1, K);
        self.rect(25, 21, 3, 3, K);
        self.rect(25, 21, 2, 2, 0x39e54a);
        self.rect(4, 28, 5, 1, K);
        self.rect(23, 28, 5, 1, K);
    }
    fn monitor(&mut self) {
        self.box3(10, 23, 12, 5, S);
        self.box3(6, 27, 20, 4, S);
        self.box3(1, 2, 30, 23, S);
        self.rect(4, 5, 24, 16, G);
        self.rect(5, 6, 23, 15, K);
        self.rect(6, 7, 21, 13, BLUE);
        self.rect(24, 22, 3, 1, 0x187830);
    }

    fn arrow(&mut self, kind: u16) {
        let (dark, light, base) = if kind == UP {
            (0x163376, 0x96ddff, 0x397ddd)
        } else {
            (0x095326, 0xaff47e, 0x42aa3c)
        };
        for i in 0i32..20 {
            let h = if i < 10 { i } else { 3 };
            for j in -h..=h {
                let c = if j.abs() == h || i == 19 || (i == 9 && j.abs() > 3) {
                    dark
                } else if j == -h + 1 {
                    light
                } else {
                    base
                };
                let (x, y) = match kind {
                    UP => (11 + j, 2 + i),
                    BACK => (2 + i, 11 + j),
                    _ => (21 - i, 11 + j),
                };
                self.rect(x, y, 1, 1, c);
            }
        }
    }
    fn draw(&mut self, kind: u16) {
        match kind {
            DRIVE => self.disk(),
            PANEL => {
                self.box3(1, 3, 30, 26, S);
                self.rect(3, 5, 26, 4, BLUE);
                self.rect(24, 6, 4, 2, W);
                for (i, x) in [9, 20, 13].into_iter().enumerate() {
                    let y = 12 + i as i32 * 6;
                    self.rect(5, y, 22, 2, G);
                    self.rect(5, y + 1, 22, 1, W);
                    self.box3(x, y - 2, 5, 6, SKY);
                }
            }
            DISPLAY => {
                self.monitor();
                for (i, c) in [W, 0xffe445, 0x54e2de, 0x55c854, 0xd252b7, RED, BLUE]
                    .into_iter()
                    .enumerate()
                {
                    self.rect(6 + 3 * i as i32, 7, 3, 10, c);
                }
                self.rect(6, 17, 21, 3, K);
                self.rect(6, 17, 7, 3, BLUE);
                self.rect(13, 17, 7, 3, W);
            }
            DEVICES => {
                self.monitor();
                self.rect(7, 8, 18, 10, SKY);
                self.rect(7, 8, 18, 2, W);
                for i in 0..8 {
                    self.rect(21 + i, 21 + i, 4, 4, K);
                    self.rect(22 + i, 21 + i, 2, 2, G);
                }
                for y in -7..=7 {
                    for x in -7..=7 {
                        let c = match x * x + y * y {
                            0..=23 => 0xc3e6ff,
                            24..=33 => BLUE,
                            34..=42 => S,
                            43..=53 => K,
                            _ => continue,
                        };
                        self.rect(18 + x, 18 + y, 1, 1, c);
                    }
                }
                self.rect(15, 16, 2, 3, W);
                self.rect(16, 15, 3, 1, W);
            }
            FOLDER => self.folder(2, 5, 28, 22),
            APP => {
                self.box3(2, 4, 28, 24, S);
                self.rect(4, 6, 24, 4, BLUE);
                self.rect(24, 7, 3, 2, W);
                self.rect(5, 12, 22, 13, W);
                self.rect(7, 14, 6, 8, SKY);
                for i in 0..3 {
                    self.rect(15, 14 + i * 3, 9, 1, G);
                }
            }
            FILE | TEXT | MUSIC | PICTURE => {
                self.paper(5, 2, 22, 28, kind == TEXT);
                if kind == PICTURE {
                    self.rect(7, 10, 18, 16, SKY);
                    self.rect(19, 12, 4, 4, 0xfff567);
                    for i in 0..9 {
                        self.rect(7, 17 + i, 5 + i, 1, 0x267d49);
                        self.rect(25 - i, 17 + i, i, 1, 0x54982a);
                    }
                } else if kind == MUSIC {
                    self.rect(13, 11, 2, 12, BLUE);
                    self.rect(20, 9, 2, 12, BLUE);
                    self.rect(9, 21, 6, 4, BLUE);
                    self.rect(16, 19, 6, 4, BLUE);
                    for i in 0..8 {
                        self.rect(13 + i, 11 - i / 3, 1, 3, BLUE);
                    }
                }
            }
            BACK | FORWARD | UP => self.arrow(kind),
            FOLDERS => {
                self.folder(2, 2, 15, 13);
                self.folder(6, 8, 16, 13);
                self.rect(2, 16, 1, 3, G);
                self.rect(2, 18, 3, 1, G);
            }
            FIND => {
                for i in 0..10 {
                    self.rect(11 + i, 12 + i, 4, 2, K);
                    self.rect(11 + i, 12 + i, 2, 1, G);
                }
                for y in -7i32..=7 {
                    for x in -7i32..=7 {
                        let c = match x * x + y * y {
                            0..=26 if x + y < -3 => W,
                            0..=26 => 0xb9e8ff,
                            27..=38 => BLUE,
                            39..=48 => S,
                            49..=55 => K,
                            _ => continue,
                        };
                        self.rect(9 + x, 9 + y, 1, 1, c);
                    }
                }
            }
            RESTORE => {
                self.arrow(BACK);
                self.folder(10, 12, 13, 10);
            }
            EMPTY => {
                for i in 0..15 {
                    let inset = i / 5;
                    self.rect(4 + inset, 6 + i, 16 - 2 * inset, 1, K);
                    self.rect(5 + inset, 6 + i, 14 - 2 * inset, 1, S);
                    for x in [9, 12, 15] {
                        self.rect(x, 6 + i, 1, 1, G);
                    }
                }
                self.rect(7, 21, 10, 1, K);
                self.box3(2, 4, 20, 4, S);
                self.box3(9, 2, 6, 3, S);
            }
            NEW => {
                self.folder(1, 5, 21, 17);
                for i in -5..=5 {
                    for (x, y) in [
                        (i, 0),
                        (0, i),
                        (i * 2 / 3, i * 2 / 3),
                        (-i * 2 / 3, i * 2 / 3),
                    ] {
                        self.rect(17 + x, 6 + y, 1, 1, 0xc45c00);
                    }
                }
                self.rect(16, 5, 3, 3, 0xfff833);
            }
            CUT => {
                for i in 0..14 {
                    self.rect(4 + i, 3 + i, 2, 1, G);
                    self.rect(17 - i, 3 + i, 2, 1, K);
                }
                for x in [3, 14] {
                    self.rect(x, 15, 7, 6, BLUE);
                    self.rect(x + 2, 16, 3, 4, 0x1000000);
                }
            }
            COPY => {
                self.paper(2, 2, 13, 16, true);
                self.paper(10, 7, 12, 16, true);
            }
            PASTE => {
                self.box3(3, 3, 15, 18, GOLD);
                self.box3(6, 1, 9, 5, S);
                self.paper(10, 8, 12, 15, true);
            }
            DELETE => {
                for i in 0..16 {
                    for x in [3 + i, 18 - i] {
                        self.rect(x - 1, 4 + i, 4, 2, 0x801311);
                    }
                }
                for i in 0..16 {
                    for x in [3 + i, 18 - i] {
                        self.rect(x, 4 + i, 2, 1, RED);
                    }
                }
            }
            ICONS => {
                self.box3(1, 4, 22, 17, W);
                for x in [4, 13] {
                    for y in [6, 13] {
                        self.rect(x, y, 6, 4, 0xab6904);
                        self.rect(x + 1, y + 1, 4, 2, GOLD);
                        self.rect(x, y + 5, 6, 1, BLUE);
                    }
                }
            }
            DETAILS => {
                self.box3(1, 4, 22, 17, W);
                self.rect(3, 6, 18, 2, BLUE);
                for i in 0..3 {
                    self.rect(4, 9 + i * 3, 3, 2, GOLD);
                    self.rect(9, 9 + i * 3, 10, 1, BLUE);
                }
            }
            REFRESH => {
                self.paper(4, 2, 16, 20, false);
                for (i, c) in [(0, 0x238b39), (1, BLUE)] {
                    self.rect(2, 9 + i * 6, 20, 2, c);
                    for j in 0..5 {
                        self.rect(
                            if i == 0 { 16 + j } else { 7 - j },
                            6 + i * 6 + j,
                            1,
                            8 - 2 * j,
                            c,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn icon(dc: Handle, kind: u16, x: i32, y: i32, dim: bool, selected: bool) {
    draw(dc, kind, x, y, dim, selected, 5);
}

pub(super) fn tool(dc: Handle, kind: u16, x: i32, y: i32, dim: bool, down: bool) {
    draw(dc, kind, x, y, dim, false, if down { 22 } else { 4 });
}

pub(super) fn dialog_icon(dc: Handle, kind: u16, x: i32, y: i32) {
    draw(dc, kind, x, y, false, false, 15);
}

fn draw(dc: Handle, kind: u16, x: i32, y: i32, dim: bool, selected: bool, background: i32) {
    let n = if kind >= COMPUTER { 32 } else { 24 };
    let mut art = Art([0x1000000; 1024]);
    if matches!(kind, COMPUTER | BIN_ICON) {
        use branding::desktop::Icon;
        let icon = if kind == COMPUTER {
            Icon::Computer
        } else {
            Icon::RecycleBin
        };
        branding::desktop::render(icon, 0xff00ff, &mut art.0);
    } else {
        art.draw(kind);
    }
    let bg = branding::dib_pixel(unsafe { GetSysColor(background) });
    let sel = branding::dib_pixel(unsafe { GetSysColor(13) });
    for j in 0..n {
        for i in 0..n {
            let c = art.0[j * 32 + i];
            art.0[j * n + i] = if c == 0x1000000 || c == 0xff00ff {
                bg
            } else if dim {
                if n == 32 {
                    if (i + j) % 2 == 0 { c } else { bg }
                } else {
                    let lightness = ((c & 255) + ((c >> 8) & 255) + ((c >> 16) & 255)) / 3;
                    (114 + lightness / 2) * 0x010101
                }
            } else if selected && (i + j) % 2 == 0 {
                sel
            } else {
                c
            };
        }
    }
    crate::desktop::blit(dc, x, y, n as u32, n as u32, &art.0);
}
