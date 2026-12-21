//! CDC ECM bulk traffic runs in the background. Each direction has its
//! own toggle and one inactive tail. Never wait for a packet on the BSP.
use super::*;
use deados_kernel::{drivers::cdc_ecm as ecm, net::FRAME_BYTES};

const STATUS: usize = PAYLOAD + storage::CHUNK;
pub(super) const RX: usize = STATUS + 256;
const TX: usize = RX + 64;
const COUNT: usize = 8;
const BUFFER: usize = 2048;
const FRAMES: usize = STATUS + 4096;
pub(super) const END: usize = FRAMES + 2 * COUNT * BUFFER;
const _: () = {
    assert!(TX + 64 + COUNT * 3 * 64 <= FRAMES);
    assert!(FRAMES % 4096 == 0 && 4096 % BUFFER == 0 && FRAME_BYTES < BUFFER);
};

fn rx(i: usize) -> usize {
    TX + 64 + i * 64
}
fn tx(i: usize) -> usize {
    rx(COUNT) + i * 128
}
fn next(i: usize) -> usize {
    (i + 1) % COUNT
}
fn arm_rx(d: &Dma, i: usize) {
    d.td(
        rx(i),
        d.bus(rx(next(i))),
        FRAMES + i * BUFFER,
        wire::token(BUFFER, wire::IN | wire::IOC),
    );
}

pub(super) struct Port {
    pub(super) notify: input::Stream,
    control: u8,
    generation: u64,
    mac: [u8; 6],
    claimed: bool,
    read: usize,
    sent: usize,
    tail: usize,
    sizes: [usize; COUNT],
}

impl Port {
    fn reap(&mut self, d: &Dma) -> Result<()> {
        while self.sent != self.tail {
            let at = tx(self.sent);
            let len = self.sizes[self.sent];
            let token = d.read(at + 8);
            if token & wire::ACTIVE != 0 {
                break;
            }
            if wire::transferred(len, token) != Some(len) {
                return Err("ECM transmit");
            }
            if len % 512 == 0 {
                let end = d.read(at + 64 + 8);
                if end & wire::ACTIVE != 0 {
                    break;
                }
                if wire::transferred(0, end) != Some(0) {
                    return Err("ECM transmit delimiter");
                }
            }
            fence(Ordering::Acquire);
            self.sent = next(self.sent);
        }
        Ok(())
    }

    fn send(&mut self, d: &Dma, frame: &[u8]) -> bool {
        let i = self.tail;
        if next(i) == self.sent || !(14..=FRAME_BYTES).contains(&frame.len()) {
            return false;
        }
        let buf = FRAMES + (COUNT + i) * BUFFER;
        for (j, chunk) in frame.chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            d.write(buf + 4 * j, u32::from_le_bytes(word));
        }
        self.sizes[i] = frame.len();
        self.tail = next(i);
        let mut link = d.bus(tx(self.tail));
        // ECM 3.3. A short packet delimits each segment, even when the
        // last data packet is full. Publish the optional ZLP first.
        if frame.len() % 512 == 0 {
            d.td(tx(i) + 64, link, buf, wire::token(0, wire::IOC));
            link = d.bus(tx(i) + 64);
        }
        d.td(tx(i), link, buf, wire::token(frame.len(), wire::IOC));
        true
    }

    fn recv(&mut self, d: &Dma, out: &mut [u8; FRAME_BYTES]) -> Result<Option<usize>> {
        let i = self.read;
        let token = d.read(rx(i) + 8);
        if token & wire::ACTIVE != 0 {
            return Ok(None);
        }
        fence(Ordering::Acquire);
        let len = wire::transferred(BUFFER, token).ok_or("ECM receive")?;
        // A full buffer has no frame delimiter. Do not accept its suffix
        // as a new frame on the next descriptor.
        if len == BUFFER {
            return Err("ECM missing delimiter");
        }
        if len <= FRAME_BYTES {
            d.copy(FRAMES + i * BUFFER, &mut out[..len]);
        }
        self.read = next(i);
        arm_rx(d, (i + COUNT - 1) % COUNT);
        Ok(Some(len))
    }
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

        let d = &self.dma;
        for i in 0..COUNT {
            d.write(tx(i) + 8, 0);
            d.write(rx(i) + 8, 0);
            if i + 1 < COUNT {
                arm_rx(d, i);
            }
        }
        let mut out = wire::bulk_head(dev.address, p.output_dci);
        out[0] &= !(1 << 15); // Only RX is the reclamation head.
        d.head(TX, d.bus(RX) | 2, out, tx(0));
        d.head(
            RX,
            d.bus(TX) | 2,
            wire::bulk_head(dev.address, p.input_dci),
            rx(0),
        );
        self.start_async(RX)?;
        self.ethernet = Some(Port {
            notify: input::Stream::interrupt(dev, p.notify, STATUS, 2, None),
            generation: self.hot.generation,
            control: p.control,
            mac,
            claimed: false,
            read: 0,
            sent: 0,
            tail: 0,
            sizes: [0; COUNT],
        });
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
                p.reap(d)?;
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

    pub(crate) fn transmit(&mut self, frame: &[u8]) -> bool {
        if self.link && self.access(|p, d| Ok(p.send(d, frame))).unwrap_or(false) {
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
            .access(|p, d| p.recv(d, frame))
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
            hc.periodic().map_err(|_| 0xc0000185u32)?;
        }
        Ok(())
    }
}
