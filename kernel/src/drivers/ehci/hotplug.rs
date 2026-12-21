//! EHCI port changes on the desktop BSP. One connection is debounced at
//! a time so two devices can never be reset into address zero together.
use super::*;
pub(super) use wire::Port;

#[derive(Clone, Copy)]
enum Stage {
    Debounce,
    RootReset,
    RootRecovery,
}

#[derive(Default)]
pub(super) struct Topology {
    pub ports: [Option<Port>; 32],
    pub hubs: [Option<(Device, usb::Hub, u8)>; 32],
    pub generation: u64,
    pub roots: u8,
    pub power: u32,
    pub lost: u8,
    next: u64,
    hub_index: usize,
    hub_port: u8,
    pending: Option<(Port, u64, Stage)>,
    rescan: bool,
    pub(super) failed: bool,
}

impl Controller {
    pub(super) fn poll_ports(&mut self, now: u64) {
        if self.hot.failed || now < self.hot.next || self.async_failed.get() {
            return;
        }
        self.hot.next = now.saturating_add(20);
        if let Err(reason) = self.changed(now) {
            // A failed reset or early address transfer can leave a device
            // responding at address zero. Do not reset another port.
            self.hot.failed = true;
            let _ = writeln!(Serial::emergency(), "deados: EHCI hotplug stopped {reason}");
        }
    }

    fn changed(&mut self, now: u64) -> Result<()> {
        // Acknowledge PCD first. A concurrent change will set it again.
        if self.read(4) & 4 != 0 {
            self.write(4, 4);
            self.hot.rescan = true;
        }
        if self.hot.rescan {
            self.hot.rescan = false;
            for i in 0..self.hot.roots {
                let root = 0x44 + 4 * u64::from(i);
                let status = self.read(root);
                if status & 2 == 0 {
                    continue;
                }
                let source = Port::root(root);
                if status & 1 != 0 && self.hot.pending.is_some_and(|(p, _, _)| p != source) {
                    self.hot.rescan = true;
                    continue;
                }
                self.write(root, self.hot.power | 2 | (status & 4));
                self.detach(source)?;
                if status & 0x2011 == 1 {
                    self.hot.pending = Some((source, now.saturating_add(100), Stage::Debounce));
                }
            }
        }
        // Recheck the connection after a stable 100 ms interval.
        if let Some((source, deadline, stage)) = self.hot.pending {
            if now < deadline {
                return Ok(());
            }
            self.hot.pending = None;
            if source.parent == 0 {
                // Keep the desktop responsive during root reset and recovery.
                // PORTSC reset is software-terminated, unlike a hub reset.
                let root = source.root;
                match stage {
                    Stage::Debounce => {
                        if self.read(root) & 0x2013 != 1 {
                            return Ok(());
                        }
                        self.write(root, self.hot.power | 1 << 8);
                        self.hot.pending = Some((source, now.saturating_add(55), Stage::RootReset));
                        return Ok(());
                    }
                    Stage::RootReset => {
                        self.write(root, self.hot.power);
                        self.hot.pending =
                            Some((source, now.saturating_add(10), Stage::RootRecovery));
                        return Ok(());
                    }
                    Stage::RootRecovery => {
                        let status = self.read(root);
                        if status & 0x100 != 0 {
                            return Err("EHCI root reset timeout");
                        }
                        if status & 0x2017 != 5 {
                            return Ok(());
                        }
                        self.enumerate(source, Route::ROOT, 0)?;
                    }
                }
            } else {
                let Some((dev, hub, depth)) = self.hot.hubs[usize::from(source.parent - 1)] else {
                    return Ok(());
                };
                let status = match self.port_status(dev, source.port) {
                    Ok(status) => status,
                    Err(reason) => return self.hub_error(dev, reason),
                };
                if status & 0x10119 != 0x101 {
                    return Ok(());
                }
                if let Err(reason) = self.hub_attach(dev, hub, depth, source.port, status) {
                    return self.hub_error(dev, reason);
                }
            }
            self.periodic()?;
            let (keyboard, mouse) = self.channels();
            let _ = writeln!(
                Serial::emergency(),
                "deados: EHCI attached generation={} keyboard={keyboard} mouse={mouse}",
                self.hot.generation
            );
            return Ok(());
        }
        // One downstream GET_STATUS per tick, including the second tier.
        for _ in 0..self.hot.hubs.len() {
            let idx = self.hot.hub_index;
            if let Some((dev, hub, _)) = self.hot.hubs[idx]
                && self.hot.hub_port < hub.ports
            {
                self.hot.hub_port += 1;
                let port = self.hot.hub_port;
                let status = match self.port_status(dev, port) {
                    Ok(status) => status,
                    Err(reason) => return self.hub_error(dev, reason),
                };
                if status & (1 << 16) != 0 {
                    if let Err(reason) =
                        self.control(dev, usb::port_feature(port, 16, false), &mut [])
                    {
                        return self.hub_error(dev, reason);
                    }
                    let source = Port {
                        root: dev.root,
                        parent: dev.address,
                        port,
                    };
                    self.detach(source)?;
                    if status & 0x119 == 0x101 {
                        self.hot.pending = Some((source, now.saturating_add(100), Stage::Debounce));
                    }
                }
                break;
            }
            self.hot.hub_port = 0;
            self.hot.hub_index = (idx + 1) % self.hot.hubs.len();
        }
        Ok(())
    }

    // A hub may disappear before its upstream port comes up for polling.
    // Only retire a branch on confirmed disconnect or connection change.
    // Leave the change bit for the normal debounce and reconnect path.
    fn hub_error(&mut self, dev: Device, reason: &'static str) -> Result<()> {
        if self.async_failed.get() {
            return Err(reason);
        }
        if self.read(dev.root) & 3 != 1 {
            self.hot.rescan = true;
            return self.detach(Port::root(dev.root));
        }
        let source = self.hot.ports[usize::from(dev.address - 1)].ok_or(reason)?;
        if source.parent != 0 {
            let (parent, _, _) = self.hot.hubs[usize::from(source.parent - 1)].ok_or(reason)?;
            if self.port_status(parent, source.port)? & 0x10001 != 1 {
                return self.detach(source);
            }
        }
        Err(reason)
    }

    fn detach(&mut self, source: Port) -> Result<()> {
        let mask = wire::subtree(&self.hot.ports, source);
        let gone = |address: u8| address != 0 && mask & (1 << (address - 1)) != 0;
        if self
            .hot
            .pending
            .is_some_and(|(p, _, _)| p == source || gone(p.parent))
        {
            self.hot.pending = None;
        }
        if mask == 0 {
            return Ok(());
        }
        for i in 0..32 {
            if mask & (1 << i) != 0 {
                self.hot.ports[i] = None;
                self.hot.hubs[i] = None;
                self.standby[i] = None;
            }
        }
        let ethernet = self.ethernet.as_ref().is_some_and(|p| gone(p.notify.address));
        let radio = self.bluetooth.as_ref().is_some_and(|p| gone(p.notify.address));
        if ethernet || radio {
            self.stop_async()?;
            if ethernet {
                self.ethernet = None;
            }
            if radio {
                self.bluetooth = None;
            }
            self.relink_async()?;
        }
        if self.camera.device.is_some_and(|dev| gone(dev.address)) {
            // The address is gone. Unlink iTDs before it can be reused.
            self.camera.detach();
        }
        for d in &mut self.drives {
            if d.is_some_and(|d| gone(d.dev.address)) {
                *d = None;
            }
        }
        for (i, s) in self.streams.iter_mut().enumerate() {
            if s.as_ref().is_some_and(|s| gone(s.address)) {
                *s = None;
                self.hot.lost |= 1 << i;
                if i == 0 {
                    self.keyboard = hid::Keyboard::default();
                }
            }
        }
        // Exclude the entire retired subtree before considering spares.
        // No removed QH may still be linked when an address is reused.
        self.promote();
        self.periodic()?;
        let _ = writeln!(Serial::emergency(), "deados: EHCI detached mask={mask:#x}");
        Ok(())
    }
}
