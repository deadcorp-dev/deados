//! USB enumeration on a single polled PCI xHCI controller.
//! The BSP owns the command ring, port enumeration and boot HID polling.
mod hotplug;
mod hub;
mod input;
mod storage;
use super::{
    clock::{Clock, ticks},
    hal::{DmaBuffer, DmaPool, MmioMapping},
    pci::{self, Function},
    serial::Serial,
};
use core::{
    fmt::Write,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::{
    drivers::xhci_protocol::{self as wire, Layout, SLOTS, Trb},
    memory::PhysicalMemory,
};
pub(crate) use storage::{Host, UsbDisk};
type Result<T> = core::result::Result<T, &'static str>;

// Rings and contexts each fit a page within a 64 KiB boundary. Page zero
// holds the DCBAA and ERST. Slot output and EP0 rings remain controller
// owned until Disable Slot or reset. Only one input context and data stage are outstanding.
const PAGE: usize = 4096;
const HUB_RING: usize = PAGE - RING_BYTES;
const DCBAA: usize = 0;
const SCRATCH_ARRAY: usize = 1024;
const ERST: usize = 2048;
const COMMAND: usize = PAGE;
const EVENTS: usize = 2 * PAGE;
const INPUT: usize = 3 * PAGE;
const DATA: usize = 4 * PAGE;
const OUTPUT: usize = 5 * PAGE;
const RINGS: usize = OUTPUT + SLOTS * PAGE;
const ENDPOINT_PAGES: usize = RINGS + SLOTS * PAGE;
const MOUSE_REPORTS: usize = ENDPOINT_PAGES + SLOTS * PAGE;
const BULK_START: usize = MOUSE_REPORTS + 2 * PAGE;
// The DMA pool guarantees page alignment. Allow for every possible
// page offset before the next aligned single-TRB payload.
const DMA_BYTES: usize = BULK_START + 2 * storage::MAX_TRANSFER - PAGE;
const EVENT_COUNT: usize = 64;
const TRB_BYTES: usize = core::mem::size_of::<Trb>();
const _: () = {
    assert!(wire::CONFIG_BYTES <= PAGE && 33 * 64 <= PAGE);
    assert!((SLOTS + 1) * 8 <= SCRATCH_ARRAY && ERST + 16 <= PAGE);
    assert!(SCRATCH_ARRAY % 64 == 0 && SCRATCH_ARRAY + 8 * wire::MAX_SCRATCHPADS <= ERST);
    assert!(EVENT_COUNT * TRB_BYTES <= PAGE);
};

struct Dma(DmaBuffer<[u32; DMA_BYTES / 4]>);
impl Dma {
    fn bus(&self, at: usize) -> u64 {
        assert!(at < DMA_BYTES);
        self.0.bus_address() + at as u64
    }
    fn word(&self, at: usize) -> *mut u32 {
        assert!(at % 4 == 0 && at < DMA_BYTES);
        self.0.as_ptr().cast::<u32>().wrapping_add(at / 4)
    }
    fn read(&self, at: usize) -> u32 {
        // SAFETY: word checks the aligned range in the pinned allocation.
        unsafe { self.word(at).read_volatile() }
    }
    fn write(&self, at: usize, v: u32) {
        // SAFETY: same bounds. No references to DMA memory are formed.
        unsafe { self.word(at).write_volatile(v) }
    }
    fn pointer(&self, at: usize, v: u64) {
        self.write(at, v as u32);
        self.write(at + 4, (v >> 32) as u32);
    }
    fn publish_cycle(&self, at: usize, trb: Trb, cycle: bool) {
        self.pointer(at, trb.pointer);
        self.write(at + 8, trb.status);
        fence(Ordering::Release);
        self.write(at + 12, trb.control | u32::from(cycle));
    }
    fn slot(&self, stride: usize, highest: u32, port: u8, speed: u8, route: wire::Route) {
        self.write(
            INPUT + stride,
            highest << 27 | u32::from(speed) << 20 | u32::from(route.downstream),
        );
        self.write(INPUT + stride + 4, u32::from(port) << 16);
        self.write(INPUT + stride + 8, route.translator);
    }
    fn clear_input(&self) {
        // SAFETY: the previous command completed. This page is reserved
        // exclusively for software until the next command is submitted.
        unsafe { core::ptr::write_bytes(self.word(INPUT), 0, PAGE / 4) };
    }
}

// Command and EP0 each have at most one outstanding submission. Keep
// each TD contiguous by padding the end of the segment with No Op
// Transfer TRBs. Commands are singletons and never need padding.
struct Producer {
    base: usize,
    used: usize,
    cycle: bool,
}
impl Producer {
    fn new(base: usize) -> Self {
        Self {
            base,
            used: 0,
            cycle: true,
        }
    }
    fn dequeue(&self, dma: &Dma) -> u64 {
        dma.bus(self.base + self.used * TRB_BYTES) | u64::from(self.cycle)
    }

    fn queue(&mut self, dma: &Dma, batch: &[Trb]) -> Result<u64> {
        self.queue_segment(dma, batch, PAGE / TRB_BYTES)
    }

    fn queue_segment(&mut self, dma: &Dma, batch: &[Trb], count: usize) -> Result<u64> {
        let end = count - 1;
        if !(1..=3).contains(&batch.len()) {
            return Err("invalid submission");
        }
        let old = self.used;
        let wrap = old + batch.len() > end;
        let cycle = self.cycle ^ wrap;
        let start = if wrap { 0 } else { old };
        // Publish the first TRB last so the xHC never sees a partial TD.
        for (i, t) in batch.iter().enumerate().rev() {
            dma.publish_cycle(self.base + (start + i) * TRB_BYTES, *t, cycle);
        }
        if wrap {
            dma.publish_cycle(
                self.base + end * TRB_BYTES,
                Trb::new(6, dma.bus(self.base), 0, 1 << 1),
                self.cycle,
            );
            for i in (old..end).rev() {
                dma.publish_cycle(self.base + i * TRB_BYTES, Trb::new(8, 0, 0, 0), self.cycle);
            }
        }
        self.cycle = cycle;
        self.used = start + batch.len();
        Ok(dma.bus(self.base + (self.used - 1) * TRB_BYTES))
    }
}

struct Registers(MmioMapping);
impl Registers {
    fn read(&self, at: u64) -> u32 {
        // SAFETY: PnP owns this BAR, Layout validates the register ranges
        // and the mapping checks every aligned DWORD access.
        unsafe { self.0.read32(at).expect("xHCI register") }
    }
    fn write(&self, at: u64, v: u32) {
        // SAFETY: the same exclusive mapping and register bounds apply.
        unsafe { self.0.write32(at, v).expect("xHCI register") }
    }
    fn pointer(&self, at: u64, v: u64) {
        self.write(at, v as u32);
        self.write(at + 4, (v >> 32) as u32);
    }
}
struct Legacy<'a> {
    regs: &'a Registers,
    at: u64,
}

impl wire::LegacyRegisters for Legacy<'_> {
    fn support(&self) -> u32 {
        self.regs.read(self.at)
    }
    fn write_os_byte(&self, byte: u8) {
        let address = self
            .regs
            .0
            .register_address(self.at + 3, 1)
            .expect("OS semaphore");
        // SAFETY: Layout checked this USBLEGSUP capability and its bounds.
        // Section 7.1.1 guarantees byte access independent of BIOS ownership.
        unsafe { (address as *mut u8).write_volatile(byte) };
    }
    fn control(&self) -> u32 {
        self.regs.read(self.at + 4)
    }
    fn write_control(&self, value: u32) {
        self.regs.write(self.at + 4, value);
    }
}

const RING_LEN: usize = 16;
const RING_BYTES: usize = RING_LEN * TRB_BYTES;
// Reports belong to a slot, even if a failed transfer leaves its
// endpoint unusable and a different slot takes over the same channel.
const REPORTS: usize = ERST + 64;
const HUB_REPORT: usize = REPORTS + SLOTS * 64;
// Cover a 10 ms idle tick at 1 kHz without waiting for the polling CPU
// to rearm each transfer. Keep at least one unowned TRB before wrap.
const MOUSE_DEPTH: usize = 12;
const MOUSE_BYTES: usize = RING_LEN * 64;
const _: () = {
    assert!(MOUSE_DEPTH < RING_LEN - 1 && MOUSE_DEPTH + 3 < EVENT_COUNT);
    assert!(MOUSE_REPORTS + SLOTS * MOUSE_BYTES <= BULK_START && PAGE % MOUSE_BYTES == 0);
    assert!(wire::HID_ENDPOINTS * RING_BYTES <= PAGE && RING_BYTES % 64 == 0);
    assert!(REPORTS % 64 == 0 && HUB_REPORT + 64 <= HUB_RING && HUB_RING + RING_BYTES <= PAGE);
};

struct Stream {
    slot: u8,
    port: u8,
    downstream: u8,
    dci: u8,
    packet: usize,
    base: usize,
    report: usize,
    depth: usize,
    index: usize,
    cycle: bool,
}

impl Stream {
    fn offset(&self) -> usize {
        self.base + self.index * TRB_BYTES
    }
    fn buffer(&self, index: usize) -> usize {
        if self.depth == 1 {
            self.report
        } else {
            self.report + 64 * index
        }
    }
    fn publish(&self, dma: &Dma, ahead: usize) {
        let cursor = self.index + ahead;
        let index = cursor % (RING_LEN - 1);
        let cycle = self.cycle ^ (cursor >= RING_LEN - 1);
        let offset = self.base + index * TRB_BYTES;
        if index == RING_LEN - 2 {
            dma.publish_cycle(
                offset + TRB_BYTES,
                Trb::new(6, dma.bus(self.base), 0, 1 << 1),
                cycle,
            );
        }
        let normal = Trb::new(
            1,
            dma.bus(self.buffer(index)),
            self.packet as u32,
            (1 << 5) | (1 << 2),
        );
        dma.publish_cycle(offset, normal, cycle);
    }
    fn arm(&self, dma: &Dma, regs: &Registers, layout: Layout) {
        for ahead in (0..self.depth).rev() {
            self.publish(dma, ahead);
        }
        self.ring(regs, layout);
    }
    fn replenish(&self, dma: &Dma, regs: &Registers, layout: Layout) {
        // completed() consumed the head. Only publish the new tail.
        self.publish(dma, self.depth - 1);
        self.ring(regs, layout);
    }
    fn ring(&self, regs: &Registers, layout: Layout) {
        fence(Ordering::SeqCst);
        regs.write(
            layout.doorbells + 4 * u64::from(self.slot),
            u32::from(self.dci),
        );
    }
    fn completed(&mut self, dma: &Dma, event: Trb, bytes: &mut [u8; 8]) -> Option<usize> {
        if !matches!(event.code(), 1 | 13)
            || event.pointer != dma.bus(self.offset())
            || event.control & 4 != 0
        {
            return None;
        }
        let residual = (event.status & 0x00ff_ffff) as usize;
        let size = self.packet.checked_sub(residual)?;
        let copy = size.min(bytes.len());
        for (i, chunk) in bytes[..copy].chunks_mut(4).enumerate() {
            let word = dma.read(self.buffer(self.index) + 4 * i).to_le_bytes();
            chunk.copy_from_slice(&word[..chunk.len()]);
        }
        self.index += 1;
        if self.index == RING_LEN - 1 {
            self.index = 0;
            self.cycle = !self.cycle;
        }
        Some(size)
    }
}

struct Device {
    port: u8,
    address: u8,
    speed: u8,
    vendor: u16,
    product: u16,
    config: wire::Configuration,
    route: wire::Route,
    standby: Option<input::Standby>,
    storage: Option<storage::Drive>,
}
pub(crate) struct Controller {
    pci: Function,
    saved: u16,
    owner: Option<wire::Ownership>,
    regs: Registers,
    layout: Layout,
    hz: u64,
    dma: Dma,
    commands: Producer,
    event: usize,
    cycle: bool,
    devices: [Option<Device>; SLOTS],
    storage_generation: u64,
    hid: input::Input,
    hub: Option<hub::Hub>,
    hot: hotplug::Hotplug,
}

pub(crate) fn bar_bytes(record: pci::Record) -> Option<u64> {
    if (record.class, record.subclass, record.interface) != (0x0c, 3, 0x30)
        || record.header != 0
        || record.capabilities.malformed
    {
        return None;
    }
    wire::bar_bytes(record.vendor, record.device_id)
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
        let layout = Layout::read(extent.end - extent.start, |at| regs.read(at))?;
        let hz = Clock::calibrate_tsc()?;
        let dma = Dma(pool.allocate(memory, 32)?);
        let commands = Producer::new(COMMAND);
        if layout.scratchpads != 0 {
            // The pool zeroes and pins this run through final handoff.
            // DCBAA entry zero points at the array, never the pages directly.
            let pages = pool.allocate::<[u8; wire::MAX_SCRATCHPADS * PAGE]>(memory, 32)?;
            for i in 0..layout.scratchpads {
                dma.pointer(
                    SCRATCH_ARRAY + i * 8,
                    pages.bus_address() + (i * PAGE) as u64,
                );
            }
            dma.pointer(DCBAA, dma.bus(SCRATCH_ARRAY));
        }
        // Finish fallible allocation and validation before requesting
        // ownership. Never halt or reset a controller on handoff timeout.
        let owner = if let Some(at) = layout.legacy {
            let start = ticks();
            Some(wire::Ownership::acquire(
                &Legacy { regs: &regs, at },
                || ticks().wrapping_sub(start) >= hz,
            )?)
        } else {
            None
        };
        let mut hc = Self {
            pci,
            saved,
            owner,
            regs,
            layout,
            hz,
            dma,
            commands,
            event: 0,
            cycle: true,
            devices: [const { None }; SLOTS],
            storage_generation: 0,
            hid: input::Input::default(),
            hub: None,
            hot: hotplug::Hotplug::default(),
        };
        if let Err(e) = hc.initialize() {
            hc.stop()?;
            return Err(e);
        }
        Ok(hc)
    }
    fn wait(&self, ms: u64, mut ready: impl FnMut() -> bool) -> bool {
        let start = ticks();
        let limit = (self.hz / 1000).saturating_mul(ms);
        while !ready() {
            if ticks().wrapping_sub(start) >= limit {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }
    fn reset(&self) -> Result<()> {
        let op = self.layout.op;
        if !self.wait(1000, || self.regs.read(op + 4) & (1 << 11) == 0) {
            return Err("controller not ready");
        }
        self.regs.write(op, 0);
        if !self.wait(100, || self.regs.read(op + 4) & 1 != 0) {
            return Err("halt timeout");
        }
        self.regs.write(op, 2);
        if !self.wait(1000, || {
            self.regs.read(op) & 2 == 0 && self.regs.read(op + 4) & (1 << 11) == 0
        }) {
            return Err("reset timeout");
        }
        Ok(())
    }
    pub(crate) fn stop(self) -> Result<()> {
        let result = self.reset();
        self.pci.set_command(self.saved & !4);
        if self.pci.command() & 4 != 0 {
            return Err("DMA still enabled");
        }
        // Do not hand firmware a running or unresponsive controller.
        if result.is_ok()
            && let (Some(at), Some(owner)) = (self.layout.legacy, self.owner)
        {
            owner.release(&Legacy {
                regs: &self.regs,
                at,
            });
        }
        result
    }
    fn initialize(&mut self) -> Result<()> {
        let l = self.layout;
        let r = &self.regs;
        self.pci.set_command(self.saved | 0x400);
        self.reset()?;
        if r.read(l.op + 8) & 1 == 0 {
            return Err("4 KiB pages unsupported");
        }
        let d = &self.dma;
        d.pointer(ERST, d.bus(EVENTS));
        d.write(ERST + 8, EVENT_COUNT as u32);
        fence(Ordering::Release);
        r.write(l.op + 0x38, u32::from(l.slots));
        r.pointer(l.op + 0x30, d.bus(DCBAA));
        r.pointer(l.op + 0x18, d.bus(COMMAND) | 1);
        r.write(l.interrupter, 0);
        r.write(l.interrupter + 8, 1);
        r.pointer(l.interrupter + 0x18, d.bus(EVENTS));
        r.pointer(l.interrupter + 0x10, d.bus(ERST));
        self.pci.set_command(self.saved | 0x404);
        if self.pci.command() & 0x406 != 0x406 {
            return Err("PCI command");
        }
        r.write(l.op, 1);
        if !self.wait(100, || r.read(l.op + 4) & 1 == 0) {
            return Err("run timeout");
        }
        self.command(Trb::new(23, 0, 0, 0))?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: xHCI ready ports={} slots={} context={} scratchpads={} legacy={:?}",
            l.ports,
            l.slots,
            l.stride,
            l.scratchpads,
            l.legacy
        );
        let connected = self.connected_ports();
        for port in 1..=l.ports {
            if connected & (1 << (port - 1)) == 0 {
                continue;
            }
            if self.count() == usize::from(l.slots) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: xHCI slot limit at port={port}"
                );
                break;
            }
            if let Some(speed) = self.enable_port(port)? {
                self.enumerate(port, speed, wire::Route::default())?;
            }
        }
        if let Some(mut hub) = self.hub.take() {
            hub.scan(self)?;
            self.hub = Some(hub);
        }
        // The synchronous waiter consumes port events throughout setup.
        // Recheck every root before arming any long-lived DMA transfers.
        for device in self.devices.iter().flatten() {
            if self.regs.read(self.port(device.port)) & 0x0002_0003 != 3 {
                return Err("root changed during enumeration");
            }
        }
        self.start_input(0);
        Ok(())
    }
    fn pop_event(&mut self) -> Option<Trb> {
        let at = EVENTS + self.event * TRB_BYTES;
        let control = self.dma.read(at + 12);
        if control & 1 != u32::from(self.cycle) {
            return None;
        }
        fence(Ordering::Acquire);
        let event = Trb {
            pointer: u64::from(self.dma.read(at)) | (u64::from(self.dma.read(at + 4)) << 32),
            status: self.dma.read(at + 8),
            control,
        };
        self.event += 1;
        if self.event == EVENT_COUNT {
            self.event = 0;
            self.cycle = !self.cycle;
        }
        fence(Ordering::SeqCst);
        self.regs.pointer(
            self.layout.interrupter + 0x18,
            self.dma.bus(EVENTS + self.event * TRB_BYTES) | 8,
        );
        Some(event)
    }
    fn completion(&mut self, expected: u32, ptr: u64, slot: u8) -> Result<Trb> {
        let result = self.wait_completion(expected, ptr, slot, 1, 0);
        if let Err(reason) = result {
            self.hot.fail(reason);
        }
        result
    }

    fn wait_completion(
        &mut self,
        expected: u32,
        ptr: u64,
        slot: u8,
        dci: u8,
        optional_control_trbs: u64,
    ) -> Result<Trb> {
        let start = ticks();
        loop {
            if ticks().wrapping_sub(start) > self.hz {
                return Err("event timeout");
            }
            let Some(event) = self.pop_event() else {
                if self.regs.read(self.layout.op + 4) & 0x1005 != 0 {
                    return Err("controller error");
                }
                core::hint::spin_loop();
                continue;
            };
            let control = event.control;
            if event.kind() == 34 && event.code() == 1 {
                self.port_change(event);
                continue;
            }
            // Even on the target slot the hub's interrupt IN completion
            // may arrive during a synchronous port status request on EP0.
            if event.kind() == 32
                && (expected != 32
                    || slot != event.slot()
                    || (control >> 16) & 31 != u32::from(dci))
            {
                self.hot.defer(event)?;
                continue;
            }
            // The BOT driver handles matched single-TRB completions,
            // including stalls and short packets, on the owning endpoint.
            if dci > 1 && event.kind() == 32 && event.pointer == ptr && control & 4 == 0 {
                return Ok(event);
            }
            // Control TDs are contiguous. Accept a stall only on a TRB
            // in this request, and short packets only on the IN data TRB.
            if optional_control_trbs != 0 && event.kind() == 32 && control & 4 == 0 {
                let offset = ptr.checked_sub(event.pointer);
                if (event.code() == 6
                    && offset.is_some_and(|n| n % 16 == 0 && n / 16 < optional_control_trbs))
                    || (event.code() == 13 && optional_control_trbs == 3 && offset == Some(16))
                {
                    return Ok(event);
                }
            }
            if event.code() != 1
                || event.kind() != expected
                || event.pointer != ptr
                || (slot != 0 && event.slot() != slot)
                || (expected == 32 && control & 4 != 0)
            {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: xHCI unexpected completion kind={} slot={} code={} pointer={:#x}",
                    event.kind(),
                    event.slot(),
                    event.code(),
                    event.pointer
                );
                return Err("completion mismatch");
            }
            return Ok(event);
        }
    }
    fn command(&mut self, trb: Trb) -> Result<u8> {
        let ptr = self.commands.queue(&self.dma, &[trb])?;
        fence(Ordering::SeqCst);
        self.regs.write(self.layout.doorbells, 0);
        Ok(self.completion(33, ptr, trb.slot())?.slot())
    }
    fn port(&self, port: u8) -> u64 {
        self.layout.op + 0x400 + 16 * u64::from(port - 1)
    }
    fn connected_ports(&self) -> u32 {
        // USB 2.0 Fig. 7-29. Allow for attachment after VBUS assertion,
        // then debounce all connected ports together before reset. Only
        // acknowledge CSC, never echo PED or other change bits.
        self.wait(100, || false);
        let mut connected = 0;
        for port in 1..=self.layout.ports {
            let at = self.port(port);
            let status = self.regs.read(at);
            if status & 0x209 == 0x201 {
                if status & (1 << 17) != 0 {
                    self.regs.write(at, (1 << 9) | (1 << 17));
                    self.regs.read(at); // flush the posted acknowledgement
                }
                connected |= 1 << (port - 1);
            }
        }
        if connected != 0 {
            self.wait(100, || false);
        }
        connected
    }

    fn enable_port(&self, port: u8) -> Result<Option<u8>> {
        let at = self.port(port);
        let status = self.regs.read(at);
        if status & 1 == 0 || status & (1 << 17) != 0 {
            let _ = writeln!(Serial::emergency(), "deados: xHCI unstable port={port}");
            return Ok(None);
        }
        if status & 0x208 != 0x200 {
            return Err("port power");
        }
        let super_speed = self.layout.usb3 & (1 << (port - 1)) != 0;
        // USB 3 ports train automatically. USB 2 ports require a reset;
        // do not echo PED (write-one-to-disable) or link state strobe bits.
        if !super_speed {
            self.regs.write(at, (1 << 9) | (1 << 4));
            if !self.wait(250, || self.regs.read(at) & 0x13 == 3) {
                return Err("port reset");
            }
            self.wait(10, || false);
        } else if !self.wait(250, || self.regs.read(at) & 0x1e3 == 3) {
            return Err("USB 3 link");
        }
        let status = self.regs.read(at);
        if status & (1 << 17) != 0 {
            return Ok(None);
        }
        self.regs.write(at, (1 << 9) | (status & 0xfe_0000));
        let speed = ((status >> 10) & 15) as u8;
        if status & 0x21b != 0x203 || !matches!((super_speed, speed), (true, 4) | (false, 1..=3)) {
            return Err("port state");
        }
        Ok(Some(speed))
    }

    fn recover_control(&mut self, slot: u8, ep: &Producer) -> Result<()> {
        let flags = (u32::from(slot) << 24) | (1 << 16);
        self.command(Trb::new(14, 0, 0, flags))?;
        self.command(Trb::new(16, ep.dequeue(&self.dma), 0, flags))?;
        Ok(())
    }

    fn control_out(&mut self, slot: u8, ep: &mut Producer, setup: [u8; 8]) -> Result<()> {
        // A no-data control transfer acknowledges the request with IN status.
        let batch = wire::control_out(setup);
        let ptr = ep.queue(&self.dma, &batch)?;
        fence(Ordering::SeqCst);
        self.regs
            .write(self.layout.doorbells + 4 * u64::from(slot), 1);
        let event = self
            .wait_completion(32, ptr, slot, 1, 2)
            .inspect_err(|reason| self.hot.fail(reason))?;
        if event.code() == 6 {
            self.recover_control(slot, ep)?;
            return Err("control request stalled");
        }
        Ok(())
    }

    fn descriptor(&mut self, slot: u8, ep: &mut Producer, kind: u8, out: &mut [u8]) -> Result<()> {
        let [lo, hi] = (out.len() as u16).to_le_bytes();
        self.control_in(slot, ep, [0x80, 6, 0, kind, 0, 0, lo, hi], out)
    }

    fn control_in(
        &mut self,
        slot: u8,
        ep: &mut Producer,
        setup: [u8; 8],
        out: &mut [u8],
    ) -> Result<()> {
        self.read_control(slot, ep, setup, out, false).map(|_| ())
    }

    fn read_control(
        &mut self,
        slot: u8,
        ep: &mut Producer,
        setup: [u8; 8],
        out: &mut [u8],
        optional: bool,
    ) -> Result<bool> {
        if out.is_empty()
            || out.len() > wire::CONFIG_BYTES
            || usize::from(u16::from_le_bytes([setup[6], setup[7]])) != out.len()
        {
            return Err("control length");
        }
        let request = wire::control_in(setup, self.dma.bus(DATA));
        let status = ep.queue(&self.dma, &request)?;
        fence(Ordering::SeqCst);
        self.regs
            .write(self.layout.doorbells + 4 * u64::from(slot), 1);
        let event = self
            .wait_completion(32, status, slot, 1, if optional { 3 } else { 0 })
            .inspect_err(|reason| self.hot.fail(reason))?;
        match event.code() {
            6 => {
                // xHCI 4.10.2.1.2: reset the halted EP0, skip the rest
                // of this request and resume with the next SETUP packet.
                self.recover_control(slot, ep)?;
                return Ok(false);
            }
            13 => {
                // ISP precedes the final status event. Drain it before
                // another request can use this ring or the DATA page.
                self.completion(32, status, slot)?;
                return Ok(false);
            }
            _ => (),
        }
        for (i, chunk) in out.chunks_mut(4).enumerate() {
            let word = self.dma.read(DATA + 4 * i).to_le_bytes();
            chunk.copy_from_slice(&word[..chunk.len()]);
        }
        Ok(true)
    }

    fn enumerate(&mut self, port: u8, speed: u8, route: wire::Route) -> Result<()> {
        let slot = self.command(Trb::new(9, 0, 0, 0))?;
        if slot == 0 || slot > self.layout.slots {
            self.hot.fail("slot range");
            return Err("slot range");
        }
        let index = usize::from(slot - 1);
        if self.devices[index].is_some() {
            self.hot.fail("duplicate slot");
            return Err("duplicate slot");
        }
        let result = self.setup_slot(slot, port, speed, route);
        // A rejected descriptor after successful transfers is recoverable.
        // On an uncertain completion keep the controller-owned memory pinned.
        if result.is_err() && !self.hot.failed {
            if let Err(reason) = self.release_slot(index) {
                self.hot.fail(reason);
                return Err(reason);
            }
        }
        result
    }

    fn setup_slot(&mut self, slot: u8, port: u8, speed: u8, route: wire::Route) -> Result<()> {
        let index = usize::from(slot - 1);
        let output = OUTPUT + index * PAGE;
        let mut ep = Producer::new(RINGS + index * PAGE);
        let stride = self.layout.stride;
        let initial = match speed {
            4 => 512,
            3 => 64,
            _ => 8,
        };
        let d = &self.dma;
        d.pointer(DCBAA + 8 * usize::from(slot), d.bus(output));
        d.clear_input();
        d.write(INPUT + 4, 3); // Add slot and default control endpoint.
        d.slot(stride, 1, port, speed, route);
        let control = INPUT + 2 * stride;
        d.write(control + 4, (initial << 16) | (4 << 3) | (3 << 1));
        d.pointer(control + 8, d.bus(ep.base) | 1);
        d.write(control + 16, 8);
        let flags = u32::from(slot) << 24;
        self.command(Trb::new(11, d.bus(INPUT), 0, flags))?;
        let state = self.dma.read(output + 12);
        let address = state as u8;
        if state >> 27 != 2
            || !(1..=127).contains(&address)
            || self
                .devices
                .iter()
                .flatten()
                .any(|dev| dev.address == address)
        {
            return Err("slot not addressed");
        }
        // USB 2.0 section 9.2.6.3 address recovery. Full speed EP0 may require
        // Evaluate Context after reading the first eight bytes.
        self.wait(2, || false);
        let mut device = [0; 18];
        let mut packet = initial;
        if speed == 1 {
            self.descriptor(slot, &mut ep, 1, &mut device[..8])?;
            packet = u32::from(wire::packet_size(speed, &device[..8])?);
            if packet != initial {
                let d = &self.dma;
                d.clear_input();
                d.write(INPUT + 4, 2);
                d.write(control + 4, packet << 16);
                self.command(Trb::new(13, d.bus(INPUT), 0, flags))?;
            }
        }
        self.descriptor(slot, &mut ep, 1, &mut device)?;
        if u32::from(wire::packet_size(speed, &device)?) != packet || device[17] == 0 {
            return Err("device descriptor mismatch");
        }
        let mut header = [0; 9];
        self.descriptor(slot, &mut ep, 2, &mut header)?;
        let size = wire::config_size(&header)?;
        let mut bytes = [0; wire::CONFIG_BYTES];
        self.descriptor(slot, &mut ep, 2, &mut bytes[..size])?;
        if bytes[..9] != header {
            return Err("configuration changed");
        }
        let config = wire::configuration(&bytes[..size])?;
        let status = self.regs.read(self.port(port));
        if status & 3 != 3 || status & (1 << 17) != 0 {
            return Err("device disconnected");
        }
        let hub_class = device[4] == 9;
        let storage_candidate = device[4] == 0 && route.downstream == 0;
        let mut device = Device {
            port,
            address,
            speed,
            vendor: u16::from_le_bytes([device[8], device[9]]),
            product: u16::from_le_bytes([device[10], device[11]]),
            config,
            route,
            standby: None,
            storage: None,
        };
        let _ = writeln!(
            Serial::emergency(),
            "deados: USB port={} slot={} address={} speed={} id={:04x}:{:04x} config={} interfaces={} downstream={}",
            device.port,
            slot,
            device.address,
            device.speed,
            device.vendor,
            device.product,
            device.config.value,
            device.config.count,
            route.downstream
        );
        for i in &device.config.interfaces[..device.config.count] {
            let _ = writeln!(
                Serial::emergency(),
                "deados: USB slot={} interface={} class={:02x}/{:02x}/{:02x} interrupt_in={:?}",
                slot,
                i.number,
                i.class,
                i.subclass,
                i.protocol,
                i.interrupt_in.map(|ep| ep.address)
            );
        }
        if hub_class && route.downstream == 0 && self.hub.is_none() {
            self.hub = hub::Hub::configure(self, slot, &device, ep)?;
        } else if storage_candidate && let Some(plan) = storage::Plan::parse(&bytes[..size], speed)
        {
            // USB slot numbers can be reused immediately after Disable
            // Slot. A volume loan must identify the physical connection.
            self.storage_generation = self
                .storage_generation
                .checked_add(1)
                .ok_or("USB storage generation exhausted")?;
            device.storage = Some(storage::Drive::new(slot, plan, ep, self.storage_generation));
        } else {
            device.standby = input::Standby::new(ep, &device);
            self.claim_input(slot, &mut device)?;
        }
        self.devices[index] = Some(device);
        Ok(())
    }
    pub(crate) fn count(&self) -> usize {
        self.devices.iter().flatten().count()
    }
}
