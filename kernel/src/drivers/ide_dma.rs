//! Bus-master engine of the legacy primary IDE channel, one polled transfer
//! at a time. The ATA driver owns the task file and the drive's interrupt.
use super::{
    hal::{DmaBuffer, DmaPool},
    pci::{self, Function},
};
use crate::arch::{in8, out8, out32};
use core::{
    mem::offset_of,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::{
    drivers::ide_protocol::{self as protocol, DATA_BYTES, DESCRIPTORS, Progress},
    io::storage::Error,
    memory::PhysicalMemory,
};

const COMMAND: u16 = 0;
const STATUS: u16 = 2;
const TABLE: u16 = 4;
const START: u8 = 1;
const TO_MEMORY: u8 = 1 << 3;
const IO_SPACE: u16 = 1;
const BUS_MASTER: u16 = 1 << 2;

/// The PCI function behind the legacy ports. Finding it changes nothing.
#[derive(Clone, Copy)]
pub(crate) struct Controller {
    pci: Function,
    pub(crate) port: u16,
}
impl Controller {
    pub(crate) fn find(inventory: &pci::Inventory) -> Option<Self> {
        inventory.records().find_map(|record| {
            let pci = inventory.function(record);
            let port = protocol::registers(&record, pci.read(0x2c))?;
            (pci.command() & IO_SPACE != 0).then_some(Self { pci, port })
        })
    }
}

#[repr(C, align(4096))]
struct Dma {
    data: [u8; DATA_BYTES],
    table: [[u32; 2]; DESCRIPTORS],
}
// The table starts a page, so it cannot cross a 64 KiB boundary either.
const _: () = assert!(offset_of!(Dma, table) % 4096 == 0);

/// Dropping the engine stops it and disables bus mastering. The DMA pool
/// keeps the buffer, so a transfer that will not stop cannot reach reused RAM.
pub(crate) struct Engine {
    controller: Controller,
    dma: DmaBuffer<Dma>,
    /// The direction bit in the command register.
    direction: u8,
    /// Written back with each change of the status register.
    drives: u8,
}
impl Engine {
    /// SAFETY: the caller owns the primary channel, no transfer is live and
    /// the primary IDE interrupt line stays masked.
    pub(crate) unsafe fn start(
        controller: Controller,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Self, &'static str> {
        let engine = Self {
            controller,
            dma: pool.allocate::<Dma>(memory, 32)?,
            direction: 0,
            // SAFETY: a status read has no side effects.
            drives: unsafe { in8(controller.port + STATUS) } & protocol::DRIVES,
        };
        // Firmware may have left a transfer behind.
        engine.stop();
        let pci = controller.pci;
        pci.set_command(pci.command() | BUS_MASTER);
        if !engine.enabled() {
            return Err("PCI bus mastering");
        }
        Ok(engine)
    }
    fn enabled(&self) -> bool {
        let wanted = IO_SPACE | BUS_MASTER;
        self.controller.pci.command() & wanted == wanted
    }
    fn stop(&self) {
        // SAFETY: this engine exclusively owns the bus-master registers.
        unsafe { out8(self.controller.port + COMMAND, self.direction) };
    }
    /// The buffer of `DATA_BYTES`. No transfer is live between calls.
    pub(crate) fn data(&mut self) -> *mut u8 {
        self.dma.as_ptr().cast()
    }
    /// Describe the next transfer, before the drive receives its command.
    pub(crate) fn prepare(&mut self, bytes: usize, to_memory: bool) -> Result<(), Error> {
        if !self.enabled() {
            return Err(Error::Device);
        }
        let base = self.dma.bus_address();
        let table = protocol::descriptors(base, bytes).ok_or(Error::Range)?;
        let direction = if to_memory { TO_MEMORY } else { 0 };
        let port = self.controller.port;
        // SAFETY: the pinned table and the registers belong to this engine,
        // and the engine is stopped.
        unsafe {
            (&raw mut (*self.dma.as_ptr()).table).write_volatile(table);
            out32(port + TABLE, (base + offset_of!(Dma, table) as u64) as u32);
            if direction != self.direction {
                self.direction = direction;
                out8(port + COMMAND, direction);
            }
            out8(port + STATUS, self.drives | protocol::CLEAR);
        }
        Ok(())
    }
    /// Transfer the prepared data once the drive has its command. The
    /// caller still checks the drive's own status.
    pub(crate) fn run(&mut self) -> Result<(), Error> {
        let port = self.controller.port;
        fence(Ordering::SeqCst);
        // SAFETY: `prepare` described pinned memory of this engine.
        unsafe { out8(port + COMMAND, self.direction | START) };
        let mut result = Err(Error::Timeout);
        for _ in 0..super::storage::POLLS {
            match protocol::progress(unsafe { in8(port + STATUS) }) {
                Progress::Busy => super::storage::pause(),
                Progress::Done => {
                    result = Ok(());
                    break;
                }
                Progress::Failed => {
                    result = Err(Error::Device);
                    break;
                }
            }
        }
        self.stop();
        fence(Ordering::SeqCst);
        result
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
        let pci = self.controller.pci;
        pci.set_command(pci.command() & !BUS_MASTER);
    }
}
