#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerEvent {
    pub dx: i16,
    pub dy: i16,
    pub buttons: u8,
    /// Signed vertical detents, positive away from the user.
    pub wheel: i8,
    pub x_overflow: bool,
    pub y_overflow: bool,
}
#[derive(Debug, Default)]
pub(super) struct Decoder {
    count: u8,
    header: u8,
    x: u8,
}
impl Decoder {
    pub(super) fn feed(&mut self, byte: u8) -> Option<PointerEvent> {
        match self.count {
            0 => {
                if byte & 8 != 0 {
                    self.header = byte;
                    self.count = 1;
                }
                None
            }
            1 => {
                self.x = byte;
                self.count = 2;
                None
            }
            _ => {
                self.count = 0;
                let x_overflow = self.header & 0x40 != 0;
                let y_overflow = self.header & 0x80 != 0;
                let signed = |value: u8, bit: u8| {
                    i16::from(value) - if self.header & bit != 0 { 256 } else { 0 }
                };
                Some(PointerEvent {
                    dx: if x_overflow { 0 } else { signed(self.x, 0x10) },
                    dy: if y_overflow { 0 } else { signed(byte, 0x20) },
                    buttons: self.header & 7,
                    wheel: 0,
                    x_overflow,
                    y_overflow,
                })
            }
        }
    }
}
