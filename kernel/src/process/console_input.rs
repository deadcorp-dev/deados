//! Pending characters for a single attached console reader. A short wait
//! returns zero. A competing reader cannot consume or release this queue.
pub struct ConsoleInput {
    reader: Option<usize>,
    keys: [u16; 512],
    used: usize,
}

impl ConsoleInput {
    pub const fn new() -> Self {
        Self {
            reader: None,
            keys: [0; 512],
            used: 0,
        }
    }

    pub fn read(&mut self, slot: usize) -> Option<u32> {
        if self.reader.get_or_insert(slot) != &slot {
            return None;
        }
        if self.used == 0 {
            return Some(0);
        }
        let ch = self.keys[0];
        self.keys.copy_within(1..self.used, 0);
        self.used -= 1;
        self.keys[self.used] = 0;
        Some(ch.into())
    }

    pub fn release(&mut self, slot: usize) -> bool {
        if self.reader != Some(slot) {
            return false;
        }
        *self = Self::new();
        true
    }

    pub fn forward(&mut self, ch: u16) -> bool {
        if self.reader.is_none() {
            return false;
        }
        if ch != 0 && self.used < self.keys.len() {
            self.keys[self.used] = ch;
            self.used += 1;
        }
        true
    }
}

#[test]
fn only_the_waiting_console_reader_receives_characters() {
    let mut input = ConsoleInput::new();
    assert!(!input.forward(65));
    assert_eq!(input.read(3), Some(0));
    assert!(input.forward(66));
    assert!(input.forward(13));
    assert_eq!(input.read(4), None);
    assert_eq!(input.read(3), Some(66));
    assert_eq!(input.read(3), Some(13));
    assert_eq!(input.read(3), Some(0));
    assert!(input.forward(67));
    assert!(!input.release(4));
    assert!(input.release(3));
    assert_eq!(input.read(4), Some(0));
    assert!(input.keys.iter().all(|&ch| ch == 0));
}
