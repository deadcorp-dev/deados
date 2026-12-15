//! Runtime port changes. Serialize resets and EP0 use on the polling CPU.
//! A synchronous command can temporarily hold a full mouse queue,
//! one keyboard completion and one hub completion.
use super::*;
use deados_kernel::drivers::input::Event;

#[derive(Default)]
pub(super) struct Hotplug {
    roots: u32,
    root_due: [u64; wire::PORTS],
    child_due: [u64; 8],
    deferred: [Option<Trb>; MOUSE_DEPTH + 2],
    removing: u8,
    pub(super) failed: bool,
}

impl Hotplug {
    pub(super) fn defer(&mut self, event: Trb) -> Result<()> {
        if event.slot() != self.removing {
            let entry = self
                .deferred
                .iter_mut()
                .find(|e| e.is_none())
                .ok_or("transfer backlog")?;
            *entry = Some(event);
        }
        Ok(())
    }

    pub(super) fn take_event(&mut self) -> Option<Trb> {
        let event = self.deferred[0]?;
        self.deferred.rotate_left(1);
        self.deferred[MOUSE_DEPTH + 1] = None;
        Some(event)
    }

    pub(super) fn fail(&mut self, reason: &str) {
        if self.failed {
            return;
        }
        // A timed out command may still complete. Keep its DMA pinned and
        // never reuse a slot or the shared control pages until reset.
        self.failed = true;
        let _ = writeln!(Serial::emergency(), "deados: USB hotplug stopped {reason}");
    }
}

impl Controller {
    pub(super) fn port_change(&mut self, event: Trb) {
        let port = (event.pointer >> 24) as u8;
        if (1..=self.layout.ports).contains(&port) {
            self.hot.roots |= 1 << (port - 1);
        }
    }

    // xHCI 4.6.4 and 4.6.9. Drain stopped transfers before releasing
    // the slot. Neither the DCBAA entry nor any ring is reusable earlier.
    pub(super) fn release_slot(&mut self, index: usize) -> Result<()> {
        let slot = (index + 1) as u8;
        self.hot.removing = slot;
        let flags = u32::from(slot) << 24;
        let output = OUTPUT + index * PAGE;
        for dci in 1..=31 {
            let state = self.dma.read(output + dci * self.layout.stride) & 7;
            let command = match state {
                0 | 3 => continue,
                1 => 15, // Stop Endpoint
                2 => 14, // Reset Endpoint (halted to stopped)
                _ => return Err("endpoint state"),
            };
            self.command(Trb::new(command, 0, 0, flags | (dci as u32) << 16))?;
        }
        self.command(Trb::new(10, 0, 0, flags))?;
        self.dma.pointer(DCBAA + 8 * usize::from(slot), 0);
        for at in [output, RINGS + index * PAGE, ENDPOINT_PAGES + index * PAGE] {
            // SAFETY: Disable Slot completed and each page belongs only to this slot.
            unsafe { core::ptr::write_bytes(self.dma.word(at), 0, PAGE / 4) };
        }
        self.devices[index] = None;
        self.hot.removing = 0;
        let pending = core::mem::take(&mut self.hot.deferred);
        for event in pending.into_iter().flatten().filter(|e| e.slot() != slot) {
            self.hot.defer(event)?;
        }
        let _ = writeln!(Serial::emergency(), "deados: USB released slot={slot}");
        Ok(())
    }

    fn detach(&mut self, root: u8, mask: u16) -> Option<Event> {
        let loss = self.retire(root, mask);
        let hub = mask & 1 != 0 && self.hub.as_ref().is_some_and(|h| h.status.port == root);
        if hub {
            self.hub = None;
            self.hot.child_due.fill(0);
            let _ = writeln!(
                Serial::emergency(),
                "deados: USB hub disconnected root={root}"
            );
        }
        // Release children before their parent, regardless of slot order.
        for child in [true, false] {
            for index in 0..SLOTS {
                let Some(device) = &self.devices[index] else {
                    continue;
                };
                let port = device.route.downstream;
                if device.port == root && (port != 0) == child && mask & (1 << port) != 0 {
                    if self.hot.failed {
                        return loss;
                    }
                    if let Err(reason) = self.release_slot(index) {
                        self.hot.fail(reason);
                        return loss;
                    }
                }
            }
        }
        if hub && !self.hot.failed {
            // SAFETY: the only configured hub was successfully disabled.
            unsafe { core::ptr::write_bytes(self.dma.word(HUB_RING), 0, RING_BYTES / 4) };
        }
        loss
    }

    pub(super) fn stop_hub(&mut self, root: u8, reason: &str) -> Option<Event> {
        let _ = writeln!(Serial::emergency(), "deados: USB hub stopped {reason}");
        self.detach(root, u16::MAX)
    }

    pub(super) fn child_change(&mut self, root: u8, mask: u16, now: u64) -> Option<Event> {
        for (i, due) in self.hot.child_due.iter_mut().enumerate() {
            if mask & (2 << i) != 0 {
                *due = now.saturating_add(100);
            }
        }
        self.detach(root, mask)
    }

    pub(super) fn service_ports(&mut self, now: u64) -> Option<Event> {
        if self.hot.roots != 0 {
            let index = self.hot.roots.trailing_zeros() as usize;
            self.hot.roots &= !(1 << index);
            let port = (index + 1) as u8;
            let at = self.port(port);
            let status = self.regs.read(at);
            // Preserve power, acknowledge changes, never echo PED.
            self.regs.write(at, status & 0xfe_0200);
            if status & (1 << 17) != 0 || status & 3 != 3 {
                self.hot.root_due[index] = if status & 0x209 == 0x201 {
                    now.saturating_add(100)
                } else {
                    0
                };
                return self.detach(port, u16::MAX);
            }
            return None;
        }
        if self.hot.failed {
            // Hub polling also issues EP0 commands using the shared DATA page.
            return self.detach(self.hub.as_ref()?.status.port, u16::MAX);
        }
        if let Some(hub) = &self.hub
            && hub.pending.is_some()
        {
            if hub.expired(now) {
                return self.stop_hub(hub.status.port, "control timeout");
            }
            return None; // Hub GET_STATUS owns DATA.
        }
        // Finish processing removals and any pending hub requests first.
        // Already addressed devices can take over even at the slot limit.
        self.claim_spares();
        if self.hot.failed || self.hot.roots != 0 || self.count() >= usize::from(self.layout.slots)
        {
            return None;
        }
        let due = |deadline: &u64| *deadline != 0 && now >= *deadline;
        let root = self.hot.root_due.iter().position(due);
        let child = self.hot.child_due.iter().position(due);
        if root.is_none() && child.is_none() {
            return None;
        }
        let mut existing = 0;
        for (i, device) in self.devices.iter().enumerate() {
            if device.is_some() {
                existing |= 2 << i;
            }
        }
        let (port, mask, result) = if let Some(i) = root {
            self.hot.root_due[i] = 0;
            let port = (i + 1) as u8;
            (port, u16::MAX, self.attach_root(port))
        } else {
            let i = child?;
            self.hot.child_due[i] = 0;
            let mut hub = self.hub.take()?;
            let port = hub.status.port;
            let result = hub.attach(self, (i + 1) as u8);
            self.hub = Some(hub);
            (port, 2 << i, result)
        };
        if let Err(reason) = result {
            let _ = writeln!(
                Serial::emergency(),
                "deados: USB attach failed root={port} mask={mask:#x} {reason}"
            );
            return self.detach(port, mask);
        }
        self.start_input(existing);
        None
    }

    fn attach_root(&mut self, port: u8) -> Result<()> {
        let Some(speed) = self.enable_port(port)? else {
            return Ok(());
        };
        self.enumerate(port, speed, wire::Route::default())?;
        if self.hub.as_ref().is_some_and(|h| h.status.port == port) {
            let mut hub = self.hub.take().ok_or("hub missing")?;
            let result = hub.scan(self);
            self.hub = Some(hub);
            result?;
        }
        Ok(())
    }
}
