//! RTL8139 legacy/C-mode, PIO registers and 32-bit bus-master DMA.
//! Hardware reference: Realtek RTL8139C datasheet. Compatible driver
//! sequencing reference: ReactOS rtl8139 (see licenses/reactos/NOTICE.md).
use crate::{
    arch::{in8, in16, in32, out8, out16, out32},
    drivers::pci::Function,
};
use core::{
    ptr,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::net::FRAME_BYTES;

const RING: usize = 32768;
const RX_BYTES: usize = RING + 16 + 2048;
const TX_BYTES: usize = 1536;
const TX_SLOTS: usize = 4;
// Permanently reserved as part of the kernel image, below 4 GiB and
// supervisor-only. No Rust reference aliases DMA, only bounded volatile access.
#[repr(C, align(256))]
struct Dma {
    rx: [u8; RX_BYTES],
    tx: [[u8; TX_BYTES]; TX_SLOTS],
}
static mut DMA: Dma = Dma {
    rx: [0; RX_BYTES],
    tx: [[0; TX_BYTES]; TX_SLOTS],
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Adapter {
    pub(crate) pci: Function,
    pub(crate) port: u16,
}
impl Adapter {
    pub(crate) fn find() -> Option<Self> {
        let pci = super::pci::find(0x10ec, 0x8139, 0x0200)?;
        let bar = pci.read(0x10);
        let address = bar & !3;
        // RTL8139 I/O BAR is 256 bytes. Reject unassigned, non I/O,
        // misaligned, out-of-range and PCI configuration port overlaps.
        if bar & 1 == 0
            || address < 0x1000
            || address > 0xff00
            || address & 0xff != 0
            || address == 0xcf00
        {
            return None;
        }
        Some(Self {
            pci,
            port: address as u16,
        })
    }
}

pub(crate) struct Rtl8139 {
    adapter: Adapter,
    original_command: u16,
    rx_offset: usize,
    next_tx: usize,
    pub(crate) mac: [u8; 6],
    pub(crate) received: u64,
    pub(crate) submitted: u64,
    pub(crate) dropped: u64,
}
impl Rtl8139 {
    // Caller owns the PCI function, matching I/O ports and permanent DMA
    // storage. There is only one instance per boot; NIC IRQs stay masked.
    pub(crate) unsafe fn start(adapter: Adapter) -> Result<Self, u32> {
        let original_command = adapter.pci.command();
        let mut this = Self {
            adapter,
            original_command,
            rx_offset: 0,
            next_tx: 0,
            mac: [0; 6],
            received: 0,
            submitted: 0,
            dropped: 0,
        };
        // Disable PCI bus master until the receive and transmit bases are set.
        adapter.pci.set_command((original_command | 1) & !4);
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
            .set_command((self.original_command | 1) & !4);
        self.reset()?;
        let rx = unsafe { (&raw mut DMA.rx).cast::<u8>() };
        let tx = unsafe { (&raw mut DMA.tx).cast::<u8>() };
        if (rx as usize)
            .checked_add(RX_BYTES)
            .is_none_or(|end| end > u32::MAX as usize)
            || (tx as usize)
                .checked_add(TX_BYTES * TX_SLOTS)
                .is_none_or(|end| end > u32::MAX as usize)
        {
            return Err(0xc00000bb);
        }
        self.w32(0x30, rx as u32);
        for index in 0..TX_SLOTS {
            self.w32(
                0x20 + (index * 4) as u16,
                (tx as usize + index * TX_BYTES) as u32,
            );
        }
        self.rx_offset = 0;
        self.next_tx = 0;
        self.w16(0x38, 0xfff0);
        self.w16(0x3e, 0xffff);
        self.w8(0x37, 0x0c);
        // 32 KiB ring, linear spill into the allocated tail (WRAP), 512 B
        // FIFO threshold, unlimited Rx DMA burst; directed + broadcast only.
        self.w32(0x44, (2 << 11) | (1 << 7) | (7 << 8) | (5 << 13) | 0x0a);
        self.w32(0x40, 7 << 8);
        self.adapter.pci.set_command(self.original_command | 5);
        if self.adapter.pci.command() & 5 != 5 || self.r8(0x37) & 0x0c != 0x0c {
            return Err(0xc0000185);
        }
        Ok(())
    }
    pub(crate) fn link(&self) -> bool {
        self.r8(0x58) & 4 == 0
    }

    pub(crate) fn transmit(&mut self, input: &[u8]) -> bool {
        if !(14..=FRAME_BYTES).contains(&input.len()) {
            return false;
        }
        let Some(index) = (0..TX_SLOTS)
            .map(|i| (self.next_tx + i) % TX_SLOTS)
            .find(|&i| self.r32(0x10 + (i * 4) as u16) & (1 << 13) != 0)
        else {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        };
        let length = input.len().max(60);
        let base = unsafe { (&raw mut DMA.tx).cast::<u8>() };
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
        self.submitted = self.submitted.saturating_add(1);
        true
    }

    pub(crate) fn receive(&mut self, output: &mut [u8; FRAME_BYTES]) -> Result<Option<usize>, u32> {
        let interrupt = self.r16(0x3e);
        if interrupt & 0x8050 != 0 {
            // Overflow or PCI error: reset with bus mastering off. Never trust
            // a possibly corrupted producer pointer or use a stale packet.
            self.dropped = self.dropped.saturating_add(1);
            self.initialize()?;
            return Ok(None);
        }
        if self.r8(0x37) & 1 != 0 {
            self.w16(0x3e, interrupt);
            return Ok(None);
        }
        let base = unsafe { (&raw const DMA.rx).cast::<u8>() };
        let mut header = [0u8; 4];
        unsafe {
            for (i, byte) in header.iter_mut().enumerate() {
                *byte = ptr::read_volatile(base.add(self.rx_offset + i));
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
            unsafe {
                // rx_offset is four-byte aligned and less than RING. Valid
                // lengths cannot extend beyond the allocated linear spill.
                for (i, byte) in output[..length].iter_mut().enumerate() {
                    *byte = ptr::read_volatile(base.add(self.rx_offset + 4 + i));
                }
            }
            self.received = self.received.saturating_add(1);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
        self.rx_offset = (self.rx_offset + 4 + size + 3) & !3;
        self.rx_offset %= RING;
        fence(Ordering::SeqCst);
        self.w16(0x38, (self.rx_offset as u16).wrapping_sub(16));
        self.w16(0x3e, interrupt);
        Ok(valid.then_some(length))
    }
    pub(crate) fn stop(&mut self) -> Result<(), u32> {
        self.w16(0x3c, 0);
        self.w8(0x37, 0);
        self.adapter
            .pci
            .set_command((self.original_command | 1) & !4);
        let result = self.reset();
        self.adapter.pci.set_command(self.original_command & !4);
        if self.adapter.pci.command() & 4 != 0 {
            return Err(0xc0000185);
        }
        result
    }
}
