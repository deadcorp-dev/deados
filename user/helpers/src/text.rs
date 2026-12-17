//! Optional fixed-capacity UTF-16 text built from ASCII pieces and numbers.

pub struct Text<const N: usize> { units: [u16; N], length: usize }

impl<const N: usize> Text<N> {
    pub const fn new() -> Self { Self { units: [0; N], length: 0 } }

    pub fn push(&mut self, ascii: &str) -> &mut Self {
        for byte in ascii.bytes() {
            if self.length < N { self.units[self.length] = byte as u16; self.length += 1; }
        }
        self
    }

    pub fn number(&mut self, mut value: u32) -> &mut Self {
        let mut digits = [0u8; 10];
        let mut count = 0;
        loop {
            digits[count] = b'0' + (value % 10) as u8;
            count += 1;
            value /= 10;
            if value == 0 { break; }
        }
        while count > 0 {
            count -= 1;
            if self.length < N { self.units[self.length] = digits[count] as u16; self.length += 1; }
        }
        self
    }

    /// `value` in decimal with at least `digits` digits, zero-padded.
    pub fn padded(&mut self, value: u32, digits: u32) -> &mut Self {
        let mut power = 10u32;
        for _ in 1..digits {
            if value < power { self.push("0"); }
            power = power.saturating_mul(10);
        }
        self.number(value)
    }

    pub fn clear(&mut self) -> &mut Self { self.length = 0; self }

    pub fn as_units(&self) -> &[u16] { &self.units[..self.length] }
}

/// A compile-time ASCII string as UTF-16, without the terminator.
pub const fn wide<const N: usize>(ascii: &str) -> [u16; N] {
    let bytes = ascii.as_bytes();
    let mut units = [0u16; N];
    let mut index = 0;
    while index < N { units[index] = bytes[index] as u16; index += 1; }
    units
}

/// A broadcast SSID is arbitrary bytes. Keep control characters, NUL and
/// non-ASCII bytes out of both console output and NUL-terminated GUI text.
pub fn ssid(bytes: &[u8]) -> alloc::string::String {
    use core::fmt::Write;
    let mut label = alloc::string::String::new();
    for &byte in bytes {
        match byte {
            b'\\' => label.push_str("\\\\"),
            0x20..=0x7e => label.push(byte as char),
            _ => { let _ = write!(label, "\\x{byte:02X}"); }
        }
    }
    label
}

#[cfg(test)]
#[test]
fn ssid_preserves_octets_in_one_line() {
    assert_eq!(ssid(b"A\0B\r\n\\xFF\xff&"), r"A\x00B\x0D\x0A\\xFF\xFF&");
}
