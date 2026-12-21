#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Modifiers(u8);
impl Modifiers {
    pub fn shift(self) -> bool {
        self.0 & 3 != 0
    }
    pub fn control(self) -> bool {
        self.0 & 12 != 0
    }
    pub fn alt(self) -> bool {
        self.0 & 48 != 0
    }
    pub fn caps_lock(self) -> bool {
        self.0 & 64 != 0
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyEvent {
    pub scan: u8,
    pub extended: bool,
    pub pressed: bool,
    pub virtual_key: u16,
    pub character: Option<u16>,
    pub modifiers: Modifiers,
}
impl KeyEvent {
    /// HP 161C i8042 translated set 1. Fn is consumed by the keyboard.
    pub fn elitebook_brightness(self) -> Option<bool> {
        match (self.extended, self.scan) {
            (true, 0x12) => Some(false),
            (true, 0x17) => Some(true),
            _ => None,
        }
    }
}
#[derive(Debug, Default)]
pub(super) struct Decoder {
    modifiers: Modifiers,
    extended: bool,
    pause_bytes: u8,
    caps_down: bool,
}
impl Decoder {
    pub(super) fn feed(&mut self, byte: u8) -> Option<KeyEvent> {
        if self.pause_bytes != 0 {
            self.pause_bytes -= 1;
            return None;
        }
        if byte == 0xe1 {
            self.pause_bytes = 5;
            self.extended = false;
            return None;
        }
        if byte == 0xe0 {
            self.extended = true;
            return None;
        }
        let extended = core::mem::take(&mut self.extended);
        let scan = byte & 0x7f;
        let pressed = byte & 0x80 == 0;
        let modifier = match (extended, scan) {
            (false, 0x2a) => Some((0, 0x10)),
            (false, 0x36) => Some((1, 0x10)),
            (false, 0x1d) => Some((2, 0x11)),
            (true, 0x1d) => Some((3, 0x11)),
            (false, 0x38) => Some((4, 0x12)),
            (true, 0x38) => Some((5, 0x12)),
            _ => None,
        };
        let mut virtual_key = 0;
        if let Some((bit, key)) = modifier {
            if pressed {
                self.modifiers.0 |= 1 << bit;
            } else {
                self.modifiers.0 &= !(1 << bit);
            }
            virtual_key = key;
        }
        if !extended && scan == 0x3a {
            if pressed && !self.caps_down {
                self.modifiers.0 ^= 64;
            }
            self.caps_down = pressed;
            virtual_key = 0x14;
        }
        let normal = if extended {
            None
        } else {
            character(scan, false)
        };
        if let Some(value) = normal {
            virtual_key = if value.is_ascii_lowercase() {
                value.to_ascii_uppercase()
            } else {
                value
            } as u16;
        }
        if let Some(key) = match scan {
            0x20 if extended => Some(0xad), // VK_VOLUME_MUTE
            0x2e if extended => Some(0xae), // VK_VOLUME_DOWN
            0x30 if extended => Some(0xaf), // VK_VOLUME_UP
            1 => Some(0x1b),
            0x0e => Some(8),
            0x0f => Some(9),
            0x1c => Some(13),
            0x0c => Some(0xbd),
            0x0d => Some(0xbb),
            0x1a => Some(0xdb),
            0x1b => Some(0xdd),
            0x27 => Some(0xba),
            0x28 => Some(0xde),
            0x29 => Some(0xc0),
            0x2b => Some(0xdc),
            0x33 => Some(0xbc),
            0x34 => Some(0xbe),
            0x35 if extended => Some(0x6f),
            0x35 => Some(0xbf),
            0x3b..=0x44 => Some(0x70 + u16::from(scan - 0x3b)),
            0x57 => Some(0x7a),
            0x58 => Some(0x7b),
            0x47 if extended => Some(0x24),
            0x48 if extended => Some(0x26),
            0x49 if extended => Some(0x21),
            0x4b if extended => Some(0x25),
            0x4d if extended => Some(0x27),
            0x4f if extended => Some(0x23),
            0x50 if extended => Some(0x28),
            0x51 if extended => Some(0x22),
            0x52 if extended => Some(0x2d),
            0x53 if extended => Some(0x2e),
            0x5b if extended => Some(0x5b),
            0x5c if extended => Some(0x5c),
            _ => None,
        } {
            virtual_key = key;
        }
        // Preserve the translated character for Alt chords too. USER routes
        // those as system keys and TranslateMessage produces WM_SYSCHAR.
        let character = if !pressed {
            None
        } else {
            normal
                .map(|value| {
                    if self.modifiers.control() && value.is_ascii_lowercase() {
                        return u16::from(value - b'a' + 1);
                    }
                    let upper = if value.is_ascii_lowercase() {
                        self.modifiers.shift() ^ self.modifiers.caps_lock()
                    } else {
                        self.modifiers.shift()
                    };
                    u16::from(character(scan, upper).unwrap_or(value))
                })
                .or(match virtual_key {
                    8 => Some(8),
                    9 => Some(9),
                    13 => Some(13),
                    0x1b => Some(27),
                    0x6f => Some(u16::from(b'/')),
                    _ => None,
                })
        };
        Some(KeyEvent {
            scan,
            extended,
            pressed,
            virtual_key,
            character,
            modifiers: self.modifiers,
        })
    }
}
fn character(scan: u8, shift: bool) -> Option<u8> {
    let letter = match scan {
        0x10..=0x19 => Some(b"qwertyuiop"[(scan - 0x10) as usize]),
        0x1e..=0x26 => Some(b"asdfghjkl"[(scan - 0x1e) as usize]),
        0x2c..=0x32 => Some(b"zxcvbnm"[(scan - 0x2c) as usize]),
        _ => None,
    };
    if let Some(letter) = letter {
        return Some(if shift {
            letter.to_ascii_uppercase()
        } else {
            letter
        });
    }
    if (2..=11).contains(&scan) {
        return Some(if shift {
            b"!@#$%^&*()"[(scan - 2) as usize]
        } else {
            b"1234567890"[(scan - 2) as usize]
        });
    }
    let pair = match scan {
        0x0c => b"-_",
        0x0d => b"=+",
        0x1a => b"[{",
        0x1b => b"]}",
        0x27 => b";:",
        0x28 => b"'\"",
        0x29 => b"`~",
        0x2b => b"\\|",
        0x33 => b",<",
        0x34 => b".>",
        0x35 => b"/?",
        0x39 => b"  ",
        _ => return None,
    };
    Some(pair[usize::from(shift)])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elitebook_keys_require_extended_scans_and_preserve_plain_keys() {
        let mut d = Decoder::default();
        for (code, vk, level) in [
            (0x12, 0, Some(false)),
            (0x17, 0, Some(true)),
            (0x20, 0xad, None),
            (0x2e, 0xae, None),
            (0x30, 0xaf, None),
        ] {
            for byte in [code, code | 0x80] {
                assert_eq!(d.feed(0xe0), None);
                let key = d.feed(byte).unwrap();
                assert_eq!(key.pressed, byte == code);
                assert_eq!(key.elitebook_brightness(), level);
                assert_eq!(key.virtual_key, vk);
                assert_eq!(key.character, None);
            }
            assert!(d.feed(code).unwrap().character.is_some());
        }
        for (scan, vk) in [(0x43, 0x78), (0x44, 0x79)] {
            let key = d.feed(scan).unwrap();
            assert_eq!(key.virtual_key, vk);
            assert_eq!(key.elitebook_brightness(), None);
        }
    }

    #[test]
    fn keypad_divide_is_distinct_from_the_oem_slash() {
        let mut d = Decoder::default();
        d.feed(0x2a);
        assert_eq!(d.feed(0xe0), None);
        let divide = d.feed(0x35).unwrap();
        assert!(divide.extended && divide.pressed);
        assert_eq!(divide.virtual_key, 0x6f);
        assert_eq!(divide.character, Some(u16::from(b'/')));
        assert_eq!(d.feed(0xe0), None);
        let release = d.feed(0xb5).unwrap();
        assert!(release.extended && !release.pressed);
        assert_eq!(release.virtual_key, 0x6f);
        assert_eq!(release.character, None);
        let slash = d.feed(0x35).unwrap();
        assert_eq!(slash.virtual_key, 0xbf);
        assert_eq!(slash.character, Some(u16::from(b'?')));
    }

    #[test]
    fn both_shifts_and_caps_repeat_keep_exact_state() {
        let mut d = Decoder::default();
        d.feed(0x2a);
        d.feed(0x36);
        d.feed(0xaa);
        assert_eq!(d.feed(0x1e).unwrap().character, Some(65));
        d.feed(0xb6);
        d.feed(0x3a);
        d.feed(0x3a);
        d.feed(0xba);
        assert_eq!(d.feed(0x1e).unwrap().character, Some(65));
        d.feed(0x3a);
        d.feed(0xba);
        assert_eq!(d.feed(0x1e).unwrap().character, Some(97));
        assert_eq!(d.feed(0x9e).unwrap().character, None);
    }
}
