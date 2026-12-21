//! Shared input events, USB boot HID and i8042 byte-stream decoding. Window focus and cursor position are USER state.
pub mod hid;
mod keyboard;
mod mouse;
pub mod ps2;
mod synaptics;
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
    pad: Option<synaptics::Pad>,
}
impl Decoder {
    pub fn new(format: ps2::MouseFormat) -> Self {
        Self {
            keyboard: keyboard::Decoder::default(),
            mouse: mouse::Decoder::new(format),
            pad: match format {
                ps2::MouseFormat::Synaptics { stick } => Some(synaptics::Pad::new(stick)),
                _ => None,
            },
        }
    }

    pub fn feed(&mut self, status: u8, byte: u8) -> Option<Event> {
        self.feed_at(status, byte, 0)
    }

    /// A tap produces two edges even if the device stops transmitting
    /// immediately after lift. Drain this before reading another byte.
    pub fn pending(&mut self) -> Option<Event> {
        self.pad.as_mut()?.pending().map(Event::Pointer)
    }

    pub fn feed_at(&mut self, status: u8, byte: u8, ms: u64) -> Option<Event> {
        if status & 1 == 0 {
            return None;
        }
        let auxiliary = status & 0x20 != 0;
        if auxiliary && let Some(pad) = self.pad.as_mut() {
            return pad.feed(status, byte, ms, &mut self.mouse);
        }
        if status & 0xc0 != 0 {
            if auxiliary {
                self.mouse.reset_packet();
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
    fn wheel_packets_keep_their_format_after_transport_loss() {
        let mut decoder = Decoder::new(ps2::MouseFormat::Wheel);
        for byte in [0x08, 1, 2] {
            assert_eq!(decoder.feed(0x21, byte), None);
        }
        assert_eq!(decoder.feed(0xe1, 0), Some(Event::Lost(Channel::Mouse)));
        for (z, wheel) in [(1, -1), (0xff, 1), (0x10, -16), (0x80, 127), (0, 0)] {
            for byte in [0x29, 8, 0xfe] {
                assert_eq!(decoder.feed(0x21, byte), None);
            }
            let Some(Event::Pointer(p)) = decoder.feed(0x21, z) else {
                panic!()
            };
            assert_eq!((p.dx, p.dy, p.buttons, p.wheel), (8, -2, 1, wheel));
        }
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
