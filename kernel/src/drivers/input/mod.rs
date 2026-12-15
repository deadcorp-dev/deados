//! Shared input events, USB boot HID and i8042 byte-stream decoding. Window focus and cursor position are USER state.
pub mod hid;
mod keyboard;
mod mouse;
pub mod ps2;
pub use keyboard::{KeyEvent, Modifiers};
pub use mouse::PointerEvent;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Keyboard,
    Mouse,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Key(KeyEvent),
    Pointer(PointerEvent),
    Lost(Channel),
}
#[derive(Debug, Default)]
pub struct Decoder {
    keyboard: keyboard::Decoder,
    mouse: mouse::Decoder,
}
impl Decoder {
    pub fn feed(&mut self, status: u8, byte: u8) -> Option<Event> {
        if status & 1 == 0 {
            return None;
        }
        let auxiliary = status & 0x20 != 0;
        if status & 0xc0 != 0 {
            if auxiliary {
                self.mouse = mouse::Decoder::default();
            } else {
                self.keyboard = keyboard::Decoder::default();
            }
            return Some(Event::Lost(if auxiliary {
                Channel::Mouse
            } else {
                Channel::Keyboard
            }));
        }
        if auxiliary {
            self.mouse.feed(byte).map(Event::Pointer)
        } else {
            self.keyboard.feed(byte).map(Event::Key)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interleaved_channels_keep_modifiers_and_packet_boundaries_independent() {
        let mut decoder = Decoder::default();
        decoder.feed(1, 0x2a);
        assert_eq!(decoder.feed(0x21, 0x08), None);
        let Some(Event::Key(key)) = decoder.feed(1, 0x1e) else {
            panic!()
        };
        assert_eq!(key.character, Some(b'A' as u16));
        assert_eq!(decoder.feed(0x21, 0x08), None);
        let Some(Event::Pointer(pointer)) = decoder.feed(0x21, 0x80) else {
            panic!()
        };
        assert_eq!((pointer.dx, pointer.dy), (8, 128));
        decoder.feed(1, 0xaa);
        let Some(Event::Key(key)) = decoder.feed(1, 0x1e) else {
            panic!()
        };
        assert_eq!(key.character, Some(b'a' as u16));
    }
    #[test]
    fn transport_error_cancels_only_its_partial_channel() {
        let mut decoder = Decoder::default();
        decoder.feed(0x21, 0x08);
        decoder.feed(1, 0x2a);
        assert_eq!(decoder.feed(0xe1, 0), Some(Event::Lost(Channel::Mouse)));
        let Some(Event::Key(key)) = decoder.feed(1, 0x1e) else {
            panic!()
        };
        assert_eq!(key.character, Some(65));
        assert_eq!(decoder.feed(0x21, 0), None);
        assert_eq!(decoder.feed(0x21, 0), None);
    }
}
