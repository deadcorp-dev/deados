//! USB 2.0 discovery (chapters 9 and 11). Reset one port at
//! a time so only one device can respond to the default address.
use super::*;
use hotplug::Port;

impl Controller {
    pub(super) fn roots(&mut self, ports: u32) -> Result<()> {
        let count = u64::from(ports & 15);
        let power = if ports & 16 != 0 { 1 << 12 } else { 0 };
        self.hot.roots = count as u8;
        self.hot.power = power;
        if power != 0 {
            for i in 0..count {
                self.write(0x44 + 4 * i, power);
            }
        }
        self.delay(100);
        for i in 0..count {
            let root = 0x44 + 4 * i;
            let initial = self.read(root);
            if initial & 2 != 0 {
                self.write(root, power | 2 | (initial & 4));
            }
            if initial & 0x2011 != 1 {
                continue;
            }
            self.root_attach(root)?;
        }
        Ok(())
    }

    pub(super) fn root_attach(&mut self, root: u64) -> Result<()> {
        let power = self.hot.power;
        self.write(root, power | 1 << 8);
        self.delay(55);
        self.write(root, power);
        if !self.wait(100, || self.read(root) & (1 << 8) == 0) {
            return Err("EHCI port reset");
        }
        self.delay(10);
        if self.read(root) & 0x2017 == 5 {
            self.enumerate(Port::root(root), Route::ROOT, 0)?;
        }
        Ok(())
    }

    pub(super) fn enumerate(&mut self, source: Port, route: Route, depth: u8) -> Result<()> {
        let root = source.root;
        let slot = self
            .hot
            .ports
            .iter()
            .position(Option::is_none)
            .ok_or("EHCI address budget")?;
        let mut dev = Device {
            root,
            route,
            address: 0,
            packet: if route.speed == 3 { 64 } else { 8 },
        };
        let mut descriptor = [0; 18];
        self.control(dev, [0x80, 6, 0, 1, 0, 0, 8, 0], &mut descriptor[..8])?;
        dev.packet = usb::packet_size(route.speed, &descriptor)?;
        let address = slot as u8 + 1;
        self.control(dev, [0, 5, address, 0, 0, 0, 0, 0], &mut [])?;
        self.delay(2);
        self.hot.ports[slot] = Some(source);
        self.hot.generation = self
            .hot
            .generation
            .checked_add(1)
            .ok_or("EHCI generation exhausted")?;
        dev.address = address;
        self.control(dev, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut descriptor)?;
        if usb::packet_size(route.speed, &descriptor)? != dev.packet {
            return Err("EHCI changed EP0");
        }
        let vendor = u16::from_le_bytes([descriptor[8], descriptor[9]]);
        let product = u16::from_le_bytes([descriptor[10], descriptor[11]]);
        let _ = writeln!(
            Serial::emergency(),
            "deados: EHCI addr={address} speed={} depth={depth} {vendor:04x}:{product:04x}",
            route.speed
        );
        // Keep unsupported devices addressed and unconfigured, including
        // cameras whose first configuration exceeds our descriptor budget.
        let Some((config, storage)) = self.configuration(dev)? else {
            return Ok(());
        };
        let set = [0, 9, config.value, 0, 0, 0, 0, 0];
        let first = config.interfaces[0];
        if route.speed == 3
            && depth < 2
            && config.count == 1
            && first.class == 9
            && first.subclass == 0
            && first.protocol == 0
            && first.endpoints == 1
            && let Some(ep) = first.interrupt_in
        {
            self.control(dev, set, &mut [])?;
            let mut prefix = [0; 7];
            self.control(dev, [0xa0, 6, 0, 0x29, 0, 0, 7, 0], &mut prefix)?;
            if let Some(hub) = usb::Hub::parse(prefix, 3, ep.packet) {
                self.hot.hubs[slot] = Some((dev, hub, depth));
                self.hub(dev, hub, depth)?;
            }
        } else if let Some(plan) = storage {
            // Defer configuration and media probes to the storage owner.
            // A missing medium must not prevent HID enumeration.
            if let Some(slot) = self.drives.iter_mut().find(|d| d.is_none()) {
                *slot = Some(storage::Drive::new(
                    dev,
                    config.value,
                    plan,
                    self.hot.generation,
                ));
            }
        } else if let Some(plan) =
            config.hid_plan(route.speed, self.streams.each_ref().map(Option::is_none))
        {
            self.control(dev, set, &mut [])?;
            for entry in &plan.endpoints[..plan.count] {
                if let Some(i) = entry.channel {
                    self.control(dev, [0x21, 11, 0, 0, entry.interface, 0, 0, 0], &mut [])?;
                    self.streams[i] = Some(input::Stream::new(dev, *entry, i));
                }
            }
        }
        Ok(())
    }

    fn configuration(
        &self,
        dev: Device,
    ) -> Result<Option<(usb::Configuration, Option<storage::Plan>)>> {
        let mut bytes = [0; usb::CONFIG_BYTES];
        self.control(dev, [0x80, 6, 0, 2, 0, 0, 9, 0], &mut bytes[..9])?;
        let Ok(len) = usb::config_size(&bytes[..9]) else {
            return Ok(None);
        };
        let [lo, hi] = (len as u16).to_le_bytes();
        self.control(dev, [0x80, 6, 0, 2, 0, 0, lo, hi], &mut bytes[..len])?;
        let bytes = &bytes[..len];
        Ok(usb::configuration(bytes).ok().map(|config| {
            let storage = if dev.route.speed == 3 {
                storage::Plan::parse(bytes, 3)
            } else {
                None
            };
            (config, storage)
        }))
    }

    pub(super) fn port_status(&self, dev: Device, port: u8) -> Result<u32> {
        let mut bytes = [0; 4];
        self.control(dev, usb::port_status_request(port), &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn hub(&mut self, dev: Device, hub: usb::Hub, depth: u8) -> Result<()> {
        for port in 1..=hub.ports {
            self.control(dev, usb::port_feature(port, 8, true), &mut [])?;
        }
        self.delay(hub.power_ms + 100);
        for port in 1..=hub.ports {
            let initial = self.port_status(dev, port)?;
            if initial & 0x119 != 0x101 {
                continue;
            }
            self.hub_attach(dev, hub, depth, port, initial)?;
        }
        Ok(())
    }

    pub(super) fn hub_attach(
        &mut self,
        dev: Device,
        hub: usb::Hub,
        depth: u8,
        port: u8,
        initial: u32,
    ) -> Result<()> {
        for change in 16..=20 {
            if initial & (1 << change) != 0 {
                self.control(dev, usb::port_feature(port, change, false), &mut [])?;
            }
        }
        self.control(dev, usb::port_feature(port, 4, true), &mut [])?;
        let mut status = 0;
        for _ in 0..25 {
            self.delay(10);
            status = self.port_status(dev, port)?;
            if status & (1 << 20) != 0 && status & 16 == 0 {
                break;
            }
        }
        if status & (1 << 20) == 0 {
            return Err("EHCI hub port reset");
        }
        self.control(dev, usb::port_feature(port, 20, false), &mut [])?;
        self.delay(10);
        let status = self.port_status(dev, port)?;
        let child = Route::child(hub, dev.address, port, status).ok_or("EHCI unstable hub port")?;
        self.enumerate(
            Port {
                root: dev.root,
                parent: dev.address,
                port,
            },
            child,
            depth + 1,
        )
    }
}
