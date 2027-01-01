//! CDC ECM bulk traffic runs in the background. Each direction has its
//! own toggle and one inactive tail. Never wait for a packet on the BSP.
use super::*;
use deados_kernel::{drivers::cdc_ecm as ecm, net::FRAME_BYTES};

const STATUS: usize = PAYLOAD + storage::CHUNK;
pub(super) type Pipes = bulk::Pipes<STATUS>;
pub(super) const END: usize = STATUS + bulk::SIZE;
const _: () = assert!(FRAME_BYTES < 2048);

pub(super) struct Port {
    pub(super) notify: input::Stream,
    control: u8,
    generation: u64,
    mac: [u8; 6],
    claimed: bool,
    pipes: Pipes,
}

impl Controller {
    pub(super) fn claim_ethernet(&mut self, dev: Device, p: ecm::Plan) -> Result<()> {
        let mut lang = [0; 4];
        self.control(dev, [128, 6, 0, 3, 0, 0, 4, 0], &mut lang)?;
        if lang[0] < 4 || lang[0] % 2 != 0 || lang[1] != 3 || lang[2..] == [0, 0] {
            return Err("ECM language");
        }
        let mut text = [0; 26];
        self.control(
            dev,
            [128, 6, p.mac_index, 3, lang[2], lang[3], 26, 0],
            &mut text,
        )?;
        let mac = ecm::mac(&text).ok_or("ECM MAC")?;
        self.control(dev, [0, 9, p.config, 0, 0, 0, 0, 0], &mut [])?;
        self.control(dev, [1, 11, p.alternate, 0, p.data, 0, 0, 0], &mut [])?;
        // SetEthernetPacketFilter, directed and broadcast (IPv4/ARP).
        self.control(dev, [0x21, 0x43, 12, 0, p.control, 0, 0, 0], &mut [])?;

        if self.background().is_some() {
            self.stop_async()?;
        }
        let pipes = Pipes::new(
            &self.dma,
            wire::bulk_head(dev.address, p.input_dci),
            wire::bulk_head(dev.address, p.output_dci),
            Some(512),
            2048,
        );
        self.ethernet = Some(Port {
            notify: input::Stream::interrupt(dev, p.notify, STATUS, 2, None),
            generation: self.hot.generation,
            control: p.control,
            mac,
            claimed: false,
            pipes,
        });
        self.relink_async()?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: EHCI ECM addr={} config={} data={}.{}",
            dev.address,
            p.config,
            p.data,
            p.alternate
        );
        Ok(())
    }
}

// As for USB disks, a new occupant of the same address must never inherit
// a previous client's lease, packet queues or process-owned connections.
pub(crate) struct Ethernet {
    bus: storage::Bus,
    generation: u64,
    pub(crate) mac: [u8; 6],
    link: bool,
    pub(crate) counters: (u64, u64, u64),
}

impl Host {
    pub(crate) fn take_ethernet(&self) -> Option<Ethernet> {
        let mut hc = self.controller();
        let p = hc.ethernet.as_mut()?;
        if core::mem::replace(&mut p.claimed, true) {
            return None;
        }
        Some(Ethernet {
            bus: self.0,
            generation: p.generation,
            mac: p.mac,
            link: false,
            counters: (0, 0, 0),
        })
    }
}

impl Ethernet {
    pub(crate) fn removed(&self) -> bool {
        self.bus
            .borrow()
            .as_ref()
            .and_then(|hc| hc.ethernet.as_ref())
            .is_none_or(|p| p.generation != self.generation)
    }

    fn access<T>(&self, f: impl FnOnce(&mut Port, &Dma) -> Result<T>) -> Result<T> {
        let mut bus = self.bus.borrow_mut();
        let hc = bus.as_mut().ok_or("EHCI stopped")?;
        if hc.hot.failed || hc.async_failed.get() {
            return Err("EHCI offline");
        }
        let p = hc
            .ethernet
            .as_mut()
            .filter(|p| p.generation == self.generation)
            .ok_or("ECM detached")?;
        f(p, &hc.dma)
    }

    pub(crate) fn update(&mut self) -> core::result::Result<(), u32> {
        if self
            .bus
            .borrow()
            .as_ref()
            .is_none_or(|hc| hc.read(4) & (HALT | HSE) != 0)
        {
            return Err(0xc0000185);
        }
        let change = self
            .access(|p, d| {
                p.pipes.reap(d)?;
                let mut bytes = [0; 64];
                Ok(p.notify
                    .poll(d, &mut bytes)?
                    .and_then(|n| ecm::carrier(p.control, &bytes[..n])))
            })
            .map_err(|_| 0xc0000185u32)?;
        if let Some(up) = change {
            self.link = up;
        }
        Ok(())
    }

    pub(crate) fn link(&self) -> bool {
        self.link
    }

    pub(crate) fn ready(&mut self) -> bool {
        self.link && self.access(|p, _| Ok(p.pipes.writable())).unwrap_or(false)
    }

    pub(crate) fn transmit(&mut self, frame: &[u8]) -> bool {
        if self.link
            && self
                .access(|p, d| {
                    Ok((14..=FRAME_BYTES).contains(&frame.len()) && p.pipes.send(d, frame))
                })
                .unwrap_or(false)
        {
            self.counters.1 += 1;
            true
        } else {
            self.counters.2 += 1;
            false
        }
    }

    pub(crate) fn receive(
        &mut self,
        frame: &mut [u8; FRAME_BYTES],
    ) -> core::result::Result<Option<usize>, u32> {
        let len = self
            .access(|p, d| p.pipes.recv(d, frame))
            .map_err(|_| 0xc0000185u32)?;
        match len {
            Some(14..=FRAME_BYTES) if self.link => {
                self.counters.0 += 1;
                Ok(len)
            }
            Some(_) => {
                self.counters.2 += 1;
                Ok(None)
            }
            None => Ok(None),
        }
    }

    pub(crate) fn stop(&mut self) -> core::result::Result<(), u32> {
        let mut bus = self.bus.borrow_mut();
        if let Some(hc) = bus.as_mut()
            && hc
                .ethernet
                .as_ref()
                .is_some_and(|p| p.generation == self.generation)
        {
            if hc.async_failed.get() || hc.hot.failed {
                return Err(0xc0000185);
            }
            hc.stop_async().map_err(|_| 0xc0000185u32)?;
            hc.ethernet = None;
            hc.relink_async().map_err(|_| 0xc0000185u32)?;
            hc.periodic().map_err(|_| 0xc0000185u32)?;
        }
        Ok(())
    }
}
