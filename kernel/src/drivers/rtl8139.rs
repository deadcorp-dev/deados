//! RTL8139 legacy/C-mode, PIO registers and 32-bit bus-master DMA.
//! Hardware reference: Realtek RTL8139C datasheet. Compatible driver
//! sequencing reference: ReactOS rtl8139 (see licenses/reactos/NOTICE.md).
use crate::{
    arch::{in8, in16, in32, out8, out16, out32},
    drivers::{pci::Function, hal::{DmaBuffer, DmaPool}},
};
use core::{
    ptr,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::{
    drivers::rtl8139_protocol::{RX_BYTES, ReceiveRing},
    net::FRAME_BYTES, memory::PhysicalMemory,
};

const TX_BYTES: usize = 1536;
const TX_SLOTS: usize = 4;
// Permanently reserved as part of the kernel image, below 4 GiB and
// supervisor-only. No Rust reference aliases DMA, only bounded volatile access.
#[repr(C, align(256))]
struct Dma {
    rx: [u8; RX_BYTES],
    tx: [[u8; TX_BYTES]; TX_SLOTS],
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Adapter {
    pub(crate) pci: Function,
    pub(crate) port: u16,
}
impl Adapter {
    pub(crate) fn from_record(record: super::pci::Record, inventory: &super::pci::Inventory) -> Option<Self> {
        if !record.matches(0x10ec, 0x8139, 0x0200) { return None; }
        let port = record.bars[0]?.ports(256, 256)?;
        Some(Self { pci: inventory.function(record), port })
    }
}

pub(crate) struct Rtl8139 {
    adapter: Adapter,
    dma: DmaBuffer<Dma>,
    original_command: u16,
    rx: ReceiveRing,
    next_tx: usize,
    // Transmit slots not yet known to be finished, `next_tx` being the oldest
    // when all are in use.
    busy: usize,
    pub(crate) mac: [u8; 6],
    pub(crate) received: u64,
    pub(crate) submitted: u64,
    pub(crate) dropped: u64,
}
impl Rtl8139 {
    // Caller owns the PCI function, matching I/O ports and permanent DMA
    // storage for this instance. NIC IRQs stay masked.
    pub(crate) unsafe fn start(adapter: Adapter, pool: &mut DmaPool, memory: &mut PhysicalMemory<'_>) -> Result<Self, u32> {
        let dma = pool.allocate(memory, 32).map_err(|_| 0xc000009au32)?;
        let original_command = adapter.pci.command();
        let mut this = Self {
            adapter,
            dma,
            original_command,
            rx: ReceiveRing::default(),
            next_tx: 0,
            busy: 0,
            mac: [0; 6],
            received: 0,
            submitted: 0,
            dropped: 0,
        };
        // Disable PCI bus master until the receive and transmit bases are set.
        adapter.pci.set_command((original_command | 0x401) & !4);
        this.w8(0x52, 0);
        if this.initialize().is_err() {
            let _ = this.stop();
            return Err(0xc0000185);
        }
        for i in 0..6 {
            this.mac[i] = this.r8(i as u16);
        }
        if this.mac == [0; 6] || this.mac[0] & 1 != 0 {
            let _ = this.stop();
            return Err(0xc0000185);
        }
        Ok(this)
    }
    fn r8(&self, offset: u16) -> u8 {
        unsafe { in8(self.adapter.port + offset) }
    }
    fn r16(&self, offset: u16) -> u16 {
        unsafe { in16(self.adapter.port + offset) }
    }
    fn r32(&self, offset: u16) -> u32 {
        unsafe { in32(self.adapter.port + offset) }
    }
    fn w8(&self, offset: u16, value: u8) {
        unsafe { out8(self.adapter.port + offset, value) }
    }
    fn w16(&self, offset: u16, value: u16) {
        unsafe { out16(self.adapter.port + offset, value) }
    }
    fn w32(&self, offset: u16, value: u32) {
        unsafe { out32(self.adapter.port + offset, value) }
    }
    fn reset(&self) -> Result<(), u32> {
        self.w16(0x3c, 0);
        self.w8(0x37, 0x10);
        for _ in 0..100_000 {
            if self.r8(0x37) & 0x10 == 0 {
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(0xc00000b5)
    }
    fn initialize(&mut self) -> Result<(), u32> {
        self.adapter
            .pci
            .set_command((self.original_command | 0x401) & !4);
        self.reset()?;
        let rx = unsafe { (&raw mut (*self.dma.as_ptr()).rx).cast::<u8>() };
        let tx = unsafe { (&raw mut (*self.dma.as_ptr()).tx).cast::<u8>() };
        // The device receives bus addresses; the allocator keeps them below 4 GiB.
        let rx_bus = self.dma.bus_address_of(rx);
        let tx_bus = self.dma.bus_address_of(tx);
        self.w32(0x30, rx_bus as u32);
        for index in 0..TX_SLOTS {
            self.w32(
                0x20 + (index * 4) as u16,
                (tx_bus + (index * TX_BYTES) as u64) as u32,
            );
        }
        // Bus mastering is off, so nothing else writes the buffer.
        self.clear(0..RX_BYTES);
        self.rx = ReceiveRing::default();
        self.next_tx = 0;
        self.busy = 0;
        // The receiver starts last. A frame accepted while bus mastering is
        // off would count as received without reaching the buffer.
        self.adapter.pci.set_command(self.original_command | 0x405);
        self.w16(0x38, 0xfff0);
        self.w16(0x3e, 0xffff);
        self.w8(0x37, 0x0c);
        // 64 KiB ring, 512 B FIFO threshold, unlimited Rx DMA burst;
        // directed + broadcast only.
        self.w32(0x44, (3 << 11) | (7 << 8) | (5 << 13) | 0x0a);
        self.w32(0x40, 7 << 8);
        if self.adapter.pci.command() & 5 != 5 || self.r8(0x37) & 0x0c != 0x0c {
            return Err(0xc0000185);
        }
        Ok(())
    }
    fn rx_word(&self, offset: usize) -> *mut u32 {
        assert!(offset % 4 == 0 && offset < RX_BYTES);
        unsafe { (&raw mut (*self.dma.as_ptr()).rx).cast::<u8>().add(offset).cast() }
    }
    // The caller owns these bytes: the device may not write them.
    fn clear(&self, bytes: core::ops::Range<usize>) {
        for offset in bytes.step_by(4) {
            unsafe { ptr::write_volatile(self.rx_word(offset), 0) };
        }
    }
    pub(crate) fn link(&self) -> bool {
        self.r8(0x58) & 4 == 0
    }

    /// Whether a frame can be sent now. The device finishes slots in order.
    pub(crate) fn ready(&mut self) -> bool {
        if self.busy == TX_SLOTS && self.r32(0x10 + (self.next_tx * 4) as u16) & (1 << 13) != 0 {
            self.busy -= 1;
        }
        self.busy < TX_SLOTS
    }

    pub(crate) fn transmit(&mut self, input: &[u8]) -> bool {
        if !(14..=FRAME_BYTES).contains(&input.len()) {
            return false;
        }
        if !self.ready() {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        let index = self.next_tx;
        let length = input.len().max(60);
        let base = unsafe { (&raw mut (*self.dma.as_ptr()).tx).cast::<u8>() };
        // The descriptor reports host ownership before this buffer is written.
        unsafe {
            let buffer = base.add(index * TX_BYTES);
            for i in 0..length {
                ptr::write_volatile(buffer.add(i), input.get(i).copied().unwrap_or(0));
            }
        }
        fence(Ordering::SeqCst);
        self.w32(0x10 + (index * 4) as u16, (8 << 16) | length as u32);
        self.next_tx = (index + 1) % TX_SLOTS;
        self.busy += 1;
        self.submitted = self.submitted.saturating_add(1);
        true
    }

    pub(crate) fn receive(&mut self, output: &mut [u8; FRAME_BYTES]) -> Result<Option<usize>, u32> {
        // The pump polls up to a thousand times a second, and in a VM every
        // register read is an exit. An empty ring shows in memory.
        let offset = self.rx.offset();
        if !self.rx.needs_registers(unsafe { ptr::read_volatile(self.rx_word(offset)) }) {
            return Ok(None);
        }
        let mut interrupt = self.r16(0x3e);
        if interrupt & 0x8000 != 0 {
            // PCI error: reset with bus mastering off. Never trust a possibly
            // corrupted producer pointer or use a stale packet.
            self.dropped = self.dropped.saturating_add(1);
            self.initialize()?;
            return Ok(None);
        }
        if interrupt & 0x50 != 0 {
            // Overflow: newer packets were lost, but those in the ring are
            // whole. The receiver resumes when CAPR moves and both the ring's
            // overflow bit and ROK are acknowledged (RTL8139 programming guide).
            self.dropped = self.dropped.saturating_add(1);
            interrupt |= 0x11;
        }
        if self.r8(0x37) & 1 != 0 {
            // Status bits are write-one-to-clear. An idle poll skips the
            // write, which would be another port access.
            if interrupt != 0 {
                self.w16(0x3e, interrupt);
            }
            return Ok(None);
        }
        let base = unsafe { (&raw const (*self.dma.as_ptr()).rx).cast::<u8>() };
        let mut header = [0u8; 4];
        unsafe {
            for (i, byte) in header.iter_mut().enumerate() {
                *byte = ptr::read_volatile(base.add(offset + i));
            }
        }
        let status = u16::from_le_bytes([header[0], header[1]]);
        let size = u16::from_le_bytes([header[2], header[3]]) as usize;
        if size == 0xfff0 {
            return Ok(None);
        } // DMA not yet complete.
        if !(18..=FRAME_BYTES + 4).contains(&size) {
            self.dropped = self.dropped.saturating_add(1);
            self.initialize()?;
            return Ok(None);
        }
        let length = size - 4; // device supplies the Ethernet FCS, stack does not.
        let valid = status & 0x3f == 1;
        if valid {
            fence(Ordering::Acquire);
            let bytes = self.rx.packet(length).into_iter().flatten();
            for (byte, at) in output[..length].iter_mut().zip(bytes) {
                // SAFETY: the positions stay inside the ring.
                *byte = unsafe { ptr::read_volatile(base.add(at)) };
            }
            self.received = self.received.saturating_add(1);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
        // The packet's bytes stay ours until CAPR moves past them.
        let (used, pointer) = self.rx.release(size);
        for part in used {
            self.clear(part);
        }
        fence(Ordering::SeqCst);
        self.w16(0x38, pointer);
        self.w16(0x3e, interrupt);
        Ok(valid.then_some(length))
    }
    pub(crate) fn stop(&mut self) -> Result<(), u32> {
        self.w16(0x3c, 0);
        self.w8(0x37, 0);
        self.adapter
            .pci
            .set_command((self.original_command | 0x401) & !4);
        let result = self.reset();
        self.adapter.pci.set_command(self.original_command & !4);
        if self.adapter.pci.command() & 4 != 0 {
            return Err(0xc0000185);
        }
        result
    }
}
