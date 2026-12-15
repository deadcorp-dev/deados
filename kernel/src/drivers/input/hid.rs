//! USB HID 1.11 Appendix B boot reports. Use the same scan translation
//! as the PS/2 keyboard without interleaving two hardware byte streams.
use super::{KeyEvent, PointerEvent, keyboard};

#[derive(Default)]
pub struct Keyboard {
    decoder: keyboard::Decoder,
    modifiers: u8,
    keys: [u8; 6],
    // One report can release six keys, change eight modifiers and press six.
    pending: [(u8, bool); 20],
    next: usize,
    end: usize,
    repeat: Option<(u8, u64)>,
}

impl Keyboard {
    fn push(&mut self, usage: u8, down: bool) {
        self.pending[self.end] = (usage, down);
        self.end += 1;
    }

    /// Ignore invalid snapshots, including rollover, until the keyboard
    /// provides a complete key set. Key order within a report is immaterial.
    pub fn report(&mut self, bytes: &[u8], now: u64) {
        if bytes.len() != 8 || self.next != self.end {
            return;
        }
        let mut keys = [0; 6];
        keys.copy_from_slice(&bytes[2..]);
        if keys.iter().enumerate().any(|(i, &k)| {
            k != 0 && (k < 4 || (0xe0..=0xe7).contains(&k) || keys[..i].contains(&k))
        }) {
            self.repeat = None;
            return;
        }
        self.next = 0;
        self.end = 0;
        for key in self.keys {
            if key != 0 && !keys.contains(&key) {
                self.push(key, false);
                if self.repeat.is_some_and(|(k, _)| k == key) {
                    self.repeat = None;
                }
            }
        }
        for bit in 0..8 {
            let mask = 1 << bit;
            if (self.modifiers ^ bytes[0]) & mask != 0 {
                self.push(0xe0 + bit, bytes[0] & mask != 0);
            }
        }
        for key in keys {
            if key != 0 && !self.keys.contains(&key) {
                self.push(key, true);
                if key != 0x39 && scan(key).is_some() {
                    self.repeat = Some((key, now.saturating_add(500)));
                }
            }
        }
        self.modifiers = bytes[0];
        self.keys = keys;
    }

    fn translate(&mut self, usage: u8, pressed: bool) -> Option<KeyEvent> {
        let code = scan(usage)?;
        if code & 0x80 != 0 {
            self.decoder.feed(0xe0);
        }
        self.decoder
            .feed((code & 0x7f) | if pressed { 0 } else { 0x80 })
    }
    pub fn pending(&mut self) -> Option<KeyEvent> {
        while self.next < self.end {
            let (usage, down) = self.pending[self.next];
            self.next += 1;
            if let Some(key) = self.translate(usage, down) {
                return Some(key);
            }
        }
        None
    }
    pub fn repeat(&mut self, now: u64) -> Option<KeyEvent> {
        let (key, due) = self.repeat?;
        if now < due || self.next != self.end {
            return None;
        }
        self.repeat = Some((key, now.saturating_add(33)));
        self.translate(key, true)
    }
}

// HID Usage Tables, keyboard page 0x07. Bit 7 denotes a set-1 E0 prefix.
// Leave usages outside the shared decoder's key set untranslated.
fn scan(usage: u8) -> Option<u8> {
    Some(match usage {
        4..=29 => [
            0x1e, 0x30, 0x2e, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31,
            0x18, 0x19, 0x10, 0x13, 0x1f, 0x14, 0x16, 0x2f, 0x11, 0x2d, 0x15, 0x2c,
        ][usize::from(usage - 4)],
        0x1e..=0x27 => usage - 0x1e + 2,
        0x28..=0x39 => [
            0x1c, 1, 0x0e, 0x0f, 0x39, 0x0c, 0x0d, 0x1a, 0x1b, 0x2b, 0x2b, 0x27, 0x28, 0x29, 0x33,
            0x34, 0x35, 0x3a,
        ][usize::from(usage - 0x28)],
        0x3a..=0x43 => usage + 1,
        0x44 => 0x57,
        0x45 => 0x58,
        0x49..=0x52 => {
            [0xd2, 0xc7, 0xc9, 0xd3, 0xcf, 0xd1, 0xcd, 0xcb, 0xd0, 0xc8][usize::from(usage - 0x49)]
        }
        0x54 => 0xb5,
        0x58 => 0x9c,
        0xe0..=0xe7 => [0x1d, 0x2a, 0x38, 0xdb, 0x9d, 0x36, 0xb8, 0xdc][usize::from(usage - 0xe0)],
        _ => return None,
    })
}

// HID 1.11 sections 6.2.2 and 7.2.6. Accept only one Mouse/Pointer
// report containing a button byte, relative X/Y and a vertical wheel.
// The validated layout determines both the wire length and the decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MouseReport {
    id: Option<u8>,
    axis_bits: u8,
}

impl MouseReport {
    pub fn bytes(self) -> usize {
        usize::from(self.id.is_some()) + 2 + usize::from(self.axis_bits) / 4
    }

    pub fn parse(descriptor: &[u8], packet: usize) -> Option<Self> {
        let mut items = descriptor
            .strip_prefix(&[5, 1, 9, 2, 0xa1, 1])?
            .strip_suffix(&[0xc0, 0xc0])?;
        let mut id = None;
        if let [0x85, value, tail @ ..] = items {
            if *value == 0 {
                return None;
            }
            id = Some(*value);
            items = tail;
        }
        items = items.strip_prefix(&[9, 1, 0xa1, 0])?;
        let mut page = 1;
        let (mut width, mut count) = (0, 0);
        let (mut low, mut high) = (0, 0);
        let mut button_bits = 0;
        let mut axis_bits = 0;
        let mut axes = 0;
        let mut usages = [0; 3];
        let mut used = 0;
        let mut range = (None, None);
        while !items.is_empty() {
            let [tag, v, tail @ ..] = items else {
                return None;
            };
            items = tail;
            let v = *v;
            match *tag {
                0x05 => page = v,
                0x15 => low = i32::from(v as i8),
                0x25 => high = i32::from(v as i8),
                0x16 | 0x26 => {
                    let (&msb, rest) = items.split_first()?;
                    items = rest;
                    let value = i32::from(i16::from_le_bytes([v, msb]));
                    if *tag == 0x16 {
                        low = value;
                    } else {
                        high = value;
                    }
                }
                0x75 => width = v,
                0x95 => count = v,
                0x85 if v != 0 && id.is_none() && button_bits == 0 => id = Some(v),
                0x19 if page == 9 && range.0.is_none() => range.0 = Some(v),
                0x29 if page == 9 && range.1.is_none() => range.1 = Some(v),
                0x09 if page == 1 && used < usages.len() => {
                    usages[used] = v;
                    used += 1;
                }
                0x81 if width != 0 && count != 0 => {
                    match button_bits {
                        0 if page == 9
                            && v == 2
                            && width == 1
                            && (3..=8).contains(&count)
                            && low == 0
                            && high == 1
                            && range == (Some(1), Some(count))
                            && used == 0 =>
                        {
                            button_bits = count
                        }
                        3..=7
                            if v & 1 != 0
                                && used == 0
                                && range == (None, None)
                                && u16::from(width) * u16::from(count)
                                    == u16::from(8 - button_bits) =>
                        {
                            button_bits = 8
                        }
                        8 if page == 1
                            && v == 6
                            && matches!(width, 8 | 12 | 16)
                            && low < 0
                            && high > 0
                            && low >= -(1 << (width - 1))
                            && high < (1 << (width - 1))
                            && range == (None, None)
                            && usize::from(count) == used
                            && [0x30, 0x31, 0x38].get(axes..axes + used)
                                == Some(&usages[..used]) =>
                        {
                            if axes == 0 {
                                axis_bits = width;
                            }
                            if (axes < 2 && width != axis_bits) || (axes + used == 3 && width != 8)
                            {
                                return None;
                            }
                            axes += used;
                        }
                        _ => return None,
                    }
                    used = 0;
                    range = (None, None);
                }
                _ => return None,
            }
        }
        let report = Self { id, axis_bits };
        (axes == 3 && used == 0 && range == (None, None) && report.bytes() <= packet)
            .then_some(report)
    }

    fn decode(self, bytes: &[u8]) -> Option<(u8, i32, i32, i8)> {
        if bytes.len() != self.bytes() {
            return None;
        }
        let bytes = match self.id {
            Some(id) => bytes.strip_prefix(&[id])?,
            None => bytes,
        };
        let [buttons, motion @ .., wheel] = bytes else {
            return None;
        };
        // Little-endian HID bit fields, including X and Y sharing a byte
        // for packed 12-bit axes. Sign extend each field independently.
        let mut data = [0; 4];
        data[..motion.len()].copy_from_slice(motion);
        let packed = u32::from_le_bytes(data);
        let shift = 32 - self.axis_bits;
        let signed = |bits: u32| ((bits << shift) as i32) >> shift;
        Some((
            *buttons,
            signed(packed),
            signed(packed >> self.axis_bits),
            *wheel as i8,
        ))
    }
}

pub fn mouse(bytes: &[u8], report: Option<MouseReport>) -> Option<PointerEvent> {
    let (buttons, dx, dy, wheel) = match report {
        Some(layout) => layout.decode(bytes)?,
        None => {
            let &[buttons, x, y, ..] = bytes else {
                return None;
            };
            (buttons, i32::from(x as i8), i32::from(y as i8), 0)
        }
    };
    // Apply gain and invert Y before narrowing. A fast 16-bit report
    // must saturate at the pointer event limits, never reverse direction.
    let [threshold, _, level] = deados_abi::MOUSE_PARAMETERS;
    let gain = if level != 0 && dx.abs().max(dy.abs()) > threshold {
        2
    } else {
        1
    };
    let scaled = |v: i32| (v * gain).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    Some(PointerEvent {
        buttons: buttons & 7,
        wheel,
        dx: scaled(dx),
        dy: scaled(-dy),
        x_overflow: false,
        y_overflow: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_diff_releases_keys_and_orders_modifiers() {
        let mut k = Keyboard::default();
        k.report(&[2, 0, 4, 5, 0, 0, 0, 0], 0);
        assert!(k.pending().unwrap().modifiers.shift());
        assert_eq!(k.pending().unwrap().character, Some(65));
        assert_eq!(k.pending().unwrap().character, Some(66));
        k.report(&[2, 0, 5, 4, 0, 0, 0, 0], 1);
        assert!(k.pending().is_none());
        k.report(&[0, 0, 0x4f, 0, 0, 0, 0, 0], 2);
        // Both keys from the last snapshot go up before Shift.
        let mut released = [0; 2];
        for vk in &mut released {
            let key = k.pending().unwrap();
            assert!(!key.pressed && key.modifiers.shift());
            *vk = key.virtual_key;
        }
        released.sort_unstable();
        assert_eq!(released, [65, 66]);
        let shift = k.pending().unwrap();
        assert_eq!((shift.virtual_key, shift.pressed), (16, false));
        let right = k.pending().unwrap();
        assert_eq!(
            (right.extended, right.virtual_key, right.pressed),
            (true, 0x27, true)
        );
        assert!(!right.modifiers.shift());
    }
    #[test]
    fn full_report_replacement_preserves_all_edges() {
        let mut k = Keyboard::default();
        k.report(&[0, 0, 4, 5, 6, 7, 8, 9], 0);
        for vk in b'A'..=b'F' {
            assert_eq!(k.pending().unwrap().virtual_key, u16::from(vk));
        }
        k.report(&[0xff, 0, 10, 11, 12, 13, 14, 15], 1);
        for vk in b'A'..=b'F' {
            let key = k.pending().unwrap();
            assert_eq!((key.virtual_key, key.pressed), (u16::from(vk), false));
        }
        for vk in [0x11, 0x10, 0x12, 0x5b, 0x11, 0x10, 0x12, 0x5c] {
            let key = k.pending().unwrap();
            assert_eq!((key.virtual_key, key.pressed), (vk, true));
        }
        for vk in b'G'..=b'L' {
            let key = k.pending().unwrap();
            assert_eq!((key.virtual_key, key.pressed), (u16::from(vk), true));
            assert!(key.modifiers.control() && key.modifiers.shift() && key.modifiers.alt());
        }
        assert!(k.pending().is_none());
    }

    #[test]
    fn shortcut_repeat_rollover_and_release() {
        let mut k = Keyboard::default();
        k.report(&[8, 0, 21, 0, 0, 0, 0, 0], 10);
        assert_eq!(k.pending().unwrap().virtual_key, 0x5b);
        assert_eq!(k.pending().unwrap().character, Some(114));
        assert!(k.repeat(509).is_none());
        assert_eq!(k.repeat(510).unwrap().character, Some(114));
        assert!(k.repeat(511).is_none());
        for malformed in [
            &[0; 7][..],
            &[0, 0, 1, 1, 1, 1, 1, 1],
            &[0, 0, 5, 5, 0, 0, 0, 0],
        ] {
            k.report(malformed, 520);
            assert!(k.pending().is_none());
        }
        assert!(k.repeat(800).is_none());
        k.report(&[0; 8], 900);
        for vk in [82, 0x5b] {
            let key = k.pending().unwrap();
            assert_eq!((key.virtual_key, key.pressed), (vk, false));
        }
        assert!(k.repeat(3000).is_none());
    }
    #[test]
    fn wheel_requires_a_complete_relative_report() {
        let d = [
            5, 1, 9, 2, 0xa1, 1, 9, 1, 0xa1, 0, 5, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x95, 3,
            0x75, 1, 0x81, 2, 0x95, 1, 0x75, 5, 0x81, 1, 5, 1, 9, 0x30, 9, 0x31, 9, 0x38, 0x15,
            0x81, 0x25, 127, 0x75, 8, 0x95, 3, 0x81, 6, 0xc0, 0xc0,
        ];
        assert_eq!(MouseReport::parse(&d, 4), Some(WHEEL));
        for n in 0..d.len() {
            assert!(MouseReport::parse(&d[..n], 4).is_none());
        }
        // Report ID, wrong usage page or axis, unsigned or absolute
        // motion, wider fields and padding instead of the wheel.
        for (i, value) in [
            (16, 0x85),
            (33, 9),
            (39, 0x32),
            (41, 0),
            (45, 16),
            (47, 2),
            (49, 2),
            (49, 1),
        ] {
            let mut other = d;
            other[i] = value;
            assert!(MouseReport::parse(&other, 8).is_none(), "index {i}");
        }
        let mut split = d[..38].to_vec();
        split.extend_from_slice(&d[40..47]);
        split.extend_from_slice(&[2, 0x81, 6, 9, 0x38, 0x95, 1, 0x81, 6, 0xc0, 0xc0]);
        assert_eq!(MouseReport::parse(&split, 8), Some(WHEEL));
    }

    const WIDE: &[u8] = &[
        5, 1, 9, 2, 0xa1, 1, 0x85, 7, 9, 1, 0xa1, 0, 5, 9, 0x19, 1, 0x29, 5, 0x15, 0, 0x25, 1,
        0x75, 1, 0x95, 5, 0x81, 2, 0x75, 3, 0x95, 1, 0x81, 1, 5, 1, 9, 0x30, 9, 0x31, 0x16, 1,
        0x80, 0x26, 255, 127, 0x75, 16, 0x95, 2, 0x81, 6, 9, 0x38, 0x15, 0x81, 0x25, 127, 0x75, 8,
        0x95, 1, 0x81, 6, 0xc0, 0xc0,
    ];

    #[test]
    fn numbered_motion_requires_exact_id_length_and_packet_capacity() {
        let report = MouseReport::parse(WIDE, 7).unwrap();
        assert_eq!(report.bytes(), 7);
        let data = [7, 0x1d, 0x65, 0xff, 0x9d, 0, 255];
        let event = mouse(&data, Some(report)).unwrap();
        assert_eq!(
            (event.dx, event.dy, event.buttons, event.wheel),
            (-310, -314, 5, -1)
        );
        for n in 0..data.len() {
            assert_eq!(mouse(&data[..n], Some(report)), None);
        }
        assert_eq!(mouse(&[0; 7], Some(report)), None);
        assert_eq!(mouse(&[7; 8], Some(report)), None);
        assert!(MouseReport::parse(WIDE, 6).is_none());
        for n in 0..WIDE.len() {
            assert!(MouseReport::parse(&WIDE[..n], 8).is_none());
        }
        for (i, value) in [(7, 0), (42, 0), (47, 12), (47, 255), (59, 16), (63, 2)] {
            let mut bad = WIDE.to_vec();
            bad[i] = value;
            assert!(MouseReport::parse(&bad, 8).is_none(), "index {i}");
        }
        let mut duplicate = WIDE.to_vec();
        duplicate.splice(12..12, [0x85, 8]);
        assert!(MouseReport::parse(&duplicate, 8).is_none());
    }

    #[test]
    fn wide_motion_saturates_after_gain_and_y_inversion() {
        let report = MouseReport::parse(WIDE, 8);
        for (x, y, want) in [
            (i16::MIN, i16::MIN, (i16::MIN, i16::MAX)),
            (i16::MAX, i16::MAX, (i16::MAX, i16::MIN)),
            (-1, 6, (-1, -6)),
        ] {
            let [a, b] = x.to_le_bytes();
            let [c, d] = y.to_le_bytes();
            let event = mouse(&[7, 0, a, b, c, d, 1], report).unwrap();
            assert_eq!((event.dx, event.dy), want);
        }
    }

    #[test]
    fn packed_twelve_bit_axes_are_signed_independently() {
        let mut descriptor = WIDE.to_vec();
        descriptor[42] = 0xf8;
        descriptor[45] = 7;
        descriptor[47] = 12;
        descriptor.drain(6..8);
        let report = MouseReport::parse(&descriptor, 5).unwrap();
        // X shares the middle byte with the low nibble of Y.
        for (motion, want) in [
            ([0, 0xf8, 0x7f], (-4096, -4094)),
            ([0xff, 7, 0x80], (4094, 4096)),
            ([0xfe, 0xdf, 0xff], (-2, 3)),
        ] {
            let [a, b, c] = motion;
            let event = mouse(&[1, a, b, c, 255], Some(report)).unwrap();
            assert_eq!((event.dx, event.dy), want);
            assert_eq!((event.buttons, event.wheel), (1, -1));
        }
    }

    const WHEEL: MouseReport = MouseReport {
        id: None,
        axis_bits: 8,
    };

    #[test]
    fn acceleration_preserves_fine_motion_and_direction() {
        for (x, y, expected) in [
            (1, -1, (1, 1)),
            (6, -6, (6, 6)),
            (-7, 2, (-14, -4)),
            (2, 7, (4, -14)),
            (127, -128, (254, 256)),
        ] {
            let p = mouse(&[5, x as u8, y as u8, 1], Some(WHEEL)).unwrap();
            assert_eq!((p.dx, p.dy), expected);
            assert_eq!((p.buttons, p.wheel), (5, 1));
        }
    }

    #[test]
    fn pointer_sign_and_button_mask() {
        let p = mouse(&[0xfd, 0xff, 0x80, 42], None).unwrap();
        assert_eq!((p.buttons, p.dx, p.dy, p.wheel), (5, -2, 256, 0));
        assert_eq!(mouse(&[0, 7, 3, 0xff], Some(WHEEL)).unwrap().wheel, -1);
        assert_eq!(mouse(&[0, 7, 3], Some(WHEEL)), None);
        assert_eq!(mouse(&[0, 7, 3], None).unwrap().dy, -6);
        assert_eq!(mouse(&[0, 7], None), None);
    }
}
