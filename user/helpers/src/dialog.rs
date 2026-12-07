//! Optional in-memory DLGTEMPLATEEX dialog templates, so programs need no resource
//! compiler.
use core::cell::UnsafeCell;

const WORDS: usize = 1024;

/// A buffer for one dialog template. DLGTEMPLATEEX and each DLGITEMTEMPLATEEX
/// must start on a DWORD boundary.
#[repr(C, align(4))]
pub struct Buffer(UnsafeCell<[u16; WORDS]>);
// SAFETY: writer() requires that no other writer or reader is live.
unsafe impl Sync for Buffer {}
impl Buffer {
    pub const fn new() -> Self { Self(UnsafeCell::new([0; WORDS])) }
    /// # Safety
    /// No other writer or reader may be live.
    pub unsafe fn writer(&self) -> Writer<'_> { Writer { words: unsafe { &mut *self.0.get() }, length: 0 } }
}

pub struct Writer<'a> { words: &'a mut [u16; WORDS], length: usize }

pub struct Item<'t> {
    pub class: u16, pub id: u16, pub style: u32,
    pub x: i16, pub y: i16, pub cx: i16, pub cy: i16, pub text: &'t [u16],
}

/// The dialog font: point size, weight, italic, charset and face name.
pub struct Font<'f> { pub points: u16, pub weight: u16, pub italic: u8, pub charset: u8, pub face: &'f [u16] }

impl<'a> Writer<'a> {
    fn word(&mut self, word: u16) {
        // A template that does not fit is a program bug, caught on the host.
        self.words[self.length] = word;
        self.length += 1;
    }
    fn dword(&mut self, value: u32) { self.word(value as u16); self.word((value >> 16) as u16); }
    fn text(&mut self, text: &[u16]) { for &unit in text { self.word(unit); } self.word(0); }
    fn align(&mut self) { if self.length % 2 != 0 { self.word(0); } }

    /// DLGTEMPLATEEX header with a font (style must include DS_SETFONT): no
    /// menu, the dialog class, then the title and font.
    pub fn dialog(&mut self, style: u32, items: u16, rect: [i16; 4], title: &[u16], font: &Font<'_>) {
        self.word(1);
        self.word(0xffff);
        self.dword(0);
        self.dword(0);
        self.dword(style);
        self.word(items);
        for value in rect { self.word(value as u16); }
        self.word(0);
        self.word(0);
        self.text(title);
        self.word(font.points);
        self.word(font.weight);
        self.word(u16::from(font.italic) | (u16::from(font.charset) << 8));
        self.text(font.face);
    }

    pub fn item(&mut self, item: &Item<'_>) {
        self.align();
        self.dword(0);
        self.dword(0);
        self.dword(item.style);
        for value in [item.x, item.y, item.cx, item.cy] { self.word(value as u16); }
        self.dword(u32::from(item.id));
        self.word(0xffff);
        self.word(item.class);
        self.text(item.text);
        self.word(0);
    }

    pub fn finish(self) -> *const core::ffi::c_void { self.words.as_ptr().cast() }
}
