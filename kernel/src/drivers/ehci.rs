//! Polled EHCI input, storage, Ethernet, Bluetooth and video. The BSP owns both schedules.
mod bluetooth;
mod bulk;
mod camera;
mod enumerate;
mod ethernet;
pub(crate) use ethernet::Ethernet;
mod hotplug;
mod input;
mod storage;
pub(crate) use deados_kernel::drivers::ehci_protocol::enabled;
pub(crate) use storage::{DRIVES, Host, UsbDisk};
pub(crate) const HOSTS: usize = 2;

use super::{
    clock::{Clock, ticks},
    hal::{DmaBuffer, DmaPool, MmioMapping},
    pci::{self, Function},
    serial::Serial,
};
use core::{
    cell::Cell,
    fmt::Write,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::{
    drivers::{
        ehci_protocol::{self as wire, Route},
        input::hid,
        xhci_protocol as usb,
    },
    memory::PhysicalMemory,
};

type Result<T> = core::result::Result<T, &'static str>;
const RUN: u32 = 1 | (8 << 16);
const HALT: u32 = 1 << 12;
const HSE: u32 = 1 << 4;
const ASYNC: u32 = 1 << 5;
const PERIODIC: u32 = 1 << 4;

// Page 0 is the frame list. Reserve 64 bytes per QH or qTD including
// the optional high address words. Only the aligned bulk payload spans pages.
const CONTROL: usize = 4096;
const SETUP_TD: usize = CONTROL + 64;
const DATA_TD: usize = CONTROL + 128;
const STATUS_TD: usize = CONTROL + 192;
const SETUP: usize = CONTROL + 256;
const DATA: usize = CONTROL + 512;
const INPUT: usize = CONTROL + 2048;
const PAYLOAD: usize = 8192;
const BYTES: usize = bluetooth::END;
const _: () = {
    assert!(DATA + usb::CONFIG_BYTES <= INPUT);
    assert!(INPUT + 2 * 256 <= PAYLOAD);
};

struct Dma(DmaBuffer<[u32; BYTES / 4]>);
impl Dma {
    fn bus(&self, at: usize) -> u32 {
        assert!(at < BYTES);
        (self.0.bus_address() + at as u64) as u32
    }
    fn word(&self, at: usize) -> *mut u32 {
        assert!(at % 4 == 0 && at < BYTES);
        self.0.as_ptr().cast::<u32>().wrapping_add(at / 4)
    }
    fn read(&self, at: usize) -> u32 {
        // SAFETY: aligned, bounded word in the pinned allocation.
        unsafe { self.word(at).read_volatile() }
    }
    fn write(&self, at: usize, value: u32) {
        // SAFETY: as above. No references alias controller memory.
        unsafe { self.word(at).write_volatile(value) }
    }
    fn copy(&self, at: usize, out: &mut [u8]) {
        for (i, chunk) in out.chunks_mut(4).enumerate() {
            chunk.copy_from_slice(&self.read(at + i * 4).to_le_bytes()[..chunk.len()]);
        }
    }
    fn head(&self, at: usize, link: u32, words: [u32; 2], first: usize) {
        // Schedule disabled. Clear the complete overlay including toggle.
        for i in (0..64).step_by(4) {
            self.write(at + i, 0);
        }
        self.write(at, link);
        self.write(at + 4, words[0]);
        self.write(at + 8, words[1]);
        self.write(at + 16, self.bus(first));
        self.write(at + 20, 1);
    }
    fn td(&self, at: usize, link: u32, buffer: usize, token: u32) {
        // EHCI 4.10.2. With no alternate, even a short IN advances via
        // Next. Each qTD is a separate transfer, including ECM frames.
        self.write(at, link);
        self.write(at + 4, 1);
        self.write(at + 12, self.bus(buffer));
        fence(Ordering::Release);
        self.write(at + 8, token);
    }
}

struct Legacy(Function, u16);
impl wire::Legacy for Legacy {
    fn support(&self) -> u32 {
        self.0.read(self.1)
    }
    fn semaphore(&self, value: u8) {
        // SAFETY: validated PCI capability. Only touch the OS-owned byte.
        unsafe { self.0.write8(self.1 + 3, value).unwrap() }
    }
    fn enables(&self) -> u16 {
        self.0.read16(self.1 + 4).unwrap()
    }
    fn set_enables(&self, value: u16) {
        // SAFETY: exclusive low control half, excluding W1C status.
        unsafe { self.0.write16(self.1 + 4, value).unwrap() }
    }
}

struct Registers(MmioMapping);
impl Registers {
    fn read(&self, at: u64) -> u32 {
        // SAFETY: exclusive reserved BAR, aligned registers in the checked window.
        unsafe { self.0.read32(at).expect("EHCI register") }
    }
    fn write(&self, at: u64, v: u32) {
        // SAFETY: as above, only after firmware handoff.
        unsafe { self.0.write32(at, v).expect("EHCI register") }
    }
}

#[derive(Clone, Copy)]
struct Device {
    root: u64,
    route: Route,
    address: u8,
    packet: u16,
}

pub(crate) struct Controller {
    pci: Function,
    saved: u16,
    owner: Option<(Legacy, wire::Ownership)>,
    regs: Registers,
    op: u64,
    hz: u64,
    dma: Dma,
    hot: hotplug::Topology,
    bluetooth: Option<bluetooth::Port>,
    camera: camera::Camera,
    async_failed: Cell<bool>,
    ethernet: Option<ethernet::Port>,
    drives: [Option<storage::Drive>; DRIVES],
    streams: [Option<input::Stream>; 2],
    standby: [Option<input::Standby>; 32],
    keyboard: hid::Keyboard,
}

pub(crate) fn bar_bytes(record: pci::Record, pci: Function) -> Option<u64> {
    if (record.class, record.subclass, record.interface) != (0x0c, 3, 0x20)
        || record.vendor != 0x8086
        || record.header != 0
        || record.capabilities.malformed
    {
        return None;
    }
    wire::bar_bytes(record.device_id, pci.read(0x2c))
}

impl Controller {
    pub(crate) fn start(
        record: pci::Record,
        pci: Function,
        mapping: MmioMapping,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Self> {
        let saved = pci.command();
        if saved & 2 == 0 {
            return Err("memory decode disabled");
        }
        for (offset, mask) in [
            (record.capabilities.msi, 1),
            (record.capabilities.msix, 1 << 15),
        ] {
            if offset.is_some_and(|o| pci.read16(u16::from(o) + 2).is_none_or(|v| v & mask != 0)) {
                return Err("message interrupt enabled");
            }
        }
        let extent = mapping.extent();
        let regs = Registers(mapping);
        let version = regs.read(0);
        let op = u64::from(version & 255);
        let ports = regs.read(4);
        let caps = regs.read(8);
        if version >> 16 != 0x100
            || op < 12
            || op % 4 != 0
            || ports & 15 == 0
            || op + 0x44 + 4 * u64::from(ports & 15) > extent.end - extent.start
        {
            return Err("invalid EHCI register layout");
        }
        let legacy = wire::legacy_offset(caps)?;
        let hz = Clock::calibrate_tsc()?;
        let dma = Dma(pool.allocate(memory, 32)?);
        let owner = if let Some(at) = legacy {
            let regs = Legacy(pci, at);
            let start = ticks();
            let guard = wire::Ownership::acquire(&regs, || ticks().wrapping_sub(start) >= hz)?;
            Some((regs, guard))
        } else {
            None
        };
        let mut hc = Self {
            pci,
            saved,
            owner,
            regs,
            op,
            hz,
            dma,
            hot: hotplug::Topology::default(),
            bluetooth: None,
            camera: camera::Camera::default(),
            async_failed: Cell::new(false),
            ethernet: None,
            drives: [None; DRIVES],
            streams: [None, None],
            standby: [None; 32],
            keyboard: hid::Keyboard::default(),
        };
        if let Err(e) = hc.initialize(ports, caps) {
            hc.stop()?;
            return Err(e);
        }
        let (keyboard, mouse) = hc.channels();
        let _ = writeln!(
            Serial::emergency(),
            "deados: EHCI devices={} keyboard={keyboard} mouse={mouse}",
            hc.hot.ports.iter().flatten().count()
        );
        Ok(hc)
    }

    fn wait(&self, ms: u64, mut done: impl FnMut() -> bool) -> bool {
        let start = ticks();
        let limit = (self.hz / 1000).saturating_mul(ms);
        while !done() {
            if ticks().wrapping_sub(start) >= limit {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }
    fn delay(&self, ms: u64) {
        self.wait(ms, || false);
    }
    fn read(&self, offset: u64) -> u32 {
        self.regs.read(self.op + offset)
    }
    fn write(&self, offset: u64, v: u32) {
        self.regs.write(self.op + offset, v);
    }
    fn halt(&self) -> Result<()> {
        self.write(8, 0);
        self.write(0, 0);
        if !self.wait(100, || self.read(4) & HALT != 0) {
            return Err("EHCI halt");
        }
        Ok(())
    }
    pub(crate) fn stop(self) -> Result<()> {
        let result = self.halt();
        self.pci.set_command(self.saved & !4);
        if self.pci.command() & 4 != 0 {
            return Err("EHCI DMA still enabled");
        }
        result?;
        self.write(0x14, 0);
        self.write(0x18, 0);
        self.write(0x40, 0);
        if let Some((regs, owner)) = self.owner {
            owner.release(&regs);
        }
        Ok(())
    }
    fn initialize(&mut self, ports: u32, caps: u32) -> Result<()> {
        self.pci.set_command(self.saved | 0x400);
        self.halt()?;
        self.write(0, 2);
        if !self.wait(100, || self.read(0) & 2 == 0) {
            return Err("EHCI reset");
        }
        if caps & 1 != 0 {
            self.write(0x10, 0);
        }
        for i in 0..1024 {
            self.dma.write(i * 4, 1);
        }
        self.write(0x14, self.dma.bus(0));
        self.write(4, 0x3f);
        self.pci.set_command(self.saved | 0x404);
        if self.pci.command() & 4 == 0 {
            return Err("EHCI bus mastering");
        }
        self.write(0, RUN);
        if !self.wait(100, || self.read(4) & HALT == 0) {
            return Err("EHCI run");
        }
        self.write(0x40, 1);
        self.roots(ports)?;
        self.periodic()
    }

    // A missed transition can leave the controller owning the DMA pages.
    // Latch failure until shutdown, before allowing any descriptor reuse.
    fn start_async(&self, head: usize) -> Result<()> {
        self.async_failed.set(true);
        let run = RUN | (self.read(0) & PERIODIC);
        fence(Ordering::Release);
        self.write(0x18, self.dma.bus(head));
        self.write(0, run | ASYNC);
        if !self.wait(100, || self.read(4) & (1 << 15) != 0) {
            return Err("EHCI asynchronous start");
        }
        self.async_failed.set(false);
        Ok(())
    }

    fn stop_async(&self) -> Result<()> {
        self.async_failed.set(true);
        self.write(0, RUN | (self.read(0) & PERIODIC));
        if !self.wait(100, || self.read(4) & (1 << 15) == 0) || self.read(4) & (HSE | HALT) != 0 {
            return Err("EHCI asynchronous stop");
        }
        fence(Ordering::Acquire);
        self.async_failed.set(false);
        Ok(())
    }

    fn submit(&self, head: usize, last: usize, timeout: u64) -> Result<()> {
        // Leave background overlays and endpoint toggles intact while
        // EP0 or a storage transfer temporarily owns ASYNCLISTADDR.
        if self.background().is_some() {
            self.stop_async()?;
        }
        self.start_async(head)?;
        let done = self.wait(timeout, || {
            self.dma.read(last + 8) & wire::ACTIVE == 0
                || self.dma.read(head + 24) & wire::HALTED != 0
                || self.read(4) & (HSE | HALT) != 0
        });
        self.stop_async()?;
        if !done {
            self.async_failed.set(true);
            return Err("EHCI asynchronous schedule");
        }
        if let Some(background) = self.background() {
            self.start_async(background)?;
        }
        Ok(())
    }

    fn control(&self, dev: Device, setup: [u8; 8], data: &mut [u8]) -> Result<()> {
        match self.try_control(dev, setup, data)? {
            Some(n) if n == data.len() => Ok(()),
            // BOT 3.2 allows a single-LUN device to STALL GET_MAX_LUN.
            None if matches!(setup, [0xa1, 0xfe, 0, 0, _, 0, 1, 0]) => {
                data[0] = 0;
                Ok(())
            }
            _ => Err("EHCI control transfer"),
        }
    }

    // Only a device STALL may be handled by the caller as an unsupported
    // optional request. Keep transfer faults and timeouts distinct.
    fn try_control(&self, dev: Device, setup: [u8; 8], data: &mut [u8]) -> Result<Option<usize>> {
        if self.async_failed.get() {
            return Err("EHCI control offline");
        }
        let len = data.len();
        if len > usb::CONFIG_BYTES
            || usize::from(u16::from_le_bytes([setup[6], setup[7]])) != len
            || (len != 0 && setup[0] & 128 == 0
                && !matches!(setup, [0x21, 1, 0, 1 | 2, 1, 0, 26, 0])
                && !matches!(setup, [0x20, 0, 0, 0, 0, 0, 3..=255, 0]
                    if usize::from(data[2]) + 3 == len))
        {
            return Err("unsupported control request");
        }
        let d = &self.dma;
        d.write(SETUP, u32::from_le_bytes(setup[..4].try_into().unwrap()));
        d.write(
            SETUP + 4,
            u32::from_le_bytes(setup[4..].try_into().unwrap()),
        );
        let status = d.bus(STATUS_TD);
        let input = setup[0] & 128 != 0;
        if !input {
            for (i, chunk) in data.chunks(4).enumerate() {
                let mut word = [0; 4];
                word[..chunk.len()].copy_from_slice(chunk);
                d.write(DATA + i * 4, u32::from_le_bytes(word));
            }
        }
        let pid = if len == 0 || !input { wire::IN } else { 0 };
        d.td(
            STATUS_TD,
            1,
            DATA,
            wire::token(0, pid | wire::DATA1 | wire::IOC),
        );
        let next = if len != 0 {
            d.td(
                DATA_TD,
                status,
                DATA,
                wire::token(len, wire::DATA1 | if input { wire::IN } else { 0 }),
            );
            d.bus(DATA_TD)
        } else {
            status
        };
        d.td(SETUP_TD, next, SETUP, wire::token(8, wire::SETUP));
        d.head(
            CONTROL,
            d.bus(CONTROL) | 2,
            dev.route.head(dev.address, 0, dev.packet, 0),
            SETUP_TD,
        );
        self.submit(CONTROL, STATUS_TD, 500)?;
        if wire::stalled(d.read(CONTROL + 24)) {
            return Ok(None);
        }
        if wire::transferred(8, d.read(SETUP_TD + 8)) != Some(8)
            || wire::transferred(0, d.read(STATUS_TD + 8)) != Some(0)
        {
            return Err("EHCI control transfer");
        }
        if len == 0 {
            return Ok(Some(0));
        }
        let actual = wire::transferred(len, d.read(DATA_TD + 8)).ok_or("EHCI control data")?;
        if input {
            d.copy(DATA, &mut data[..actual]);
        }
        Ok(Some(actual))
    }
}
