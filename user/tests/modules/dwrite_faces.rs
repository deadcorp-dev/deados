//! Open fonts through IDWriteFontFaceReference and use the IDWriteFontFace1
//! to IDWriteFontFace3 methods and later glyph run analyses that text
//! renderers select when a factory supports IDWriteFactory3.
//! The fonts are embedded and served by the probe's own loader, so expected
//! values do not depend on installed fonts. Some copies have one changed table
//! field. The exit status has one bit per failed group of checks.
#![no_std]
#![no_main]
use core::ptr::null;
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use win32::ExitProcess;

type H = usize;
#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[cfg_attr(
    target_arch = "x86",
    link(name = "dwrite", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "dwrite", kind = "raw-dylib"))]
unsafe extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const Guid, out: *mut H) -> i32;
}
// Vtable slots and signatures from dwrite.h through dwrite_3.h.
macro_rules! com {
    ($obj:expr, $slot:expr, $ret:ty $(, $ty:ty => $arg:expr)* $(,)?) => {{
        let this: H = $obj;
        let table = *(this as *const *const usize);
        let f: unsafe extern "system" fn(H, $($ty),*) -> $ret =
            core::mem::transmute(*table.add($slot));
        f(this, $($arg),*)
    }};
}

type Guid = [u32; 4];
const fn guid(a: u32, b: u16, c: u16, d: u64) -> Guid {
    let d = d.to_be_bytes();
    [
        a,
        b as u32 | (c as u32) << 16,
        u32::from_le_bytes([d[0], d[1], d[2], d[3]]),
        u32::from_le_bytes([d[4], d[5], d[6], d[7]]),
    ]
}
const UNKNOWN: Guid = guid(0, 0, 0, 0xc000_0000_0000_0046);
const FACTORY3: Guid = guid(0x9a1b41c3, 0xd3bb, 0x466a, 0x87fc_fe67_556a_3b65);
const FILE_LOADER: Guid = guid(0x727cad4e, 0xd6af, 0x4c9e, 0x8a08_d695_b11c_aa49);
const FILE_STREAM: Guid = guid(0x6d4865fe, 0x0ab8, 0x4d91, 0x8f62_5dd6_be34_a3e0);
const FACES: [Guid; 4] = [
    guid(0x5f49804d, 0x7024, 0x4d43, 0xbfa9_d259_84f5_3849),
    guid(0xa71efdb4, 0x9fdb, 0x4838, 0xad90_cfc3_be8c_3daf),
    guid(0xd8b768ff, 0x64bc, 0x4e66, 0x982b_ec8e_87f6_93f7),
    guid(0xd37d7598, 0x09be, 0x4222, 0xa236_2081_341c_c1f2),
];
const INVALID: u32 = 0x80070057;
const SHORT: u32 = 0x8007007a;

const SETUP: u32 = 0;
const REFERENCE: u32 = 1;
const REFERENCE_ERRORS: u32 = 2;
const INTERFACES: u32 = 3;
const METRICS: u32 = 4;
const GDI_METRICS: u32 = 5;
const RANGES: u32 = 6;
const ADVANCES: u32 = 7;
const GDI_ADVANCES: u32 = 8;
const KERNING: u32 = 9;
const VERTICAL: u32 = 10;
const COLOR: u32 = 11;
const MODES: u32 = 12;
const NAMES: u32 = 13;
const STYLE: u32 = 14;
const COVERAGE: u32 = 15;
const GRAY: u32 = 16;
const BILEVEL: u32 = 17;
const SUBPIXEL: u32 = 18;
const ANALYSIS_ERRORS: u32 = 19;
const LIFETIME: u32 = 20;
const SYSTEM: u32 = 21;

static FAILED: AtomicU32 = AtomicU32::new(0);
fn check(ok: bool, group: u32) {
    if !ok {
        FAILED.fetch_or(1 << group, SeqCst);
    }
}

const SELAWIK: &[u8] = include_bytes!("../../../fonts/selawik/selawk.ttf");
const LIGHT: &[u8] = include_bytes!("../../../fonts/selawik/selawkl.ttf");
const TAHOMA: &[u8] = include_bytes!("../../../fonts/reactos-tahoma/tahoma.ttf");
// Loader keys. The later ones are Selawik with one changed table.
const REGULAR: u32 = 0;
const LIGHT_FACE: u32 = 1;
const KERNED: u32 = 2;
const TYPOGRAPHIC: u32 = 3;
const FIXED: u32 = 4;
const PANOSE: u32 = 5;
const NO_GASP: u32 = 6;
const STYLED: u32 = 7;
const OBLIQUE: u32 = 8;
const CARET: u32 = 9;
const COPIES: usize = 7;
static mut CHANGED: [[u8; SELAWIK.len()]; COPIES] = [[0; SELAWIK.len()]; COPIES];

fn font(key: u32) -> &'static [u8] {
    match key {
        REGULAR => SELAWIK,
        LIGHT_FACE => LIGHT,
        KERNED => TAHOMA,
        // Changed before the first face is created, then only read.
        key => unsafe { &(&*(&raw const CHANGED))[(key - TYPOGRAPHIC) as usize] },
    }
}
fn record(tag: &[u8; 4]) -> usize {
    (12..)
        .step_by(16)
        .find(|&at| &SELAWIK[at..at + 4] == tag)
        .unwrap()
}
unsafe fn change(key: u32, tag: &[u8; 4], at: usize, bytes: &[u8]) {
    let entry = record(tag) + 8;
    let table = u32::from_be_bytes(SELAWIK[entry..entry + 4].try_into().unwrap()) as usize;
    let copy = unsafe { &mut (&mut *(&raw mut CHANGED))[(key - TYPOGRAPHIC) as usize] };
    copy[table + at..table + at + bytes.len()].copy_from_slice(bytes);
}
unsafe fn prepare() {
    unsafe {
        for copy in &mut *(&raw mut CHANGED) {
            copy.copy_from_slice(SELAWIK);
        }
        change(TYPOGRAPHIC, b"OS/2", 63, &[0xc0]);
        change(FIXED, b"post", 15, &[1]);
        change(PANOSE, b"OS/2", 35, &[9]);
        let gasp = record(b"gasp");
        (&mut *(&raw mut CHANGED))[(NO_GASP - TYPOGRAPHIC) as usize][gasp + 3] = b'q';
        change(STYLED, b"OS/2", 4, &350u16.to_be_bytes());
        change(STYLED, b"OS/2", 6, &3u16.to_be_bytes());
        change(STYLED, b"OS/2", 62, &[0, 1]);
        change(OBLIQUE, b"OS/2", 62, &[2, 1]);
        change(CARET, b"hhea", 18, &[0, 5, 0, 1, 0, 3]);
    }
}

#[repr(transparent)]
struct Table([*const (); 7]);
unsafe impl Sync for Table {}
#[repr(C)]
struct Object {
    table: &'static Table,
    iid: Guid,
    refs: AtomicU32,
    key: u32,
}
static LOADER: Object = Object {
    table: &Table([
        query as _,
        add as _,
        drop_ref as _,
        stream as _,
        null(),
        null(),
        null(),
    ]),
    iid: FILE_LOADER,
    refs: AtomicU32::new(1),
    key: 0,
};
static STREAM: Table = Table([
    query as _,
    add as _,
    drop_ref as _,
    fragment as _,
    end as _,
    size as _,
    time as _,
]);
macro_rules! streams {
    ($($key:expr),+) => {
        [$(Object { table: &STREAM, iid: FILE_STREAM, refs: AtomicU32::new(1), key: $key }),+]
    };
}
static STREAMS: [Object; 10] = streams!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9);
const CHANGED_AT: u64 = 0x01d9_1234_5678_9abc;

unsafe extern "system" fn query(this: &Object, iid: *const Guid, out: *mut H) -> i32 {
    unsafe {
        out.write(0);
        if *iid != UNKNOWN && *iid != this.iid {
            return 0x80004002u32 as i32;
        }
        add(this);
        out.write(core::ptr::from_ref(this) as H)
    }
    0
}
extern "system" fn add(this: &Object) -> u32 {
    this.refs.fetch_add(1, SeqCst) + 1
}
extern "system" fn drop_ref(this: &Object) -> u32 {
    this.refs.fetch_sub(1, SeqCst) - 1
}
unsafe extern "system" fn stream(_: &Object, key: *const u32, n: u32, out: *mut H) -> i32 {
    unsafe {
        out.write(0);
        if n != 4 {
            return INVALID as i32;
        }
        let stream = &STREAMS[key.read_unaligned() as usize];
        add(stream);
        out.write(core::ptr::from_ref(stream) as H)
    }
    0
}
unsafe extern "system" fn fragment(
    this: &Object,
    out: *mut *const u8,
    at: u64,
    n: u64,
    context: *mut H,
) -> i32 {
    unsafe {
        context.write(0);
        let bytes = font(this.key).get(at as usize..(at + n) as usize);
        out.write(bytes.map_or(null(), <[u8]>::as_ptr));
        if bytes.is_some() {
            0
        } else {
            0x80004005u32 as i32
        }
    }
}
extern "system" fn end(_: &Object, _: H) {}
unsafe extern "system" fn size(this: &Object, out: *mut u64) -> i32 {
    unsafe { out.write(font(this.key).len() as u64) }
    0
}
unsafe extern "system" fn time(_: &Object, out: *mut u64) -> i32 {
    unsafe { out.write(CHANGED_AT) }
    0
}

unsafe fn release(object: H) {
    if object != 0 {
        unsafe { com!(object, 2, u32) };
    }
}
unsafe fn file(factory: H, key: u32) -> H {
    let loader = core::ptr::from_ref(&LOADER) as H;
    let mut out = 0;
    let hr = unsafe {
        com!(factory, 8, i32, *const u32 => &key, u32 => 4, H => loader, *mut H => &mut out)
    };
    check(hr == 0 && out != 0, SETUP);
    out
}
unsafe fn refer(factory: H, file: H, index: u32, simulations: u32) -> (u32, H) {
    let mut out = 9;
    let hr = unsafe {
        com!(factory, 33, i32, H => file, u32 => index, u32 => simulations, *mut H => &mut out)
    };
    (hr as u32, out)
}
/// The IDWriteFontFace3 of an embedded font, opened through a reference.
unsafe fn open(factory: H, key: u32) -> Option<H> {
    unsafe {
        let source = file(factory, key);
        let (hr, reference) = refer(factory, source, 0, 0);
        release(source);
        check(hr == 0 && reference != 0, REFERENCE);
        if hr != 0 || reference == 0 {
            return None;
        }
        let mut face = 0;
        let hr = com!(reference, 3, i32, *mut H => &mut face);
        release(reference);
        check(hr == 0 && face != 0, REFERENCE);
        if hr != 0 || face == 0 {
            return None;
        }
        let mut latest = 0;
        for iid in &FACES {
            release(latest);
            latest = 0;
            let hr = com!(face, 0, i32, *const Guid => iid, *mut H => &mut latest);
            check(hr == 0 && latest != 0, INTERFACES);
        }
        release(face);
        (latest != 0).then_some(latest)
    }
}

unsafe fn references(factory: H) {
    unsafe {
        let (first, again, other) = (file(factory, 0), file(factory, 0), file(factory, 1));
        for (source, index, simulations) in [(0, 0, 0), (first, 0, 4)] {
            check(
                refer(factory, source, index, simulations) == (INVALID, 0),
                REFERENCE_ERRORS,
            );
        }
        // The index is only checked against the file when a face is created.
        let (hr, missing) = refer(factory, first, 1, 0);
        check(hr == 0 && missing != 0, REFERENCE_ERRORS);
        if missing != 0 {
            let mut face = 9;
            let hr = com!(missing, 3, i32, *mut H => &mut face);
            check(hr as u32 == 0x88985000 && face == 0, REFERENCE_ERRORS);
        }
        let (_, a) = refer(factory, first, 0, 0);
        if a != 0 {
            let same = |source, index, simulations| {
                let (_, b) = refer(factory, source, index, simulations);
                let same = com!(a, 5, i32, H => b);
                release(b);
                same
            };
            check(same(first, 0, 0) == 1 && same(again, 0, 0) == 1, REFERENCE);
            check(same(other, 0, 0) == 0 && same(first, 1, 0) == 0, REFERENCE);
            check(
                same(first, 0, 1) == 0 && com!(a, 5, i32, H => 0) == 0,
                REFERENCE,
            );
            check(com!(a, 6, u32) == 0 && com!(a, 7, u32) == 0, REFERENCE);
            let mut source = 0;
            check(
                com!(a, 8, i32, *mut H => &mut source) == 0 && source != 0,
                REFERENCE,
            );
            if source != 0 {
                let (mut key, mut n) = (null::<u32>(), 0);
                let hr = com!(source, 3, i32, *mut *const u32 => &mut key, *mut u32 => &mut n);
                check(hr == 0 && n == 4 && key.read_unaligned() == 0, REFERENCE);
                release(source);
            }
            let length = SELAWIK.len() as u64;
            check(
                com!(a, 9, u64) == length && com!(a, 10, u64) == length,
                REFERENCE,
            );
            let mut time = 0;
            let hr = com!(a, 11, i32, *mut u64 => &mut time);
            check(hr == 0 && time == CHANGED_AT, REFERENCE);
            // A local file never needs a download.
            check(com!(a, 12, u32) == 2 && com!(a, 13, i32) == 0, REFERENCE);
            for slot in [14, 15] {
                let items = [36u16, 57];
                let hr = com!(a, slot, i32, *const u16 => items.as_ptr(), u32 => 2);
                check(hr == 0, REFERENCE);
            }
            check(com!(a, 16, i32, u64 => 0, u64 => 4) == 0, REFERENCE);
        }
        for object in [a, missing, first, again, other] {
            release(object)
        }
    }
}

unsafe fn metrics(factory: H, face: H) {
    const BASE: [i16; 24] = [
        2048, 2210, 514, 0, 1434, 1024, -75, 50, 584, 50, -800, 1976, 2402, -617, 0, -153, 1331,
        1228, 0, 716, 1331, 1228, 0, 0,
    ];
    unsafe fn read(face: H) -> ([i16; 10], [i16; 24], [i16; 3]) {
        let (mut old, mut new, mut caret) = ([0x55; 10], [0x55; 24], [0x55; 3]);
        unsafe {
            com!(face, 8, (), *mut i16 => old.as_mut_ptr());
            com!(face, 18, (), *mut i16 => new.as_mut_ptr());
            com!(face, 20, (), *mut i16 => caret.as_mut_ptr());
        }
        (old, new, caret)
    }
    unsafe {
        let (old, new, caret) = read(face);
        check(
            old == BASE[..10] && new == BASE && caret == [1, 0, 0],
            METRICS,
        );
        if let Some(face) = open(factory, TYPOGRAPHIC) {
            let mut expected = BASE;
            expected[1..4].copy_from_slice(&[1491, 431, 269]);
            expected[22] = 1;
            let (old, new, _) = read(face);
            check(old == expected[..10] && new == expected, METRICS);
            release(face);
        }
        if let Some(face) = open(factory, CARET) {
            check(read(face).2 == [5, 1, 3], METRICS);
            release(face);
        }
        let mut glyphs = [[7i32; 7]; 2];
        let hr = com!(face, 10, i32, *const u16 => [36, 57].as_ptr(), u32 => 2,
            *mut [i32; 7] => glyphs.as_mut_ptr(), i32 => 0);
        let expected = [
            [95, 1405, 144, -308, 1922, 409, 1491],
            [188, 1839, 189, 57, 1922, 431, 1491],
        ];
        check(hr == 0 && glyphs == expected, METRICS);

        let twice = [2.0f32, 0.0, 0.0, 2.0, 5.0, 5.0];
        for (em, dpi, transform, expected) in [
            (
                12.0f32,
                1.0f32,
                null(),
                [
                    2048, 2219, 512, 0, 1365, 1024, 0, 0, 512, 0, -853, 2048, 2389, -683, 0, -171,
                    1365, 1195, 0, 683, 1365, 1195, 0, 0,
                ],
            ),
            (
                13.3,
                1.0,
                null(),
                [
                    2048, 2156, 462, 0, 1386, 1078, 0, 0, 616, 0, -770, 2002, 2464, -616, 0, -154,
                    1386, 1232, 0, 770, 1386, 1232, 0, 0,
                ],
            ),
            (
                16.0,
                1.5,
                &twice,
                [
                    2048, 2219, 512, 0, 1451, 1024, -85, 43, 597, 43, -811, 1963, 2389, -597, 0,
                    -171, 1323, 1237, 0, 725, 1323, 1237, 0, 0,
                ],
            ),
        ] {
            let mut m = [0x55i16; 24];
            let hr = com!(face, 19, i32, f32 => em, f32 => dpi, *const [f32; 6] => transform,
                *mut i16 => m.as_mut_ptr());
            check(hr == 0 && m == expected, GDI_METRICS);
        }
        for (em, dpi) in [(0.0f32, 1.0f32), (-5.0, 1.0), (13.3, 0.0)] {
            let mut m = [0x55i16; 24];
            let hr = com!(face, 19, i32, f32 => em, f32 => dpi, H => 0, *mut i16 => m.as_mut_ptr());
            check(hr as u32 == INVALID && m == [0; 24], GDI_METRICS);
        }
    }
}

unsafe fn ranges(factory: H, face: H) {
    unsafe fn read(face: H, capacity: u32, out: &mut [[u32; 2]; 100]) -> (u32, u32) {
        let mut n = 77;
        let hr = unsafe {
            com!(face, 21, i32, u32 => capacity, *mut [u32; 2] => out.as_mut_ptr(), *mut u32 => &mut n)
        };
        (hr as u32, n)
    }
    let mut all = [[7; 2]; 100];
    unsafe {
        check(
            read(face, 0, &mut all) == (SHORT, 40) && all[0] == [7, 7],
            RANGES,
        );
        check(read(face, 39, &mut all) == (SHORT, 40), RANGES);
        check(all[38..40] == [[8364, 8364], [7, 7]], RANGES);
        check(read(face, 41, &mut all) == (0, 40), RANGES);
        check(
            all[..4] == [[13, 13], [32, 126], [161, 169], [171, 185]],
            RANGES,
        );
        check(all[39..42] == [[8482, 8482], [0, 0], [7, 7]], RANGES);
        if let Some(face) = open(factory, KERNED) {
            check(read(face, 100, &mut all) == (0, 89), RANGES);
            release(face);
        }
    }
}

unsafe fn advances(factory: H, face: H) {
    // Glyph 351 is the last one. Later indices measure as the missing glyph.
    const IDS: [u16; 6] = [36, 0, 351, 352, 20000, 57];
    unsafe {
        for (sideways, expected) in [(0, [1405, 1322, 455, 1322, 1322, 1839]), (1, [1922; 6])] {
            let mut out = [7i32; 6];
            let hr = com!(face, 23, i32, u32 => 6, *const u16 => IDS.as_ptr(),
                *mut i32 => out.as_mut_ptr(), i32 => sideways);
            check(hr == 0 && out == expected, ADVANCES);
        }
        let shift = [1.0f32, 0.0, 0.0, 1.0, 5.5, 3.0];
        let shear = [1.0f32, 0.0, 0.3, 1.0, 0.0, 0.0];
        for (em, dpi, transform, sideways, status, expected) in [
            (
                12.0f32,
                1.0f32,
                null(),
                0,
                0,
                [1365, 1365, 512, 1365, 1365, 1877],
            ),
            // GDI rounds the size first. A sheared outline keeps its size.
            (13.3, 1.0, null(), 0, 0, [1418, 1260, 473, 1260, 1260, 1890]),
            (13.3, 1.0, &shift, 0, 0, [1418, 1260, 473, 1260, 1260, 1890]),
            (13.3, 1.0, &shear, 0, 0, [1386, 1386, 462, 1386, 1386, 1848]),
            (13.3, 1.0, null(), 1, 0, [1890; 6]),
            (
                16.0,
                1.25,
                null(),
                0,
                0,
                [1434, 1331, 410, 1331, 1331, 1843],
            ),
            (0.0, 1.0, null(), 0, 0, [0; 6]),
            (0.3, 1.0, null(), 0, 0, [0; 6]),
            (-5.0, 1.0, null(), 0, INVALID, [0; 6]),
            (13.3, 0.0, null(), 0, INVALID, [0; 6]),
        ] {
            let mut out = [7i32; 6];
            let hr = com!(face, 24, i32, f32 => em, f32 => dpi, *const [f32; 6] => transform,
                i32 => 0, i32 => sideways, u32 => 6, *const u16 => IDS.as_ptr(),
                *mut i32 => out.as_mut_ptr());
            check(hr as u32 == status && out == expected, GDI_ADVANCES);
        }
        let mut glyph = [7i32; 7];
        let hr = com!(face, 17, i32, f32 => 13.3, f32 => 1.0, H => 0, i32 => 0,
            *const u16 => IDS.as_ptr(), u32 => 1, *mut i32 => glyph.as_mut_ptr(), i32 => 0);
        check(hr == 0 && glyph[1] == 1418, GDI_ADVANCES);

        let pairs = [4u16, 747, 10, 36, 4, 750, 20000, 4];
        let kerning = |face, expected| {
            let mut out = [7i32; 8];
            let hr = com!(face, 25, i32, u32 => 8, *const u16 => pairs.as_ptr(),
                *mut i32 => out.as_mut_ptr());
            check(hr == 0 && out == expected, KERNING);
        };
        check(com!(face, 26, i32) == 0, KERNING);
        kerning(face, [0; 8]);
        if let Some(face) = open(factory, KERNED) {
            check(com!(face, 26, i32) == 1, KERNING);
            kerning(face, [-94, 0, -94, 0, -94, 0, 0, 0]);
            release(face);
        }
        let mut variants = [7u16; 6];
        let hr = com!(face, 28, i32, u32 => 6, *const u16 => IDS.as_ptr(),
            *mut u16 => variants.as_mut_ptr());
        check(
            hr == 0 && variants == IDS && com!(face, 29, i32) == 0,
            VERTICAL,
        );

        check(
            [30, 31, 32].map(|slot| com!(face, slot, u32)) == [0; 3],
            COLOR,
        );
        let mut color = [7.0f32; 4];
        let hr = com!(face, 33, i32, u32 => 0, u32 => 0, u32 => 1, *mut f32 => color.as_mut_ptr());
        check(hr as u32 == 0x8898500c, COLOR);
    }
}

unsafe fn modes(factory: H, face: H) {
    let mut automatic = 0;
    let mut explicit = 0;
    unsafe {
        com!(factory, 10, i32, *mut H => &mut automatic);
        com!(factory, 12, i32, f32 => 1.8, f32 => 0.5, f32 => 1.0, u32 => 0, u32 => 4,
            *mut H => &mut explicit);
        check(automatic != 0 && explicit != 0, SETUP);
        if automatic == 0 || explicit == 0 {
            return;
        }
        let slanted = [1.0f32, 0.0, 0.25, 1.0, 0.0, 0.0];
        // Every interface version answers for one face and size. The size stays
        // below the one where Windows starts to recommend outlines.
        let test = |face, em: f32, sideways: i32, transform: *const f32, params: H, expected| {
            let mut natural = [0; 2];
            for (measure, wanted) in [expected, [2, 2], [3, 2]].into_iter().enumerate() {
                let measure = measure as u32;
                let mut mode = [77u32; 4];
                let mut fit = [77u32; 2];
                if params == automatic {
                    let hr = com!(face, 27, i32, f32 => em, f32 => 96.0, f32 => 96.0,
                        *const f32 => transform, i32 => sideways, u32 => 0, u32 => measure,
                        *mut u32 => &mut mode[0]);
                    check(hr == 0 && mode[0] == wanted[0], MODES);
                }
                for (i, slot) in [34, 44].into_iter().enumerate() {
                    let hr = com!(face, slot, i32, f32 => em, f32 => 96.0, f32 => 96.0,
                        *const f32 => transform, i32 => sideways, u32 => 0, u32 => measure,
                        H => params, *mut u32 => &mut mode[i + 1], *mut u32 => &mut fit[i]);
                    let wanted = if params == automatic {
                        wanted
                    } else {
                        expected
                    };
                    check(hr == 0 && [mode[i + 1], fit[i]] == wanted, MODES);
                }
                if sideways == 0 && transform.is_null() && measure == 0 {
                    let hr = com!(face, 15, i32, f32 => em, f32 => 1.0, u32 => 0, H => params,
                        *mut u32 => &mut mode[3]);
                    check(hr == 0 && mode[3] == wanted[0], MODES);
                }
                natural = wanted;
            }
            natural
        };
        test(face, 1.0, 0, null(), automatic, [4, 1]);
        test(face, 1.5, 0, null(), automatic, [5, 1]);
        test(face, 16.0, 0, null(), automatic, [5, 1]);
        test(face, 1.0, 1, null(), automatic, [5, 1]);
        test(face, 1.0, 0, slanted.as_ptr(), automatic, [5, 1]);
        test(face, 16.0, 0, null(), explicit, [4, 1]);
        if let Some(face) = open(factory, KERNED) {
            test(face, 20.0, 0, null(), automatic, [4, 2]);
            test(face, 20.5, 0, null(), automatic, [5, 2]);
            test(face, 10.0, 0, slanted.as_ptr(), automatic, [5, 2]);
            test(face, 30.0, 0, null(), explicit, [4, 2]);
            release(face);
        }
        if let Some(face) = open(factory, NO_GASP) {
            test(face, 1.0, 0, null(), automatic, [5, 2]);
            release(face);
        }
        for (threshold, measure) in [(2, 0), (0, 3)] {
            let (mut mode, mut fit) = (77u32, 77u32);
            let hr = com!(face, 34, i32, f32 => 12.0, f32 => 96.0, f32 => 96.0, H => 0, i32 => 0,
                u32 => threshold, u32 => measure, H => automatic, *mut u32 => &mut mode,
                *mut u32 => &mut fit);
            check(hr as u32 == INVALID && [mode, fit] == [0; 2], MODES);
        }
        release(automatic);
        release(explicit);
    }
}

unsafe fn text_is(strings: H, expected: &str) -> bool {
    if strings == 0 {
        return false;
    }
    let mut text = [7u16; 64];
    unsafe {
        let hr = com!(strings, 8, i32, u32 => 0, *mut u16 => text.as_mut_ptr(), u32 => 64);
        release(strings);
        hr == 0
            && expected
                .encode_utf16()
                .chain([0])
                .eq(text[..=expected.len()].iter().copied())
    }
}
unsafe fn names(factory: H) {
    unsafe {
        for (key, family, name, strings) in [
            (
                REGULAR,
                "Selawik",
                "Regular",
                [
                    (2, "Version 1.01"),
                    (5, "Aaron Bell"),
                    (11, "Selawik"),
                    (12, "Regular"),
                    (13, ""),
                    (17, "Selawik-Regular"),
                    (0, ""),
                    (24, ""),
                ],
            ),
            (
                LIGHT_FACE,
                "Selawik",
                "Light",
                [
                    (4, "Microsoft Corporation"),
                    (11, "Selawik Light"),
                    (12, "Regular"),
                    (13, "Selawik"),
                    (14, "Light"),
                    (16, "Selawik Light"),
                    (15, ""),
                    (18, ""),
                ],
            ),
        ] {
            let Some(face) = open(factory, key) else {
                return;
            };
            for (slot, expected) in [(40, family), (41, name)] {
                let mut out = 0;
                let hr = com!(face, slot, i32, *mut H => &mut out);
                check(hr == 0 && text_is(out, expected), NAMES);
            }
            for (id, expected) in strings {
                let (mut out, mut exists) = (9, 7);
                let hr =
                    com!(face, 42, i32, u32 => id, *mut H => &mut out, *mut i32 => &mut exists);
                check(hr == 0, NAMES);
                if expected.is_empty() {
                    check(out == 0 && exists == 0, NAMES);
                } else {
                    check(exists == 1 && text_is(out, expected), NAMES);
                }
            }
            release(face);
        }
    }
}

unsafe fn style(factory: H) {
    unsafe {
        // Monospaced, weight, stretch and style.
        for (key, expected) in [
            (REGULAR, [0, 400, 5, 0]),
            (LIGHT_FACE, [0, 300, 5, 0]),
            (FIXED, [1, 400, 5, 0]),
            (PANOSE, [1, 400, 5, 0]),
            (STYLED, [0, 350, 3, 2]),
            (OBLIQUE, [0, 400, 5, 1]),
        ] {
            let Some(face) = open(factory, key) else {
                return;
            };
            let found = [22, 37, 38, 39].map(|slot| com!(face, slot, u32));
            check(found == expected, STYLE);
            let mut panose = [0x55u8; 10];
            com!(face, 36, (), *mut u8 => panose.as_mut_ptr());
            check(
                panose[..] == font(key)[table(key, b"OS/2") + 32..][..10],
                STYLE,
            );
            release(face);
        }
    }
}
fn table(key: u32, tag: &[u8; 4]) -> usize {
    let bytes = font(key);
    let entry = (12..).step_by(16).find(|&at| &bytes[at..at + 4] == tag);
    let at = entry.unwrap() + 8;
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

unsafe fn coverage(face: H) {
    unsafe {
        for (character, mapped) in [(65u32, 1), (0x4e00, 0), (0x110000, 0), (0, 0)] {
            let found = [43, 45].map(|slot| com!(face, slot, i32, u32 => character));
            check(found == [mapped; 2], COVERAGE);
        }
        check(com!(face, 46, i32, u16 => 5) == 1, COVERAGE);
        for (text, expected) in [([65u16, 66], 1), ([65, 0x4e00], 0), ([0xd83d, 0xde00], 0)] {
            let mut local = 7;
            let hr = com!(face, 47, i32, *const u16 => text.as_ptr(), u32 => 2, i32 => 0,
                *mut i32 => &mut local);
            check(hr == 0 && local == expected, COVERAGE);
        }
        let mut local = 7;
        let hr = com!(face, 48, i32, *const u16 => [5u16, 36].as_ptr(), u32 => 2, i32 => 0,
            *mut i32 => &mut local);
        check(hr == 0 && local == 1, COVERAGE);
    }
}

#[repr(C)]
struct Run {
    face: H,
    em: f32,
    count: u32,
    ids: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    sideways: i32,
    bidi: u32,
}
#[derive(Clone, Copy)]
struct Request {
    slot: usize,
    mode: u32,
    measure: u32,
    grid_fit: u32,
    antialias: u32,
    origin: [f32; 2],
    transform: *const f32,
}
unsafe fn analyse(factory: H, run: &Run, r: Request) -> (u32, H) {
    let mut out = 9;
    let hr = unsafe {
        com!(factory, r.slot, i32, *const Run => run, *const f32 => r.transform, u32 => r.mode,
            u32 => r.measure, u32 => r.grid_fit, u32 => r.antialias, f32 => r.origin[0],
            f32 => r.origin[1], *mut H => &mut out)
    };
    (hr as u32, out)
}
static mut PIXELS: [u8; 8192] = [0; 8192];
/// The bounds and coverage of one texture type.
unsafe fn ink(analysis: H, kind: u32) -> ([i32; 4], &'static [u8]) {
    let mut area = [7i32; 4];
    let pixels = unsafe { &mut *(&raw mut PIXELS) };
    pixels.fill(0x5a);
    let hr = unsafe { com!(analysis, 3, i32, u32 => kind, *mut i32 => area.as_mut_ptr()) };
    let [l, t, r, b] = area;
    let size = (r - l) * (b - t) * [1, 3][kind as usize];
    if hr != 0 || !(1..8192).contains(&size) {
        return (area, &[]);
    }
    let hr = unsafe {
        com!(analysis, 4, i32, u32 => kind, *const i32 => area.as_ptr(),
            *mut u8 => pixels.as_mut_ptr(), u32 => size as u32)
    };
    if hr != 0 || pixels[size as usize] != 0x5a {
        return (area, &[]);
    }
    (area, &pixels[..size as usize])
}
fn sum(pixels: &[u8]) -> i32 {
    pixels.iter().map(|&v| i32::from(v)).sum()
}
unsafe fn analysis(factory: H, face: H) {
    let run = Run {
        face,
        em: 20.0,
        count: 1,
        ids: &39,
        advances: &0.0,
        offsets: null(),
        sideways: 0,
        bidi: 0,
    };
    let base = Request {
        slot: 30,
        mode: 5,
        measure: 0,
        grid_fit: 0,
        antialias: 1,
        origin: [0.0; 2],
        transform: null(),
    };
    unsafe {
        for slot in [30, 31] {
            let base = Request { slot, ..base };
            let mut gray = 0;
            for mode in 2..=5 {
                let (hr, a) = analyse(factory, &run, Request { mode, ..base });
                check(hr == 0 && a != 0, GRAY);
                if a == 0 || hr != 0 {
                    continue;
                }
                let (area, pixels) = ink(a, 0);
                // The stem is less than 3 pixels wide and 14.004 pixels high, so
                // the box may include a nearly empty fifteenth row.
                check(
                    matches!(area[1], -15 | -14) && area[3] == 0 && area[0] >= 0 && area[2] <= 5,
                    GRAY,
                );
                check(pixels.iter().any(|v| !matches!(v, 0 | 255)), GRAY);
                gray = sum(pixels);
                check((4000..8000).contains(&gray), GRAY);
                check(ink(a, 1).0 == [0; 4], GRAY);
                let mut one = [7u8; 3];
                let hr = com!(a, 4, i32, u32 => 1, *const i32 => [2, -9, 3, -8].as_ptr(),
                    *mut u8 => one.as_mut_ptr(), u32 => 3);
                check(hr as u32 == 0x88985009 && one == [7; 3], ANALYSIS_ERRORS);
                let hr = com!(a, 4, i32, u32 => 0, *const i32 => [2, -9, 6, -8].as_ptr(),
                    *mut u8 => one.as_mut_ptr(), u32 => 3);
                check(hr as u32 == SHORT && one == [7; 3], ANALYSIS_ERRORS);
                let hr = com!(a, 4, i32, u32 => 0, *const i32 => [0; 4].as_ptr(),
                    *mut u8 => one.as_mut_ptr(), u32 => 3);
                check(hr as u32 == INVALID, ANALYSIS_ERRORS);
                release(a);
            }
            let origin = [4.0, 24.0];
            let (_, moved) = analyse(factory, &run, Request { origin, ..base });
            let twice = [2.0f32, 0.0, 0.0, 2.0, 0.0, 0.0];
            let transform = twice.as_ptr();
            let (_, large) = analyse(factory, &run, Request { transform, ..base });
            check(moved != 0 && large != 0, GRAY);
            if moved != 0 && large != 0 {
                let (area, pixels) = ink(moved, 0);
                check(
                    matches!(area[1], 9 | 10) && area[3] == 24 && sum(pixels) == gray,
                    GRAY,
                );
                let (area, pixels) = ink(large, 0);
                check(matches!(area[1], -29 | -28) && area[3] == 0, GRAY);
                check((gray * 3..gray * 5).contains(&sum(pixels)), GRAY);
                release(moved);
                release(large);
            }

            // Bi-level text ignores the antialias mode.
            for antialias in [0, 1] {
                let request = Request {
                    mode: 1,
                    antialias,
                    ..base
                };
                let (hr, a) = analyse(factory, &run, request);
                check(hr == 0 && a != 0, BILEVEL);
                if a != 0 {
                    let (area, pixels) = ink(a, 0);
                    check(
                        matches!(area[1], -15 | -14) && area[3] == 0 && !pixels.is_empty(),
                        BILEVEL,
                    );
                    check(pixels.iter().all(|v| matches!(v, 0 | 255)), BILEVEL);
                    check(ink(a, 1).0 == [0; 4], BILEVEL);
                    release(a);
                }
            }

            let (hr, a) = analyse(
                factory,
                &run,
                Request {
                    antialias: 0,
                    ..base
                },
            );
            check(hr == 0 && a != 0, SUBPIXEL);
            if a != 0 {
                let (area, pixels) = ink(a, 1);
                check(matches!(area[1], -15 | -14) && area[3] == 0, SUBPIXEL);
                check((sum(pixels) / 3 - gray).abs() < gray / 6, SUBPIXEL);
                check(ink(a, 0).0 == [0; 4], SUBPIXEL);
                let mut one = [7u8; 1];
                let hr = com!(a, 4, i32, u32 => 0, *const i32 => [2, -9, 3, -8].as_ptr(),
                    *mut u8 => one.as_mut_ptr(), u32 => 1);
                check(hr == 0 && one == [0], SUBPIXEL);
                release(a);
            }

            for run in [Run { count: 0, ..run }, Run { em: 0.0, ..run }] {
                let (hr, a) = analyse(factory, &run, base);
                check(hr == 0 && a != 0, ANALYSIS_ERRORS);
                if a != 0 {
                    check(
                        ink(a, 0).0 == [0; 4] && ink(a, 1).0 == [0; 4],
                        ANALYSIS_ERRORS,
                    );
                    release(a);
                }
            }
            for request in [
                Request { mode: 0, ..base },
                Request { mode: 6, ..base },
                Request { mode: 8, ..base },
                Request { measure: 3, ..base },
                Request {
                    grid_fit: 3,
                    ..base
                },
                Request {
                    antialias: 2,
                    ..base
                },
            ] {
                check(
                    analyse(factory, &run, request) == (INVALID, 0),
                    ANALYSIS_ERRORS,
                );
            }
            // Only IDWriteFactory3 has the downsampled rendering mode.
            let (hr, a) = analyse(factory, &run, Request { mode: 7, ..base });
            check((hr == 0 && a != 0) == (slot == 31), ANALYSIS_ERRORS);
            release(a);
        }
    }
}

/// An installed face also provides a reference that opens the same outlines.
unsafe fn system(factory: H) {
    unsafe {
        let (mut catalog, mut family, mut font, mut face) = (0, 0, 0, 0);
        com!(factory, 3, i32, *mut H => &mut catalog, i32 => 0);
        if catalog != 0 {
            com!(catalog, 4, i32, u32 => 0, *mut H => &mut family);
        }
        if family != 0 {
            com!(family, 7, i32, u32 => 400, u32 => 5, u32 => 0, *mut H => &mut font);
        }
        if font != 0 {
            com!(font, 13, i32, *mut H => &mut face);
        }
        check(face != 0, SETUP);
        let mut latest = 0;
        if face != 0 {
            com!(face, 0, i32, *const Guid => &FACES[3], *mut H => &mut latest);
        }
        check(latest != 0, SYSTEM);
        if latest != 0 {
            let (mut first, mut second, mut copy) = (0, 0, 0);
            com!(latest, 35, i32, *mut H => &mut first);
            com!(latest, 35, i32, *mut H => &mut second);
            check(first != 0 && second != 0, SYSTEM);
            if first != 0 && second != 0 {
                check(com!(first, 5, i32, H => second) == 1, SYSTEM);
                check(com!(first, 9, u64) > 0 && com!(first, 12, u32) == 2, SYSTEM);
                let hr = com!(first, 4, i32, u32 => com!(latest, 6, u32), *mut H => &mut copy);
                check(hr == 0 && copy != 0, SYSTEM);
            }
            if copy != 0 {
                let mut glyphs = [0u16; 2];
                for (face, glyph) in [latest, copy].into_iter().zip(&mut glyphs) {
                    com!(face, 11, i32, *const u32 => &65, u32 => 1, *mut u16 => glyph);
                }
                check(glyphs[0] == glyphs[1], SYSTEM);
                check(com!(latest, 9, u16) == com!(copy, 9, u16), SYSTEM);
            }
            for object in [first, second, copy] {
                release(object)
            }
        }
        for object in [latest, face, font, family, catalog] {
            release(object)
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        prepare();
        let mut factory = 0;
        let hr = DWriteCreateFactory(1, &FACTORY3, &mut factory);
        if hr != 0 || factory == 0 {
            ExitProcess(1 << SETUP);
        }
        let loader = core::ptr::from_ref(&LOADER) as H;
        check(com!(factory, 13, i32, H => loader) == 0, SETUP);
        references(factory);
        if let Some(face) = open(factory, REGULAR) {
            metrics(factory, face);
            ranges(factory, face);
            advances(factory, face);
            modes(factory, face);
            names(factory);
            style(factory);
            coverage(face);
            analysis(factory, face);
            // A face outlives its reference, its file and the registration.
            check(com!(factory, 14, i32, H => loader) == 0, LIFETIME);
            let mut glyph = 0u16;
            com!(face, 11, i32, *const u32 => &65, u32 => 1, *mut u16 => &mut glyph);
            check(glyph != 0 && com!(face, 2, u32) == 0, LIFETIME);
        }
        system(factory);
        check(com!(factory, 2, u32) == 0, LIFETIME);
        check(LOADER.refs.load(SeqCst) == 1, LIFETIME);
        check(STREAMS.iter().all(|s| s.refs.load(SeqCst) == 1), LIFETIME);
        ExitProcess(FAILED.load(SeqCst))
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(1 << 30 | 1 << 29) }
}
