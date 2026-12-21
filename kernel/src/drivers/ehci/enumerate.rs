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
        // Keep unsupported devices addressed and unconfigured.
        let mut bytes = [0; usb::CONFIG_BYTES];
        let count = if route.speed == 3 && self.ethernet.is_none() {
            descriptor[17].clamp(1, 4)
        } else {
            1
        };
        for index in 0..count {
            let Some(raw) = self.configuration(dev, index, &mut bytes)? else {
                continue;
            };
            if index == 0
                && descriptor[4..7] == [0xe0, 1, 1]
                && self.bluetooth.is_none()
                && let Some(plan) = deados_kernel::drivers::bluetooth::Plan::parse(raw, route.speed)
            {
                self.claim_bluetooth(dev, plan)?;
                return Ok(());
            }
            if index == 0 && route.speed == 3 && (vendor, product) == (0x04f2, 0xb230)
                && self.camera.device.is_none() && deados_kernel::drivers::uvc::supported(raw)
            {
                self.camera.device = Some(dev);
                let _ = writeln!(Serial::emergency(), "deados: HP HD Webcam available");
                return Ok(());
            }
            if route.speed == 3
                && self.ethernet.is_none()
                && let Some(plan) = deados_kernel::drivers::cdc_ecm::Plan::parse(raw)
            {
                if let Err(reason) = self.claim_ethernet(dev, plan) {
                    if self.async_failed.get() {
                        return Err(reason);
                    }
                    let _ = writeln!(Serial::emergency(), "deados: ECM rejected {reason}");
                }
                return Ok(());
            }
            if index == 0
                && let Ok(config) = usb::configuration(raw)
            {
                let storage = (route.speed == 3)
                    .then(|| storage::Plan::parse(raw, 3))
                    .flatten();
                if self.claim_device(dev, depth, config, storage)? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn claim_device(
        &mut self,
        dev: Device,
        depth: u8,
        config: usb::Configuration,
        storage: Option<storage::Plan>,
    ) -> Result<bool> {
        let route = dev.route;
        let slot = usize::from(dev.address - 1);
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
        } else if let Some(candidate) = input::Standby::new(dev, &config) {
            self.claim_input(candidate)?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn configuration<'a>(
        &self,
        dev: Device,
        index: u8,
        bytes: &'a mut [u8; usb::CONFIG_BYTES],
    ) -> Result<Option<&'a [u8]>> {
        if self.try_control(dev, [0x80, 6, index, 2, 0, 0, 9, 0], &mut bytes[..9])? != Some(9) {
            return Ok(None);
        }
        let Ok(len) = usb::config_size(&bytes[..9]) else {
            return Ok(None);
        };
        let [lo, hi] = (len as u16).to_le_bytes();
        let size = self.try_control(dev, [0x80, 6, index, 2, 0, 0, lo, hi], &mut bytes[..len])?;
        Ok((size == Some(len)).then_some(&bytes[..len]))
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
