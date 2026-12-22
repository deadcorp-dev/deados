//! Original 16-pixel artwork shared between program windows and Explorer.
//! Colors are in top-down DIB order. Unmapped glyphs are transparent.
pub struct Art {
    pub rows: [&'static str; 16],
    pub palette: &'static [(u8, u32)],
}

impl Art {
    pub fn pixels(&self, background: u32) -> [u32; 256] {
        let mut pixels = [background; 256];
        for (row, line) in pixels.chunks_exact_mut(16).zip(self.rows) {
            for (dst, key) in row.iter_mut().zip(line.bytes()) {
                if let Some((_, color)) = self.palette.iter().find(|(k, _)| *k == key) {
                    *dst = *color;
                }
            }
        }
        pixels
    }
}

pub static NOTEPAD: Art = Art {
    rows: [
        "................",
        "..dddddddddd....",
        "..dwwwwwwwbd....",
        "..dwwwwwwwbd....",
        "..dwwwwwwwbd....",
        "..dwwbbbwwbd....",
        "..dwwwwwwgbd....",
        "..dwwbbbggbd....",
        "..dwwwwggydd....",
        "..dwbggyydd.....",
        "..dwggyywbd.....",
        "..dggyywwbd.....",
        "..dgyywwwbd.....",
        "..dywwwwwbd.....",
        "..dddddddddd....",
        "................",
    ],
    palette: &[
        (b'd', 0x536170),
        (b'w', 0xfff9df),
        (b'b', 0xa8b1cc),
        (b'g', 0x8c5a17),
        (b'y', 0xe4ac47),
    ],
};

pub static CALCULATOR: Art = Art {
    rows: [
        "................",
        "..ddddddddddd...",
        "..dllllllllld...",
        "..dlbbbbbbbld...",
        "..dlbbbbbbbld...",
        "..dllllllllld...",
        "..dssdssdssd....",
        "..dssdssdssd....",
        "..dllllllllld...",
        "..dssdssdssd....",
        "..dssdssdssd....",
        "..dllllllllld...",
        "..dssdssdssd....",
        "..dssdssdssd....",
        "..ddddddddddd...",
        "................",
    ],
    palette: &[
        (b'd', 0x33333b),
        (b'l', 0xb9c3ce),
        (b'b', 0x53704a),
        (b's', 0x6d7992),
    ],
};

pub static MINEFIELD: Art = Art {
    rows: [
        "................",
        ".....ddd........",
        ".....dyd........",
        "......d.........",
        ".....ddd........",
        "....ddddd.......",
        "...dddhddd......",
        "..dddhhhddd.....",
        ".dddhhhddddd....",
        "..ddddddddd.....",
        "...ddddddd......",
        "....ddddd.......",
        ".....ddd........",
        "................",
        "................",
        "................",
    ],
    palette: &[(b'd', 0x30343a), (b'h', 0x9ba4ac), (b'y', 0xf0c25b)],
};

const COLORS: &[(u8, u32)] = &[
    (b'k', 0x22242b),
    (b'd', 0x505664),
    (b'g', 0x949cab),
    (b's', 0xc6cad1),
    (b'w', 0xffffff),
    (b'b', 0x39578b),
    (b'c', 0x71a1d9),
    (b'p', 0xb7d7fa),
    (b'l', 0x43532e),
    (b'e', 0x75875b),
    (b'v', 0x4adb58),
    (b'y', 0xf3c449),
    (b'o', 0xaf6b25),
    (b'r', 0xa4262c),
    (b't', 0xe55642),
    (b'u', 0x243419),
];

pub static CONSOLE: Art = Art {
    rows: [
        "................",
        ".kkkkkkkkkkkkkk.",
        ".kwwwwwwwwwwwsk.",
        ".kgddddddddddgk.",
        ".kdllllllllllgk.",
        ".kdlwwlllllllgk.",
        ".kdllwwllllllgk.",
        ".kduuuwwuuuuugk.",
        ".kduuwwuuuuuugk.",
        ".kduwwuuuuuuggk.",
        ".kduuuuuwwwwdgk.",
        ".kdkkkkkkkkkkgk.",
        ".kssssssssssssk.",
        ".kkkkkkkkkkkkkk.",
        "................",
        "................",
    ],
    palette: COLORS,
};

pub static FOLDER: Art = Art {
    rows: [
        "................",
        "................",
        ".bbbbbbb........",
        ".bwppppbb.......",
        ".bwcccccbbbbbbb.",
        ".bbbbbbbbbbbbbbb",
        ".bwpppppppppppcb",
        ".bwcccccccccccpb",
        ".bwcccccccccccpb",
        ".bwcccccccccccpb",
        ".bwcccccccccccpb",
        ".bwcccccccccccpb",
        ".bpppppppppppppb",
        ".bbbbbbbbbbbbbbb",
        "................",
        "................",
    ],
    palette: COLORS,
};

pub static TASKS: Art = Art {
    rows: [
        "................",
        ".dddddddddddddd.",
        ".dwwwwwwwwwwwsd.",
        ".dwkkkkkkkkkksd.",
        ".dwkukukukukksd.",
        ".dwkukukvkkkksd.",
        ".dwkukukvkvkksd.",
        ".dwkvkkkvkvkksd.",
        ".dwkvkvkvkvkksd.",
        ".dwkkkkkkkkkksd.",
        ".dsssssssssssgd.",
        ".dddddddddddddd.",
        ".....dwwgd......",
        "...ddssssgdd....",
        "...ddddddddd....",
        "................",
    ],
    palette: COLORS,
};

pub static DEVICES: Art = Art {
    rows: [
        "................",
        ".ddddddddddd....",
        ".dwsssssssgd....",
        ".dskkkkkkksd....",
        ".dskpccccbsd....",
        ".dskpcccbbsd....",
        ".dskpccbddbdd...",
        ".dskppbdwwccd...",
        ".dskkkdwppcccd..",
        ".dssssdppcccbd..",
        ".ddddddpcccbbd..",
        "....dsgdccbbdk..",
        "..ddddsbddddkkk.",
        "..ddddddd...kkkd",
        ".............kkd",
        "..............d.",
    ],
    palette: COLORS,
};

pub static GEARS: Art = Art {
    rows: [
        "................",
        "......rrr.......",
        "..rr..rtr..rr...",
        "..rttrtttrttr...",
        "...rtttttttr....",
        "..rtttrrrtttr...",
        ".rrttr...rtttbr.",
        ".rttr....rttbcb.",
        ".rrttr...rbbccbb",
        "..rtttrrrbccpccb",
        "...rtttrbccbbccb",
        "..rttrtbbcb..bcb",
        "..rr..rrbccbbccb",
        ".......bbccpccbb",
        ".........bbccbb.",
        "...........bb...",
    ],
    palette: COLORS,
};

pub static ABOUT: Art = Art {
    rows: [
        "................",
        "..rrrrrr........",
        "..rtttttr.......",
        "...rtttttr......",
        "....rtttttr.....",
        ".....rtttttr....",
        "......rtttttr...",
        ".......rtttttr..",
        ".......rtttttr..",
        "......rtttttr...",
        ".....rtttttr....",
        "....rtttttr.....",
        "...rtttttr......",
        "..rtttttr.......",
        "..rrrrrr........",
        "................",
    ],
    palette: COLORS,
};

pub static CONTROL_PANEL: Art = Art {
    rows: [
        "................",
        ".dddddddddddddd.",
        ".dbbbbbbbbbbbbd.",
        ".dccccccccccccd.",
        ".dwwwwwwwwwwwwd.",
        ".dwwwbbbwwwwwwd.",
        ".dwddbpbdddddwd.",
        ".dwwwbbbwwwwwwd.",
        ".dwwwwwwwbbbwwd.",
        ".dwddddddbpbdwd.",
        ".dwwwwwwwbbbwwd.",
        ".dwwbbbwwwwwwwd.",
        ".dwdbpbddddddwd.",
        ".dwwbbbwwwwwwwd.",
        ".dddddddddddddd.",
        "................",
    ],
    palette: COLORS,
};

pub static DISPLAY: Art = Art {
    rows: [
        "................",
        ".dddddddddddddd.",
        ".dwwwwwwwwwwwsd.",
        ".dwkkkkkkkkkksd.",
        ".dwkpccccccbksd.",
        ".dwkpccccbbbksd.",
        ".dwkpccbbbbbksd.",
        ".dwkpbbbbbbbksd.",
        ".dwkppppppppksd.",
        ".dwkkkkkkkkkksd.",
        ".dsssssssssvsgd.",
        ".dddddddddddddd.",
        ".....dwwgd......",
        "...ddssssgdd....",
        "...ddddddddd....",
        "................",
    ],
    palette: COLORS,
};

pub static RUN: Art = Art {
    rows: [
        "................",
        ".dddddddddddddd.",
        ".dbbbbbbbbbbbbd.",
        ".dwwwwwwwwwwwwd.",
        ".dwsssssssssswd.",
        ".dwsssssssssswd.",
        ".dwsssskksssswd.",
        ".dwswsskgksswwd.",
        ".dwsswwkgwksswd.",
        ".dwwwwwkgwwkwwd.",
        ".ddddddkgwwwkdd.",
        ".......kgkkk....",
        ".......kk.kwk...",
        "...........kwk..",
        "............k...",
        "................",
    ],
    palette: COLORS,
};
