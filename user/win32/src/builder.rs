//! Heap-owned DLGTEMPLATEEX writer, adapted from the original application
//! template writer. Fallible growth keeps runtime dialog data off PE stacks.
use alloc::vec::Vec;
pub(crate) struct Builder {
    words: Vec<u16>,
}
impl Builder {
    fn append(&mut self, words: &[u16]) -> Result<(), u32> {
        if self
            .words
            .len()
            .checked_add(words.len())
            .is_none_or(|n| n > 32768)
        {
            return Err(87);
        }
        self.words.try_reserve(words.len()).map_err(|_| 8u32)?;
        self.words.extend_from_slice(words);
        Ok(())
    }
    fn word(&mut self, value: u16) -> Result<(), u32> {
        self.append(&[value])
    }
    fn dword(&mut self, value: u32) -> Result<(), u32> {
        self.append(&[value as u16, (value >> 16) as u16])
    }
    fn text(&mut self, value: &[u16]) -> Result<(), u32> {
        self.append(value)?;
        self.word(0)
    }
    pub(crate) fn new(rect: [i16; 4], title: &[u16], count: u16) -> Result<Self, u32> {
        Self::with_exstyle(rect, title, count, 0)
    }
    pub(crate) fn with_exstyle(
        rect: [i16; 4],
        title: &[u16],
        count: u16,
        exstyle: u32,
    ) -> Result<Self, u32> {
        let mut writer = Self { words: Vec::new() };
        writer.append(&[1, 0xffff])?;
        writer.dword(0)?;
        writer.dword(exstyle)?;
        writer.dword(0x80000000 | 0x00c00000 | 0x80000 | 0x80 | 0x800 | 0x48)?;
        writer.word(count)?;
        for value in rect {
            writer.word(value as u16)?;
        }
        writer.append(&[0, 0])?;
        writer.text(title)?;
        writer.append(&[9, 400, 1 << 8])?;
        writer.text(&crate::wide::<12>("MS Shell Dlg"))?;
        Ok(writer)
    }
    pub(crate) fn item(
        &mut self,
        class: u16,
        id: u16,
        style: u32,
        rect: [i16; 4],
        text: &[u16],
    ) -> Result<(), u32> {
        if self.words.len() & 1 != 0 {
            self.word(0)?;
        }
        self.dword(0)?;
        self.dword(0)?;
        self.dword(0x40000000 | 0x10000000 | style)?;
        for value in rect {
            self.word(value as u16)?;
        }
        self.dword(u32::from(id))?;
        self.append(&[0xffff, class])?;
        self.text(text)?;
        self.word(0)
    }
    pub(crate) fn pointer(&self) -> *const core::ffi::c_void {
        self.words.as_ptr().cast()
    }
}
