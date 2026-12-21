//! Single-function HCI USB transport. Interrupt events, ACL bulk IN/OUT
//! and class commands via EP0. SCO alternate settings stay disabled.
use super::*;
use deados_kernel::drivers::bluetooth::{Plan, Playback, Radio};
const BASE: usize = ethernet::END;
pub(super) const END: usize = BASE + bulk::SIZE;
type Pipes = bulk::Pipes<BASE>;

pub(super) struct Port {
    pub(super) notify: input::Stream,
    pipes: Pipes,
    dev: Device,
    generation: u64,
}

impl Controller {
    pub(super) fn background(&self) -> Option<usize> {
        if self.ethernet.is_some() {
            Some(ethernet::Pipes::RX)
        } else if self.bluetooth.is_some() {
            Some(Pipes::RX)
        } else {
            None
        }
    }

    /// Schedules are stopped. Leave overlays intact and set H on exactly
    /// one QH. Each RX is permanently linked to the corresponding TX.
    pub(super) fn relink_async(&self) -> Result<()> {
        let Some(first) = self.background() else {
            return Ok(());
        };
        let d = &self.dma;
        if self.ethernet.is_some() {
            let next = if self.bluetooth.is_some() {
                Pipes::RX
            } else {
                first
            };
            d.write(ethernet::Pipes::TX, d.bus(next) | 2);
        }
        if self.bluetooth.is_some() {
            d.write(Pipes::TX, d.bus(first) | 2);
            let flags = d.read(Pipes::RX + 4) & !(1 << 15);
            d.write(Pipes::RX + 4, flags | u32::from(first == Pipes::RX) << 15);
        }
        self.start_async(first)
    }

    pub(super) fn claim_bluetooth(&mut self, dev: Device, p: Plan) -> Result<()> {
        self.control(dev, [0, 9, p.config, 0, 0, 0, 0, 0], &mut [])?;
        if self.background().is_some() {
            self.stop_async()?
        }
        let endpoint = |ep| {
            let mut words = dev.route.head(dev.address, ep, p.packet, 0);
            words[0] |= 4 << 28;
            words
        };
        self.bluetooth = Some(Port {
            notify: input::Stream::interrupt(dev, p.notify, BASE, 3, None),
            pipes: Pipes::new(
                &self.dma,
                endpoint(p.input),
                endpoint(p.output),
                None,
                usize::from(p.packet),
            ),
            dev,
            generation: self.hot.generation,
        });
        self.relink_async()?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: EHCI Bluetooth HCI addr={}",
            dev.address
        );
        Ok(())
    }
    // End the radio session on sleep or terminal protocol failure.
    // The following Find starts a fresh initialization from Reset.
    pub(crate) fn reset_radio(&self) -> Result<()> {
        if self.radio_id().is_none() {
            return Ok(());
        }
        let dev = self.bluetooth.as_ref().unwrap().dev;
        self.control(dev, [0x20, 0, 0, 0, 0, 0, 3, 0], &mut [3, 0x0c, 0])
    }
    pub(crate) fn radio_id(&self) -> Option<u64> {
        let generation = self.bluetooth.as_ref()?.generation;
        (!self.hot.failed && !self.async_failed.get() && self.read(4) & (HSE | HALT) == 0)
            .then_some(generation)
    }
    pub(crate) fn radio_poll(
        &mut self,
        r: &mut Radio,
        audio: &mut Playback,
        now: u64,
    ) -> Result<()> {
        let port = self.bluetooth.as_mut().ok_or("Bluetooth detached")?;
        let d = &self.dma;
        let mut event = [0; 64];
        if let Some(n) = port.notify.poll(d, &mut event)?
            && r.active()
        {
            r.event_bytes(&event[..n])?
        }
        let mut packet = [0; 512];
        port.pipes.reap(d)?;
        for _ in 0..7 {
            let Some(n) = port.pipes.recv(d, &mut packet)? else {
                break;
            };
            if r.active() && r.acl_bytes(&packet[..n], now)? {
                break;
            }
        }
        r.tick(now)?;
        audio.update(r.streaming());
        while port.pipes.writable() {
            let n = r.outgoing(now, audio, &mut packet);
            if n == 0 {
                break;
            }
            if !port.pipes.send(d, &packet[..n]) {
                return Err("Bluetooth transmit");
            }
        }
        let dev = port.dev;
        if let Some(mut cmd) = r.next_command() {
            let len = cmd[2] + 3;
            self.control(
                dev,
                [0x20, 0, 0, 0, 0, 0, len, 0],
                &mut cmd[..usize::from(len)],
            )?;
        }
        Ok(())
    }
}
