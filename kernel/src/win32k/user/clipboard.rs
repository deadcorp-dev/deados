//! Session-owned Unicode clipboard contents used by standard text controls.
//! Publication replaces the complete value only after capture succeeds.
pub const CAPACITY: usize = 32768;
pub struct Clipboard {
    text: [u16; CAPACITY],
    length: Option<usize>,
}
impl Clipboard {
    pub const fn new() -> Self {
        Self {
            text: [0; CAPACITY],
            length: None,
        }
    }
    pub fn text(&self) -> Option<&[u16]> {
        self.length.map(|n| &self.text[..n + 1])
    }
    pub fn replace(&mut self, text: &[u16]) -> Result<(), ()> {
        if text.len() >= CAPACITY || text.contains(&0) {
            return Err(());
        }
        self.text[..text.len()].copy_from_slice(text);
        self.text[text.len()] = 0;
        self.length = Some(text.len());
        Ok(())
    }
}
