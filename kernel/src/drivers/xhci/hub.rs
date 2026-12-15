//! One USB 2.0 hub attached directly to the root. All ports are powered
//! together, but resets and address assignment are strictly serialized.
use super::*;

pub(super) struct Hub {
    pub(super) status: Stream,
    descriptor: wire::Hub,
    speed: u8,
    ep: Producer,
    pub(super) pending: Option<(u64, u64)>,
    reading: bool,
    ports: u16,
    port: u8,
    features: u32,
}

impl Hub {
    pub(super) fn configure(
        c: &mut Controller,
        slot: u8,
        device: &Device,
        mut ep: Producer,
    ) -> Result<Option<Self>> {
        let interface = device.config.interfaces[0];
        if device.config.count != 1
            || interface.class != 9
            || interface.subclass != 0
            || interface.endpoints != 1
            || !matches!((device.speed, interface.protocol), (1, 0) | (3, 0 | 1))
        {
            return Ok(None);
        }
        let Some(endpoint) = interface.interrupt_in else {
            return Ok(None);
        };
        let Some(interval) = endpoint.interval_exponent(device.speed) else {
            return Ok(None);
        };

        // xHCI 4.5.2 latches hub parameters on the first Configure Endpoint.
        // This profile needs a hub that supplies the descriptor while addressed.
        let mut prefix = [0; 7];
        c.control_in(slot, &mut ep, [0xa0, 6, 0, 0x29, 0, 0, 7, 0], &mut prefix)?;
        let Some(descriptor) = wire::Hub::parse(prefix, device.speed, endpoint.packet) else {
            let _ = writeln!(
                Serial::emergency(),
                "deados: unsupported hub descriptor {prefix:?}"
            );
            return Ok(None);
        };
        let dci = endpoint.dci();
        let stride = c.layout.stride;
        let dma = &c.dma;
        dma.clear_input();
        dma.write(INPUT + 4, 1 | (1 << dci));
        dma.write(
            INPUT + stride,
            u32::from(dci) << 27 | 1 << 26 | u32::from(device.speed) << 20,
        );
        dma.write(
            INPUT + stride + 4,
            u32::from(descriptor.ports) << 24 | u32::from(device.port) << 16,
        );
        dma.write(INPUT + stride + 8, descriptor.think_time);
        let at = INPUT + (usize::from(dci) + 1) * stride;
        let size = u32::from(endpoint.packet);
        dma.write(at, u32::from(interval) << 16);
        dma.write(at + 4, size << 16 | 7 << 3 | 3 << 1);
        dma.pointer(at + 8, dma.bus(HUB_RING) | 1);
        dma.write(at + 16, (size << 16) | size);
        c.command(Trb::new(12, dma.bus(INPUT), 0, u32::from(slot) << 24))?;
        c.control_out(slot, &mut ep, [0, 9, device.config.value, 0, 0, 0, 0, 0])?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: USB hub slot={slot} ports={} power_ms={}",
            descriptor.ports,
            descriptor.power_ms
        );
        Ok(Some(Self {
            status: Stream {
                slot,
                port: device.port,
                downstream: 0,
                dci,
                packet: usize::from(endpoint.packet),
                base: HUB_RING,
                report: HUB_REPORT,
                depth: 1,
                index: 0,
                cycle: true,
            },
            descriptor,
            speed: device.speed,
            ep,
            pending: None,
            reading: false,
            ports: 0,
            port: 0,
            features: 0,
        }))
    }

    // The hub interrupt endpoint reports one bit per downstream port.
    // Read and acknowledge changes asynchronously. An interrupt may still
    // be queued from our own port reset, so check the current status first.
    pub(super) fn expired(&self, now: u64) -> bool {
        self.pending.is_some_and(|(_, due)| now >= due)
    }

    pub(super) fn event(&mut self, c: &Controller, event: Trb, dci: u8, now: u64) -> Result<u16> {
        let mut changed = 0;
        if let Some((pointer, _)) = self.pending.take() {
            if dci != 1 || event.code() != 1 || event.pointer != pointer || event.control & 4 != 0 {
                return Err("hub control completion");
            }
            if self.reading {
                let status = c.dma.read(DATA);
                self.features = status & 0x001f_0000;
                if self.features != 0 || status & 0x10b != 0x103 {
                    changed = 1 << self.port;
                }
                self.reading = false;
            }
        } else {
            if dci != self.status.dci {
                return Err("hub endpoint");
            }
            let mut bytes = [0; 8];
            let length = self
                .status
                .completed(&c.dma, event, &mut bytes)
                .ok_or("hub interrupt")?;
            self.ports = self.descriptor.changes(&bytes[..length.min(bytes.len())])?;
        }
        let pointer = if self.features != 0 {
            let feature = self.features.trailing_zeros() as u8;
            self.features &= !(1 << feature);
            self.ep.queue(
                &c.dma,
                &wire::control_out(wire::port_feature(self.port, feature, false)),
            )?
        } else if self.ports != 0 {
            self.port = self.ports.trailing_zeros() as u8;
            self.ports &= !(1 << self.port);
            self.reading = true;
            self.ep.queue(
                &c.dma,
                &wire::control_in(wire::port_status_request(self.port), c.dma.bus(DATA)),
            )?
        } else {
            self.status.arm(&c.dma, &c.regs, c.layout);
            return Ok(changed);
        };
        self.pending = Some((pointer, now.saturating_add(1000)));
        fence(Ordering::SeqCst);
        c.regs
            .write(c.layout.doorbells + 4 * u64::from(self.status.slot), 1);
        Ok(changed)
    }

    fn port_status(&mut self, c: &mut Controller, port: u8) -> Result<u32> {
        let mut bytes = [0; 4];
        c.control_in(
            self.status.slot,
            &mut self.ep,
            wire::port_status_request(port),
            &mut bytes,
        )?;
        Ok(u32::from_le_bytes(bytes))
    }

    // A downstream change interrupt may still be in flight when an
    // unrelated device disconnects. Never activate a stale USB address.
    pub(super) fn still_connected(&mut self, c: &mut Controller, device: &Device) -> Result<bool> {
        let port = device.route.downstream;
        let status = self.port_status(c, port)?;
        Ok(self
            .descriptor
            .child(self.status.slot, self.speed, port, status)
            == Some((device.speed, device.route)))
    }

    fn feature(&mut self, c: &mut Controller, port: u8, feature: u8, set: bool) -> Result<()> {
        c.control_out(
            self.status.slot,
            &mut self.ep,
            wire::port_feature(port, feature, set),
        )
    }

    fn acknowledge(&mut self, c: &mut Controller, port: u8, status: u32) -> Result<()> {
        for feature in 16..=20 {
            if status & (1 << feature) != 0 {
                self.feature(c, port, feature, false)?;
            }
        }
        Ok(())
    }

    pub(super) fn scan(&mut self, c: &mut Controller) -> Result<()> {
        let ports = 1..=self.descriptor.ports;
        for port in ports.clone() {
            self.feature(c, port, 8, true)?; // PORT_POWER
        }
        c.wait(self.descriptor.power_ms + 100, || false);
        let mut attached = 0u16;
        for port in ports.clone() {
            let status = self.port_status(c, port)?;
            self.acknowledge(c, port, status)?;
            if status & 0x119 == 0x101 {
                attached |= 1 << port;
            }
        }
        if attached == 0 {
            return Ok(());
        }
        c.wait(100, || false);
        for port in ports {
            if c.count() == usize::from(c.layout.slots) {
                break;
            }
            if attached & (1 << port) == 0 {
                continue;
            }
            self.attach(c, port)?;
        }
        Ok(())
    }

    pub(super) fn attach(&mut self, c: &mut Controller, port: u8) -> Result<()> {
        let status = self.port_status(c, port)?;
        if status & 0x001f_0119 != 0x101 {
            return Ok(());
        }
        self.feature(c, port, 4, true)?; // PORT_RESET
        let start = ticks();
        loop {
            c.wait(10, || false);
            let status = self.port_status(c, port)?;
            // Never assign an address after a connection or over-current
            // change during reset. There may now be a different device.
            if status & 0x0009_0109 != 0x101 {
                return Err("hub unstable during reset");
            }
            if status & (1 << 20) != 0 && status & 0x10 == 0 {
                self.acknowledge(c, port, status)?;
                break;
            }
            if ticks().wrapping_sub(start) >= c.hz / 4 {
                return Err("hub reset timeout");
            }
        }
        c.wait(10, || false);
        let status = self.port_status(c, port)?;
        let Some((speed, route)) =
            self.descriptor
                .child(self.status.slot, self.speed, port, status)
        else {
            return Err("hub port state");
        };
        c.enumerate(self.status.port, speed, route)?;
        if self.port_status(c, port)? != status {
            return Err("hub port changed");
        }
        Ok(())
    }
}
