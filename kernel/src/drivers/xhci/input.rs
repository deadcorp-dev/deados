//! Boot HID endpoints. Setup is serialized with enumeration. The mouse
//! keeps a bounded queue of interrupt reads between desktop polls.
use super::*;
use deados_kernel::drivers::input::{Channel, Event, hid};

// Retain the EP0 producer's position and cycle. A composite
// device may later supply a second channel without resetting its first.
pub(super) struct Standby {
    ep0: Producer,
    configured: bool,
    waiting: [bool; 2],
}

impl Standby {
    pub(super) fn new(ep0: Producer, device: &Device) -> Option<Self> {
        let plan = device.config.hid_plan(device.speed, [true; 2])?;
        Some(Self {
            ep0,
            configured: false,
            waiting: plan.channels(),
        })
    }
}

#[derive(Default)]
pub(super) struct Input {
    streams: [Option<Stream>; 2],
    keyboard: hid::Keyboard,
    mouse_report: Option<hid::MouseReport>,
    pending_loss: Option<Event>,
    need_spare: bool,
}

impl Controller {
    fn configure_endpoints(
        &mut self,
        slot: u8,
        device: &Device,
        plan: &wire::HidPlan,
    ) -> Result<()> {
        let stride = self.layout.stride;
        let dma = &self.dma;
        dma.clear_input();
        dma.write(INPUT + 4, plan.add);
        let highest = 31 - plan.add.leading_zeros();
        dma.slot(stride, highest, device.port, device.speed, device.route);
        // Each endpoint gets a distinct zeroed transfer ring. Only the
        // selected boot IN rings will have TRBs published and be rung.
        let page = ENDPOINT_PAGES + usize::from(slot - 1) * PAGE;
        let endpoints = &plan.endpoints[..plan.count];
        for (i, entry) in endpoints.iter().enumerate() {
            let ep = entry.endpoint;
            let at = INPUT + (usize::from(ep.dci()) + 1) * stride;
            let size = u32::from(ep.packet);
            let kind = if ep.address & 128 != 0 { 7 } else { 3 };
            dma.write(at, u32::from(entry.interval) << 16);
            dma.write(at + 4, size << 16 | kind << 3 | 3 << 1);
            dma.pointer(at + 8, dma.bus(page + i * RING_BYTES) | 1);
            dma.write(at + 16, (size << 16) | size);
        }
        self.command(Trb::new(12, dma.bus(INPUT), 0, u32::from(slot) << 24))?;
        Ok(())
    }

    fn probe_mouse(
        &mut self,
        slot: u8,
        ep0: &mut Producer,
        device: &Device,
        entry: &wire::HidEndpoint,
    ) -> Result<Option<hid::MouseReport>> {
        let length = device.config.interfaces[..device.config.count]
            .iter()
            .find(|i| i.number == entry.interface)
            .and_then(|i| i.report_bytes)
            .unwrap_or(0);
        let mut bytes = [0; 256];
        if entry.endpoint.packet < 4 || !(1..=bytes.len()).contains(&usize::from(length)) {
            return Ok(None);
        }
        let [lo, hi] = length.to_le_bytes();
        let data = &mut bytes[..usize::from(length)];
        let complete = self.read_control(
            slot,
            ep0,
            [0x81, 6, 0, 0x22, entry.interface, 0, lo, hi],
            data,
            true,
        )?;
        Ok(if complete {
            hid::MouseReport::parse(data, usize::from(entry.endpoint.packet))
        } else {
            None
        })
    }

    pub(super) fn claim_input(&mut self, slot: u8, device: &mut Device) -> Result<()> {
        let Some(mut standby) = device.standby.take() else {
            return Ok(());
        };
        let available =
            core::array::from_fn(|i| standby.waiting[i] && self.hid.streams[i].is_none());
        let Some(plan) = device.config.hid_plan(device.speed, available) else {
            device.standby = Some(standby);
            return Ok(());
        };
        // Configure the whole device only once. HID 1.11 section 7.2.6
        // selects boot protocol individually for each newly used interface.
        if !standby.configured {
            self.configure_endpoints(slot, device, &plan)?;
            self.control_out(
                slot,
                &mut standby.ep0,
                [0, 9, device.config.value, 0, 0, 0, 0, 0],
            )?;
            standby.configured = true;
        }
        let endpoints = &plan.endpoints[..plan.count];
        let mut mouse_report = None;
        for entry in endpoints.iter().filter(|e| e.channel.is_some()) {
            // Boot protocol assigns no meaning to the fourth mouse byte.
            let report = if entry.channel == Some(1) {
                mouse_report = self.probe_mouse(slot, &mut standby.ep0, device, entry)?;
                mouse_report.is_some()
            } else {
                false
            };
            self.control_out(
                slot,
                &mut standby.ep0,
                [0x21, 11, u8::from(report), 0, entry.interface, 0, 0, 0],
            )?;
        }
        // Publish neither stream until all interface requests succeeded.
        let slot_index = usize::from(slot - 1);
        let page = ENDPOINT_PAGES + slot_index * PAGE;
        for (i, entry) in endpoints.iter().enumerate() {
            let Some(index) = entry.channel else { continue };
            standby.waiting[index] = false;
            if index == 1 {
                self.hid.mouse_report = mouse_report;
                let wheel = mouse_report.is_some();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: USB mouse wheel={wheel} slot={slot}"
                );
            }
            let kind = if index == 0 { "keyboard" } else { "mouse" };
            let dci = entry.endpoint.dci();
            self.hid.streams[index] = Some(Stream {
                slot,
                port: device.port,
                downstream: device.route.downstream,
                dci,
                packet: usize::from(entry.endpoint.packet),
                base: page + i * RING_BYTES,
                report: if index == 0 {
                    REPORTS + slot_index * 64
                } else {
                    MOUSE_REPORTS + slot_index * MOUSE_BYTES
                },
                depth: if index == 0 { 1 } else { MOUSE_DEPTH },
                index: 0,
                cycle: true,
            });
            let _ = writeln!(
                Serial::emergency(),
                "deados: USB HID {kind} ready slot={slot} dci={dci} packet={} interval={} interface={}",
                entry.endpoint.packet,
                entry.interval,
                entry.interface
            );
        }
        if standby.waiting.contains(&true) {
            device.standby = Some(standby);
        }
        Ok(())
    }

    fn try_spare(&mut self, slot: u8, device: &mut Device) -> Result<()> {
        if self.regs.read(self.port(device.port)) & 0x0002_0003 != 3 {
            return Ok(());
        }
        if device.route.downstream != 0 {
            let Some(mut hub) = self.hub.take() else {
                return Ok(());
            };
            let connected = hub.still_connected(self, device);
            self.hub = Some(hub);
            if !connected? {
                return Ok(());
            }
        }
        self.claim_input(slot, device)
    }

    pub(super) fn claim_spares(&mut self) {
        if !core::mem::take(&mut self.hid.need_spare) {
            return;
        }
        // Prefer a direct connection as at startup. A retired endpoint
        // never goes back on standby, even if its sibling is still live.
        for direct in [true, false] {
            for i in 0..SLOTS {
                let vacant = self.hid.streams.each_ref().map(Option::is_none);
                let Some(device) = self.devices[i].as_ref() else {
                    continue;
                };
                let Some(standby) = &device.standby else {
                    continue;
                };
                if (device.route.downstream == 0) != direct
                    || !(0..2).any(|ch| vacant[ch] && standby.waiting[ch])
                {
                    continue;
                }
                let slot = (i + 1) as u8;
                let mut device = self.devices[i].take().expect("checked standby slot");
                let result = self.try_spare(slot, &mut device);
                self.devices[i] = Some(device);
                if let Err(reason) = result {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: USB standby failed slot={slot} {reason}"
                    );
                    return;
                }
                // A composite receiver can already be in use. Ring only
                // newly claimed channels, never an outstanding sibling.
                for (i, stream) in self.hid.streams.iter().enumerate() {
                    if vacant[i]
                        && let Some(stream) = stream
                    {
                        stream.arm(&self.dma, &self.regs, self.layout);
                    }
                }
                if self.hid.streams.iter().all(Option::is_some) {
                    return;
                }
            }
        }
    }

    // A surviving endpoint already has a transfer outstanding.
    pub(super) fn start_input(&self, existing: u32) {
        if let Some(hub) = &self.hub
            && existing & (1 << hub.status.slot) == 0
        {
            hub.status.arm(&self.dma, &self.regs, self.layout);
        }
        for stream in self.hid.streams.iter().flatten() {
            if existing & (1 << stream.slot) == 0 {
                stream.arm(&self.dma, &self.regs, self.layout);
            }
        }
    }

    pub(crate) fn has_wheel(&self) -> bool {
        self.hid.mouse_report.is_some()
    }

    pub(crate) fn channels(&self) -> (bool, bool) {
        let [keyboard, mouse] = &self.hid.streams;
        (keyboard.is_some(), mouse.is_some())
    }

    fn lost(&mut self, index: usize) -> Event {
        self.hid.streams[index] = None;
        self.hid.need_spare = true;
        let channel = if index == 0 {
            self.hid.keyboard = hid::Keyboard::default();
            Channel::Keyboard
        } else {
            self.hid.mouse_report = None;
            Channel::Mouse
        };
        let _ = writeln!(Serial::emergency(), "deados: USB HID {channel:?} stopped");
        Event::Lost(channel)
    }

    pub(super) fn retire(&mut self, root: u8, mask: u16) -> Option<Event> {
        // A composite receiver can own both channels. A hub can also own
        // two different receivers. Invalidate the affected streams together.
        let mut first = None;
        for i in 0..2 {
            if self.hid.streams[i]
                .as_ref()
                .is_some_and(|s| s.port == root && mask & (1 << s.downstream) != 0)
            {
                let lost = self.lost(i);
                if first.is_none() {
                    first = Some(lost);
                } else {
                    self.hid.pending_loss = Some(lost);
                }
            }
        }
        first
    }

    pub(crate) fn next(&mut self, now: u64) -> Option<Event> {
        if let Some(loss) = self.hid.pending_loss.take() {
            return Some(loss);
        }
        if let Some(loss) = self.service_ports(now) {
            return Some(loss);
        }
        if let Some(key) = self.hid.keyboard.pending() {
            return Some(Event::Key(key));
        }
        for _ in 0..EVENT_COUNT {
            let Some(event) = self.hot.take_event().or_else(|| self.pop_event()) else {
                break;
            };
            if event.kind() == 34 {
                self.port_change(event);
                return self.service_ports(now);
            }
            if event.kind() != 32 {
                continue;
            }
            let dci = ((event.control >> 16) & 31) as u8;
            if self
                .hub
                .as_ref()
                .is_some_and(|h| h.status.slot == event.slot())
            {
                if self.hot.failed {
                    return self.service_ports(now);
                }
                let mut hub = self.hub.take()?;
                let root = hub.status.port;
                let change = hub.event(self, event, dci, now);
                self.hub = Some(hub);
                match change {
                    Ok(0) => (),
                    Ok(mask) => return self.child_change(root, mask, now),
                    Err(reason) => return self.stop_hub(root, reason),
                }
                continue;
            }
            let Some((index, stream)) =
                self.hid.streams.iter_mut().enumerate().find_map(|(i, s)| {
                    s.as_mut()
                        .filter(|s| s.slot == event.slot() && s.dci == dci)
                        .map(|s| (i, s))
                })
            else {
                continue;
            };
            let mut bytes = [0; 8];
            let Some(size) = stream.completed(&self.dma, event, &mut bytes) else {
                return Some(self.lost(index));
            };
            // An incomplete snapshot must not leave a held key repeating or
            // a button captured. A boot mouse may append vendor data.
            if index == 0 {
                if size != 8 {
                    return Some(self.lost(index));
                }
                stream.replenish(&self.dma, &self.regs, self.layout);
                self.hid.keyboard.report(&bytes, now);
                if let Some(key) = self.hid.keyboard.pending() {
                    return Some(Event::Key(key));
                }
            } else {
                let Some(p) = hid::mouse(&bytes[..size.min(bytes.len())], self.hid.mouse_report)
                else {
                    return Some(self.lost(index));
                };
                stream.replenish(&self.dma, &self.regs, self.layout);
                return Some(Event::Pointer(p));
            }
        }
        self.hid.keyboard.repeat(now).map(Event::Key)
    }
}
