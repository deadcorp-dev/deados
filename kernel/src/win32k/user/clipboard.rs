//! Session-owned Unicode clipboard contents used by standard text controls.
//! Publication replaces the complete value only after capture succeeds.
pub const CAPACITY: usize = 32768;
pub struct Clipboard {
    text: [u16; CAPACITY],
    length: Option<usize>,
    sequence: u32,
    open: Option<(u32, u32)>,
    publisher: Option<(u32, u32)>,
}
impl Clipboard {
    pub const fn new() -> Self {
        Self {
            text: [0; CAPACITY],
            length: None,
            sequence: 1,
            open: None,
            publisher: None,
        }
    }
    pub fn control(&mut self, pid: u32, op: u64, window: u32) -> u32 {
        use deados_abi::*;
        if op == CLIP_OPEN {
            if self.open.is_some_and(|pair| pair != (pid, window)) {
                return 5;
            }
            self.open = Some((pid, window));
            return 0;
        }
        let Some(pair) = self.open.filter(|pair| pair.0 == pid) else {
            return 1418;
        };
        match op {
            CLIP_CLOSE => self.open = None,
            CLIP_EMPTY => {
                self.length = None;
                self.sequence = self.sequence.wrapping_add(1);
                self.publisher = (pair.1 != 0).then_some(pair);
            }
            CLIP_ACCESS => {}
            CLIP_PUBLISH if self.publisher == Some(pair) => {}
            CLIP_PUBLISH => return 5,
            _ => return 87,
        }
        0
    }
    pub fn permits(&self, pid: u32, public: bool, write: bool) -> bool {
        if !public {
            return self.open.is_none();
        }
        self.open
            .is_some_and(|pair| pair.0 == pid && (!write || self.publisher == Some(pair)))
    }
    pub fn remove_owner(&mut self, pid: u32) {
        self.open = self.open.filter(|pair| pair.0 != pid);
        self.publisher = self.publisher.filter(|pair| pair.0 != pid);
    }
    pub fn owner_window(&self) -> u32 {
        self.publisher.map_or(0, |(_, window)| window)
    }
    pub fn remove_window(&mut self, window: u32) {
        self.publisher = self.publisher.filter(|pair| pair.1 != window);
    }
    pub fn sequence(&self) -> u32 {
        self.sequence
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
        self.sequence = self.sequence.wrapping_add(1);
        self.publisher = self.open;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deados_abi::{CLIP_CLOSE, CLIP_EMPTY, CLIP_OPEN, CLIP_PUBLISH};

    #[test]
    fn ownership_survives_close_but_not_window_destruction() {
        let mut clip = Clipboard::new();
        assert_eq!(clip.control(1, CLIP_OPEN, 9), 0);
        assert_eq!(clip.owner_window(), 0);
        assert_eq!(clip.control(1, CLIP_EMPTY, 0), 0);
        assert_eq!(clip.owner_window(), 9);
        clip.replace(&[42]).unwrap();
        assert_eq!(clip.control(1, CLIP_CLOSE, 0), 0);
        assert_eq!(clip.control(2, CLIP_OPEN, 10), 0);
        clip.remove_window(10);
        assert_eq!(clip.owner_window(), 9);
        clip.remove_window(9);
        assert_eq!(clip.owner_window(), 0);
        assert_eq!(clip.text(), Some(&[42, 0][..]));
    }

    #[test]
    fn exclusive_publication_and_owner_exit_preserve_captured_text() {
        let mut clip = Clipboard::new();
        assert_eq!(clip.control(1, CLIP_EMPTY, 0), 1418);
        assert_eq!(clip.control(1, CLIP_OPEN, 9), 0);
        assert_eq!(clip.control(2, CLIP_OPEN, 10), 5);
        assert!(!clip.permits(2, false, true));
        assert_eq!(clip.control(1, CLIP_PUBLISH, 0), 5);
        assert_eq!(clip.control(1, CLIP_EMPTY, 0), 0);
        assert!(clip.permits(1, true, true));
        let before = clip.sequence();
        clip.replace(&[42]).unwrap();
        assert_ne!(before, clip.sequence());
        let published = clip.sequence();
        assert!(clip.replace(&[0]).is_err());
        clip.remove_owner(1);
        assert_eq!(clip.sequence(), published);
        assert_eq!(clip.control(2, CLIP_OPEN, 0), 0);
        assert_eq!(clip.text(), Some(&[42, 0][..]));
        assert_eq!(clip.control(2, CLIP_EMPTY, 0), 0);
        assert_eq!(clip.text(), None);
        assert_ne!(clip.sequence(), published);
        assert!(!clip.permits(2, true, true));
        assert_eq!(clip.control(2, CLIP_CLOSE, 0), 0);
    }
}
