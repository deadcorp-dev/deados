//! Synaptics PS/2 TouchPad Interfacing Guide §§3.2.3–3.2.6.
//! The W packet gives a single location and finger count. Never subtract
//! positions measured with different counts: the reported point can jump.
use super::{Event, PointerEvent, mouse};

const TAP_MS: u64 = 210;
const DRAG_MS: u64 = 300;
const SLOP: i16 = 64;
const DETENT: i16 = 160;

#[derive(Debug, Default)]
struct Contact {
    start: u64,
    fingers: u8,
    peak: u8,
    last: [i16; 2],
    origin: [i16; 2],
    remainder: [i16; 2],
    moved: bool,
    drag: bool,
    blocked: bool,
    palm: bool,
}

#[derive(Debug, Default)]
pub(super) struct Pad {
    stick: bool,
    stick_buttons: u8,
    buttons: u8,
    reported: u8,
    packet: [u8; 6],
    used: usize,
    last_byte: u64,
    contact: Option<Contact>,
    last_tap: Option<u64>,
    pending: Option<PointerEvent>,
    lost: bool,
}

fn pointer(dx: i16, dy: i16, wheel: i8, buttons: u8) -> PointerEvent {
    PointerEvent {
        dx,
        dy,
        wheel,
        buttons,
        x_overflow: false,
        y_overflow: false,
    }
}

impl Pad {
    pub(super) fn new(stick: bool) -> Self {
        Self {
            stick,
            ..Self::default()
        }
    }

    pub(super) fn pending(&mut self) -> Option<PointerEvent> {
        let p = self.pending.take()?;
        self.reported = p.buttons;
        Some(p)
    }

    fn emit(&mut self, mut p: PointerEvent) -> Option<Event> {
        p.buttons |= self.buttons | self.stick_buttons;
        if self.contact.as_ref().is_some_and(|c| c.drag) {
            p.buttons |= 1;
        }
        if p.buttons == self.reported && p.dx == 0 && p.dy == 0 && p.wheel == 0 {
            return None;
        }
        self.reported = p.buttons;
        Some(Event::Pointer(p))
    }

    fn cancel(&mut self) -> Option<Event> {
        self.lost = true;
        self.contact = None;
        self.last_tap = None;
        self.used = 0;
        self.buttons = 0;
        self.emit(pointer(0, 0, 0, 0))
    }

    pub(super) fn feed(
        &mut self,
        status: u8,
        byte: u8,
        ms: u64,
        mouse: &mut mouse::Decoder,
    ) -> Option<Event> {
        // Active multiplexing repurposes bits 7:6 as the port number.
        match status >> 6 {
            0 if self.stick => {
                if status & 4 != 0 {
                    mouse.reset_packet();
                    self.stick_buttons = 0;
                    return self.emit(pointer(0, 0, 0, 0));
                }
                let p = mouse.feed(byte)?;
                self.stick_buttons = p.buttons;
                if p.buttons != 0 || p.dx != 0 || p.dy != 0 {
                    self.last_tap = None;
                    if let Some(c) = &mut self.contact {
                        c.blocked = true;
                        c.drag = false;
                    }
                }
                return self.emit(p);
            }
            3 => {}
            _ => return None,
        }
        if status & 4 != 0 {
            return self.cancel();
        }
        let gap = ms.wrapping_sub(self.last_byte);
        self.last_byte = ms;
        let mut release = None;
        if (self.used != 0 && gap > 40) || (self.used == 3 && byte & 0xc8 != 0xc0) {
            release = self.cancel();
        }
        if self.used == 0 && byte & 0xc8 != 0x80 {
            return release;
        }
        self.packet[self.used] = byte;
        self.used += 1;
        if self.used != 6 {
            return release;
        }
        self.used = 0;
        let [a, b, pressure, d, x, y] = self.packet;
        let width = ((a >> 2) & 12) | ((a >> 1) & 2) | ((d >> 2) & 1);
        // No extended W or pass-through reports were requested.
        if matches!(width, 2 | 3) || (a ^ d) & 3 != 0 {
            return self.cancel();
        }
        let pos = [
            i16::from(x) | (i16::from(b & 15) << 8) | (i16::from(d & 16) << 8),
            i16::from(y) | (i16::from(b >> 4) << 8) | (i16::from(d & 32) << 7),
        ];
        self.buttons = a & 3;
        self.sample(pos, pressure, width, ms)
    }

    fn sample(&mut self, pos: [i16; 2], z: u8, width: u8, ms: u64) -> Option<Event> {
        let pressed = self.buttons | self.stick_buttons != 0;
        let mut p = pointer(0, 0, 0, 0);
        if pressed {
            self.last_tap = None;
        }
        // Separate touch and release thresholds prevent pressure jitter
        // from turning one stroke into a sequence of taps.
        if z < 20 {
            self.lost = false;
            if let Some(c) = self.contact.take() {
                self.last_tap = None;
                if !pressed && !c.blocked && !c.moved && ms.wrapping_sub(c.start) <= TAP_MS {
                    p.buttons = 1 << (c.peak - 1);
                    self.pending = Some(pointer(0, 0, 0, 0));
                    if c.peak == 1 {
                        self.last_tap = Some(ms);
                    }
                }
            }
            return self.emit(p);
        }
        if z < 30 && self.contact.is_none() {
            return self.emit(p);
        }
        let count = match width {
            0 => 2,
            1 => 3,
            _ => 1,
        };
        let c = self.contact.get_or_insert_with(|| Contact {
            blocked: self.lost,
            start: ms,
            origin: pos,
            last: pos,
            fingers: count,
            peak: count,
            ..Contact::default()
        });
        if width >= 12 {
            // Suppress the whole stroke, even if a palm narrows on lift.
            c.blocked = true;
            c.drag = false;
            c.palm = true;
        }
        if pressed {
            c.blocked = true;
            c.drag = false;
        }
        if count != c.fingers {
            c.fingers = count;
            c.peak = c.peak.max(count);
            c.drag = false;
            c.origin = pos;
            c.last = pos;
            c.remainder = [0; 2];
            return self.emit(p);
        }
        if c.palm || c.peak != count {
            return self.emit(p);
        }
        let [dx, dy] = [pos[0] - c.last[0], pos[1] - c.last[1]];
        c.last = pos;
        if dx.abs().max(dy.abs()) > 800 {
            c.blocked = true;
            c.drag = false;
            c.origin = pos;
            c.remainder = [0; 2];
            return self.emit(p);
        }
        let was_dragging = c.drag;
        if !c.moved {
            let travel = (pos[0] - c.origin[0])
                .abs()
                .max((pos[1] - c.origin[1]).abs());
            if travel < SLOP && !pressed && (travel < 12 || ms.wrapping_sub(c.start) <= TAP_MS) {
                return self.emit(p);
            }
            // Preserve slow travel accumulated inside the tap dead zone.
            c.remainder = [c.last[0] - c.origin[0] - dx, c.last[1] - c.origin[1] - dy];
            c.moved = true;
            c.drag = count == 1
                && !c.blocked
                && self
                    .last_tap
                    .take()
                    .is_some_and(|t| c.start.wrapping_sub(t) <= DRAG_MS);
        }
        if count == 1 {
            for (i, delta) in [dx, dy].into_iter().enumerate() {
                c.remainder[i] += delta;
                let step = c.remainder[i] / 4;
                c.remainder[i] %= 4;
                if i == 0 {
                    p.dx = step;
                } else {
                    p.dy = step;
                }
            }
        } else if count == 2 && !pressed {
            c.remainder[1] += dy;
            p.wheel = (c.remainder[1] / DETENT) as i8;
            c.remainder[1] %= DETENT;
        }
        if c.drag && !was_dragging {
            // Press at the original pointer location before the first move.
            p.buttons = 1;
            self.pending = Some(p);
            return self.emit(pointer(0, 0, 0, 1));
        }
        self.emit(p)
    }
}

#[cfg(test)]
mod tests;
