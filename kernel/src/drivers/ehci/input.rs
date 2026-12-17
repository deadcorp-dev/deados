//! Periodic interrupt IN. Relink only with the schedule stopped, preserving
//! each surviving hardware overlay and its data toggle.
use super::*;
use deados_kernel::drivers::input::{Channel, Event};

pub(super) struct Stream {
    root: u64,
    pub(super) address: u8,
    queued: bool,
    head: usize,
    words: [u32; 2],
    stride: usize,
    bytes: usize,
    active: usize,
}

impl Stream {
    pub(super) fn new(dev: Device, entry: usb::HidEndpoint, index: usize) -> Self {
        let ep = entry.endpoint;
        let head = INPUT + index * 256;
        let (stride, masks) = dev.route.period(entry.interval, index);
        Self {
            root: dev.root,
            address: dev.address,
            queued: false,
            head,
            words: dev.route.head(dev.address, ep.address, ep.packet, masks),
            stride,
            bytes: usize::from(ep.packet),
            active: head + 64,
        }
    }
    fn tail(&self) -> usize {
        if self.active == self.head + 64 {
            self.head + 128
        } else {
            self.head + 64
        }
    }
    fn arm(&self, d: &Dma) {
        d.td(
            self.active,
            d.bus(self.tail()),
            self.head + 192,
            wire::token(self.bytes, wire::IN | wire::IOC),
        );
    }
    fn poll(&mut self, d: &Dma, out: &mut [u8; 64]) -> Result<Option<usize>> {
        let token = d.read(self.active + 8);
        if token & wire::ACTIVE != 0 {
            return Ok(None);
        }
        fence(Ordering::Acquire);
        let len = wire::transferred(self.bytes, token).ok_or("EHCI interrupt transfer")?;
        d.copy(self.head + 192, &mut out[..len]);
        // The retired qTD becomes the new inactive tail. Publish its
        // predecessor last, without ever touching a live overlay.
        self.active = self.tail();
        self.arm(d);
        Ok(Some(len))
    }
}

impl Controller {
    pub(super) fn periodic(&mut self) -> Result<()> {
        if self.read(0) & PERIODIC != 0 {
            self.write(0, RUN);
            if !self.wait(100, || self.read(4) & (1 << 14) == 0) {
                return Err("EHCI periodic stop");
            }
        }
        for i in 0..1024 {
            self.dma.write(i * 4, 1);
        }
        let mut order = self.streams.each_mut().map(Option::as_mut);
        order.sort_unstable_by_key(|s| s.as_ref().map_or(usize::MAX, |s| s.stride));
        let d = &self.dma;
        let mut link = 1;
        // Intervals are powers of two. A slower queue always links to
        // the faster queue, and both are due in every shared frame.
        for s in order.into_iter().flatten() {
            if s.queued {
                d.write(s.head, link);
            } else {
                d.write(s.tail() + 8, 0);
                s.arm(d);
                d.head(s.head, link, s.words, s.active);
                s.queued = true;
            }
            link = d.bus(s.head) | 2;
            for frame in (0..1024).step_by(s.stride) {
                d.write(frame * 4, link);
            }
        }
        if link != 1 {
            fence(Ordering::Release);
            self.write(0, RUN | PERIODIC);
            if !self.wait(100, || self.read(4) & (1 << 14) != 0) {
                return Err("EHCI periodic start");
            }
        }
        Ok(())
    }
    pub(crate) fn channels(&self) -> (bool, bool) {
        (self.streams[0].is_some(), self.streams[1].is_some())
    }
    fn lost(&mut self, i: usize) -> Event {
        self.streams[i] = None;
        if i == 0 {
            self.keyboard = hid::Keyboard::default();
            Event::Lost(Channel::Keyboard)
        } else {
            Event::Lost(Channel::Mouse)
        }
    }
    pub(crate) fn next(&mut self, now: u64) -> Option<Event> {
        self.poll_ports(now);
        if self.hot.lost != 0 {
            let i = self.hot.lost.trailing_zeros();
            self.hot.lost &= !(1 << i);
            return Some(Event::Lost(if i == 0 {
                Channel::Keyboard
            } else {
                Channel::Mouse
            }));
        }
        if let Some(key) = self.keyboard.pending() {
            return Some(Event::Key(key));
        }
        for i in 0..2 {
            let Some(s) = self.streams[i].as_mut() else {
                continue;
            };
            if self.regs.read(self.op + s.root) & 0x2015 != 5
                || self.regs.read(self.op + 4) & (HALT | HSE) != 0
            {
                return Some(self.lost(i));
            }
            let mut data = [0; 64];
            let size = match s.poll(&self.dma, &mut data) {
                Ok(None) => continue,
                Ok(Some(n)) => n,
                Err(_) => return Some(self.lost(i)),
            };
            if i == 0 {
                if size != 8 {
                    return Some(self.lost(i));
                }
                self.keyboard.report(data[..8].try_into().unwrap(), now);
                if let Some(key) = self.keyboard.pending() {
                    return Some(Event::Key(key));
                }
            } else {
                return Some(
                    hid::mouse(&data[..size], None).map_or_else(|| self.lost(i), Event::Pointer),
                );
            }
        }
        self.keyboard.repeat(now).map(Event::Key)
    }
}
