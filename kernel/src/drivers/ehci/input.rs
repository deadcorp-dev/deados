//! Periodic interrupt IN. Relink only with the schedule stopped, preserving
//! each surviving hardware overlay and its data toggle.
use super::*;
use deados_kernel::drivers::input::{Channel, Event};

// Keep only the selected interfaces. A receiver can be running its
// keyboard while its mouse waits for the current pointer to disconnect.
#[derive(Clone, Copy)]
pub(super) struct Standby {
    dev: Device,
    configuration: Option<u8>,
    waiting: [Option<usb::HidEndpoint>; 2],
    report_bytes: u16,
}

impl Standby {
    pub(super) fn new(dev: Device, config: &usb::Configuration) -> Option<Self> {
        let plan = config.hid_plan(dev.route.speed, [true; 2])?;
        let mut waiting = [None; 2];
        for entry in &plan.endpoints[..plan.count] {
            if let Some(i) = entry.channel {
                waiting[i] = Some(*entry);
            }
        }
        let report_bytes = waiting[1]
            .and_then(|mouse| {
                config.interfaces[..config.count]
                    .iter()
                    .find(|i| i.number == mouse.interface)
            })
            .and_then(|i| i.report_bytes)
            .unwrap_or(0);
        Some(Self {
            dev,
            configuration: Some(config.value),
            waiting,
            report_bytes,
        })
    }
}

pub(super) struct Stream {
    root: u64,
    pub(super) address: u8,
    queued: bool,
    head: usize,
    words: [u32; 2],
    stride: usize,
    bytes: usize,
    active: usize,
    report: Option<hid::MouseReport>,
}

impl Stream {
    fn new(
        dev: Device,
        entry: usb::HidEndpoint,
        index: usize,
        report: Option<hid::MouseReport>,
    ) -> Self {
        Self::interrupt(dev, entry.endpoint, INPUT + index * 256, index, report)
    }
    pub(super) fn interrupt(
        dev: Device,
        ep: usb::InterruptEndpoint,
        head: usize,
        index: usize,
        report: Option<hid::MouseReport>,
    ) -> Self {
        let exponent = ep
            .interval_exponent(dev.route.speed)
            .expect("validated interval");
        let (stride, masks) = dev.route.period(exponent, index);
        Self {
            root: dev.root,
            address: dev.address,
            queued: false,
            head,
            words: dev.route.head(dev.address, ep.address, ep.packet, masks),
            stride,
            bytes: usize::from(ep.packet),
            active: head + 64,
            report,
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
    pub(super) fn poll(&mut self, d: &Dma, out: &mut [u8; 64]) -> Result<Option<usize>> {
        if !self.queued {
            return Err("EHCI interrupt not scheduled");
        }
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
    fn probe_mouse(
        &self,
        dev: Device,
        entry: usb::HidEndpoint,
        len: u16,
    ) -> Result<Option<hid::MouseReport>> {
        let mut bytes = [0; 256];
        let packet = usize::from(entry.endpoint.packet);
        if packet < 4 || !(1..=bytes.len()).contains(&usize::from(len)) {
            return Ok(None);
        }
        let [lo, hi] = len.to_le_bytes();
        let data = &mut bytes[..usize::from(len)];
        let request = [0x81, 6, 0, 0x22, entry.interface, 0, lo, hi];
        if self.try_control(dev, request, data)? != Some(data.len()) {
            return Ok(None);
        }
        Ok(hid::MouseReport::parse(data, packet))
    }

    pub(super) fn claim_input(&mut self, mut candidate: Standby) -> Result<()> {
        let dev = candidate.dev;
        let mut ready = [None, None];
        for (i, pending) in candidate.waiting.iter_mut().enumerate() {
            if self.streams[i].is_some() {
                continue;
            }
            let Some(entry) = pending.take() else {
                continue;
            };
            // SET_CONFIGURATION resets all endpoint toggles. Issue it only
            // once, even when the second interface is promoted much later.
            if let Some(value) = candidate.configuration.take() {
                self.control(dev, [0, 9, value, 0, 0, 0, 0, 0], &mut [])?;
            }
            let report = if i == 1 {
                self.probe_mouse(dev, entry, candidate.report_bytes)?
            } else {
                None
            };
            let protocol = u8::from(report.is_some());
            self.control(
                dev,
                [0x21, 11, protocol, 0, entry.interface, 0, 0, 0],
                &mut [],
            )?;
            ready[i] = Some(Stream::new(dev, entry, i, report));
        }
        // Publish the new streams only after all interface requests succeeded.
        // The schedule builder initializes their DMA after stopping the list.
        for (i, stream) in ready.into_iter().enumerate() {
            if let Some(stream) = stream {
                let address = dev.address;
                if i == 0 {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: EHCI keyboard ready addr={address}"
                    );
                } else {
                    let wheel = stream.report.is_some();
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: EHCI mouse ready addr={address} wheel={wheel}"
                    );
                }
                self.streams[i] = Some(stream);
            }
        }
        if candidate.waiting.iter().any(Option::is_some) {
            self.standby[usize::from(dev.address - 1)] = Some(candidate);
        }
        Ok(())
    }

    pub(super) fn promote(&mut self) {
        for slot in 0..self.standby.len() {
            if self.async_failed.get() || self.streams.iter().all(Option::is_some) {
                break;
            }
            let Some(candidate) = self.standby[slot] else {
                continue;
            };
            if !(0..2).any(|i| self.streams[i].is_none() && candidate.waiting[i].is_some()) {
                continue;
            }
            self.standby[slot] = None;
            if self.read(candidate.dev.root) & 0x2017 != 5 {
                continue;
            }
            if let Err(reason) = self.claim_input(candidate) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: EHCI standby failed addr={} {reason}",
                    candidate.dev.address
                );
            }
        }
    }

    pub(crate) fn has_wheel(&self) -> bool {
        self.streams[1].as_ref().is_some_and(|s| s.report.is_some())
    }

    pub(super) fn periodic(&mut self) -> Result<()> {
        if let Err(reason) = self.relink() {
            // Schedule ownership is uncertain. Keep the DMA pinned and
            // never poll or rearm a possibly stale descriptor after timeout.
            self.hot.failed = true;
            for (i, stream) in self.streams.iter_mut().enumerate() {
                if stream.take().is_some() {
                    self.hot.lost |= 1 << i;
                }
            }
            self.keyboard = hid::Keyboard::default();
            return Err(reason);
        }
        Ok(())
    }

    fn relink(&mut self) -> Result<()> {
        let run = RUN | (self.read(0) & ASYNC);
        if self.read(0) & PERIODIC != 0 {
            self.write(0, run);
        }
        // A previous stop may have cleared PSE without returning ownership.
        if !self.wait(100, || self.read(4) & (1 << 14) == 0) {
            return Err("EHCI periodic stop");
        }
        fence(Ordering::Acquire);
        for i in 0..1024 {
            self.dma.write(i * 4, 1);
        }
        let [keyboard, mouse] = self.streams.each_mut().map(Option::as_mut);
        let status = self.ethernet.as_mut().map(|p| &mut p.notify);
        let radio = self.bluetooth.as_mut().map(|p| &mut p.notify);
        let mut order = [keyboard, mouse, status, radio];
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
        if self.link_camera() || link != 1 {
            fence(Ordering::Release);
            self.write(0, run | PERIODIC);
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
        if !self.hot.failed && !self.async_failed.get() && self.read(4) & (HALT | HSE) == 0 {
            self.promote();
            if let Err(reason) = self.periodic() {
                // This call reports the original channel loss below.
                self.hot.lost &= !(1 << i);
                let _ = writeln!(Serial::emergency(), "deados: EHCI hotplug stopped {reason}");
            }
        }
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
            // Hub enumeration can fail after selecting a channel but
            // before its new queue has been linked.
            if !s.queued
                || self.regs.read(self.op + s.root) & 0x2017 != 5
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
                    hid::mouse(&data[..size], s.report)
                        .map_or_else(|| self.lost(i), Event::Pointer),
                );
            }
        }
        self.keyboard.repeat(now).map(Event::Key)
    }
}
