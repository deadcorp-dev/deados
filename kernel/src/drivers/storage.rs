//! Primary-master ATA disk on the selected legacy IDE guest controller, by
//! bus-master DMA or programmed I/O.
use super::{clock::ticks, hal::DmaPool, ide_dma, serial::Serial};
use crate::arch::{in8, in16, out8, read_words, write_words};
use core::fmt::Write;
use deados_kernel::{
    drivers::ide_protocol::{DATA_BYTES, mode_selected},
    io::storage::{Block, Error, SECTOR, check_sectors},
    memory::PhysicalMemory,
};
pub(crate) struct Ata {
    sectors: u64,
    dma_mode: bool,
    /// Present while transfers use DMA. A failed one retires it.
    dma: Option<ide_dma::Engine>,
    /// The last status showed the drive idle and no command followed.
    idle: bool,
    /// The drive may hold writes that are not on the medium yet.
    unflushed: bool,
    /// Sectors in each data block of the multiple-sector commands. One
    /// selects the ordinary commands, which request every sector.
    block: usize,
}
// The sector count register holds eight bits; zero means 256.
const COMMAND_SECTORS: usize = 256;
/// Status reads before a command counts as lost.
pub(super) const POLLS: usize = 2_000_000;
/// An emulated controller completes a command on a thread that each status
/// read holds up. Leave it time to run between two reads.
pub(super) fn pause() {
    for _ in 0..64 {
        core::hint::spin_loop();
    }
}
/// Counter ticks that last at least 400 ns on any processor up to 6 GHz.
const SETTLE: u64 = 2400;
// Device control: the drive's interrupt is off, except while DMA is in use.
const CONTROL: u16 = 0x3f6;
const QUIET: u8 = 2;
const RESET: u8 = 4;
impl Ata {
    /// The caller grants exclusive primary IDE task-file/control ports on the
    /// BSP. No AP, IRQ handler, firmware or second driver may use them.
    pub(crate) unsafe fn probe() -> Result<Self, Error> {
        unsafe {
            out8(CONTROL, QUIET);
            out8(0x1f6, 0xa0);
        }
        Self::delay();
        if matches!(unsafe { in8(0x1f7) }, 0 | 255) {
            return Err(Error::Absent);
        }
        Self::wait(false)?;
        unsafe {
            for port in 0x1f2..=0x1f5 {
                out8(port, 0);
            }
            out8(0x1f7, 0xec);
        }
        Self::wait(true)?;
        let mut words = [0u16; 256];
        for word in &mut words {
            *word = unsafe { in16(0x1f0) };
        }
        Self::wait(false)?;
        if words[0] & 0x8000 != 0
            || words[49] & (1 << 9) == 0
            || words[83] & (1 << 12) == 0
            || words[106] & (1 << 14) != 0
                && words[106] & (1 << 15) == 0
                && words[106] & (1 << 12) != 0
        {
            return Err(Error::Unsupported);
        }
        let sectors = u64::from(words[60]) | (u64::from(words[61]) << 16);
        if sectors == 0 || sectors > 1 << 28 {
            return Err(Error::Unsupported);
        }
        // Word 47 gives the largest block of READ and WRITE MULTIPLE.
        let block = words[47] as u8;
        let multiple = block > 1 && Self::set_multiple(block).is_ok();
        Ok(Self {
            sectors,
            dma_mode: mode_selected(&words),
            dma: None,
            idle: false,
            unflushed: true,
            block: if multiple { block.into() } else { 1 },
        })
    }
    /// Use DMA from now on, if the start of the disk reads the same way.
    /// SAFETY: as for `probe`. The controller serves the same channel, and
    /// its interrupt line stays masked.
    pub(crate) unsafe fn enable_dma(
        &mut self,
        controller: ide_dma::Controller,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<(), &'static str> {
        if !self.dma_mode {
            return Err("no selected transfer mode");
        }
        let mut engine = unsafe { ide_dma::Engine::start(controller, pool, memory) }?;
        let sample = self.sectors.min((DATA_BYTES / SECTOR) as u64);
        let mut sector = [0; SECTOR];
        // Start from the inverse, so that a transfer has to deliver each byte.
        for lba in 0..sample {
            self.read_pio(lba, &mut sector)
                .map_err(|_| "programmed read")?;
            let stale = sector.map(|byte| !byte);
            // SAFETY: the sample fits the engine's buffer; no transfer is live.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    stale.as_ptr(),
                    engine.data().add(lba as usize * SECTOR),
                    SECTOR,
                )
            };
        }
        self.dma = Some(engine);
        // The controller reports completion through the drive's interrupt.
        // SAFETY: the driver owns the control port. The line is masked.
        unsafe { out8(CONTROL, 0) };
        let checked = self.transfer(0, sample as usize * SECTOR, false).is_ok()
            && (0..sample).all(|lba| {
                let engine = self.dma.as_mut().unwrap();
                let mut copy = [0; SECTOR];
                // SAFETY: as above.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        engine.data().add(lba as usize * SECTOR),
                        copy.as_mut_ptr(),
                        SECTOR,
                    )
                };
                self.read_pio(lba, &mut sector).is_ok() && sector == copy
            });
        if checked {
            Ok(())
        } else {
            self.retire_dma();
            Err("test read")
        }
    }
    /// One DMA command between the disk and the start of the engine's buffer.
    fn transfer(&mut self, sector: u64, bytes: usize, write: bool) -> Result<(), Error> {
        self.wait_idle()?;
        let engine = self.dma.as_mut().ok_or(Error::Unsupported)?;
        engine.prepare(bytes, !write)?;
        // The next status read follows the drive's interrupt, so this
        // command needs no settling time.
        Self::issue(sector, bytes / SECTOR, if write { 0xca } else { 0xc8 });
        engine.run()?;
        // Reading the status also clears the drive's interrupt.
        Self::wait(false)?;
        self.idle = true;
        Ok(())
    }
    /// Wait until the drive accepts a command, unless the last one already
    /// left it idle. The caller then issues a command.
    fn wait_idle(&mut self) -> Result<(), Error> {
        if core::mem::take(&mut self.idle) {
            return Ok(());
        }
        Self::wait_command_ready()
    }
    /// Return to programmed I/O. The drive may still hold the failed command,
    /// so reset it. If that fails too, the next command reports it.
    fn retire_dma(&mut self) {
        self.dma = None;
        // SAFETY: the driver owns the channel and the engine is stopped.
        // Hold the reset for 5 us, then give the drive 2 ms to report busy.
        unsafe { out8(CONTROL, QUIET | RESET) };
        for _ in 0..13 {
            Self::delay();
        }
        unsafe { out8(CONTROL, QUIET) };
        for _ in 0..5000 {
            Self::delay();
        }
        unsafe { out8(0x1f6, 0xa0) };
        Self::delay();
        // A reset can clear the block size as well.
        if self.block > 1 && Self::set_multiple(self.block as u8).is_err() {
            self.block = 1;
        }
    }
    fn retry_without_dma(&mut self, error: Error) {
        self.retire_dma();
        let _ = writeln!(
            Serial::emergency(),
            "deados: legacy ATA DMA failed {error:?}, using programmed I/O"
        );
    }
    fn set_multiple(block: u8) -> Result<(), Error> {
        Self::wait_command_ready()?;
        unsafe {
            out8(0x1f2, block);
            out8(0x1f7, 0xc6);
        }
        Self::delay();
        Self::wait(false)
    }
    /// The drive may take 400 ns to report a command or a selection. The
    /// read makes earlier writes reach it. More reads would also pass the
    /// time, but each can take microseconds in a virtual machine.
    fn delay() {
        let _ = unsafe { in8(CONTROL) };
        let start = ticks();
        while ticks().wrapping_sub(start) < SETTLE {
            core::hint::spin_loop();
        }
    }
    fn wait(data: bool) -> Result<(), Error> {
        Self::wait_status(data, false)
    }
    fn wait_command_ready() -> Result<(), Error> {
        // ATA status ERR describes the completed command and clears when
        // another command is written. Only the pre-command idle check can
        // disregard that stale bit; current-command errors still fail.
        // Never issue a command with BSY/DRQ set or device fault asserted.
        Self::wait_status(false, true)
    }
    fn wait_status(data: bool, command_ready: bool) -> Result<(), Error> {
        for _ in 0..POLLS {
            let status = unsafe { in8(0x1f7) };
            if matches!(status, 0 | 255) {
                return Err(Error::Absent);
            }
            if status & 0x80 != 0 {
                pause();
                continue;
            }
            if status & 0x20 != 0 || status & 1 != 0 && (!command_ready || status & 8 != 0) {
                return Err(Error::Device);
            }
            if (status & 8 != 0) == data {
                return Ok(());
            }
        }
        Err(Error::Timeout)
    }
    fn command(sector: u64, count: usize, command: u8) -> Result<(), Error> {
        Self::wait_command_ready()?;
        Self::issue(sector, count, command);
        Self::delay();
        Ok(())
    }
    /// The drive is ready. `probe` selected drive 0 and nothing selects the
    /// other one. ATA/ATAPI-6 9.3 then allows all parameters and the command
    /// without a wait, and asks for 400 ns before the next status read.
    fn issue(sector: u64, count: usize, command: u8) {
        unsafe {
            out8(0x1f6, 0xe0 | ((sector >> 24) as u8 & 15));
            out8(0x1f2, count as u8);
            out8(0x1f3, sector as u8);
            out8(0x1f4, (sector >> 8) as u8);
            out8(0x1f5, (sector >> 16) as u8);
            out8(0x1f7, command);
        }
    }
    /// The caller has checked the range.
    fn read_pio(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        let command = if self.block > 1 { 0xc4 } else { 0x20 };
        for (i, group) in output.chunks_mut(COMMAND_SECTORS * SECTOR).enumerate() {
            let first = sector + (i * COMMAND_SECTORS) as u64;
            Self::command(first, group.len() / SECTOR, command)?;
            for block in group.chunks_mut(self.block * SECTOR) {
                Self::wait(true)?;
                // SAFETY: the exclusive ATA data port signaled DRQ for this block.
                unsafe { read_words(0x1f0, block) };
                Self::delay();
            }
            Self::wait(false)?;
        }
        Ok(())
    }
    fn write_pio(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        let command = if self.block > 1 { 0xc5 } else { 0x30 };
        for (i, group) in input.chunks(COMMAND_SECTORS * SECTOR).enumerate() {
            let first = sector + (i * COMMAND_SECTORS) as u64;
            Self::command(first, group.len() / SECTOR, command)?;
            for block in group.chunks(self.block * SECTOR) {
                Self::wait(true)?;
                // SAFETY: the exclusive ATA data port signaled DRQ for this block.
                unsafe { write_words(0x1f0, block) };
                Self::delay();
            }
            Self::wait(false)?;
        }
        Ok(())
    }
}
impl Block for Ata {
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.read_sectors(sector, output)
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.write_sectors(sector, input)
    }
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        check_sectors(self.sectors, sector, output.len())?;
        let mut done = 0;
        while self.dma.is_some() && done < output.len() {
            let first = sector + (done / SECTOR) as u64;
            let bytes = (output.len() - done).min(DATA_BYTES);
            if let Err(error) = self.transfer(first, bytes, false) {
                self.retry_without_dma(error);
            } else if let Some(engine) = &mut self.dma {
                // SAFETY: the finished transfer filled this part of the buffer.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        engine.data(),
                        output[done..done + bytes].as_mut_ptr(),
                        bytes,
                    )
                };
                done += bytes;
            }
        }
        self.read_pio(sector + (done / SECTOR) as u64, &mut output[done..])
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        check_sectors(self.sectors, sector, input.len())?;
        self.unflushed = true;
        let mut done = 0;
        while let Some(engine) = &mut self.dma
            && done < input.len()
        {
            let group = &input[done..input.len().min(done + DATA_BYTES)];
            // SAFETY: the group fits the buffer and no transfer is live.
            unsafe { core::ptr::copy_nonoverlapping(group.as_ptr(), engine.data(), group.len()) };
            match self.transfer(sector + (done / SECTOR) as u64, group.len(), true) {
                Ok(()) => done += group.len(),
                Err(error) => self.retry_without_dma(error),
            }
        }
        self.write_pio(sector + (done / SECTOR) as u64, &input[done..])
    }
    fn flush(&mut self) -> Result<(), Error> {
        if !self.unflushed {
            return Ok(());
        }
        self.wait_idle()?;
        unsafe {
            out8(0x1f7, 0xe7);
        }
        Self::delay();
        Self::wait(false)?;
        self.idle = true;
        self.unflushed = false;
        Ok(())
    }
}

/// Disposable verification images only. Compare the digest against the
/// host fixture and require identical bounds on both USB transports.
pub(super) fn verify_usb_reads(disk: &mut impl Block) -> Result<u32, &'static str> {
    let sectors = disk.sectors();
    if sectors < 105 {
        return Err("USB verification capacity");
    }
    let mut data = [0; deados_kernel::drivers::usb_storage::MAX_TRANSFER + SECTOR];
    let mut digest = 2166136261u32;
    // Exercise repeated submissions and a final read across transfer boundaries.
    for n in 0..=40 {
        let (lba, len) = if n == 40 {
            (sectors - 65, data.len())
        } else {
            (n, SECTOR)
        };
        disk.read_sectors(lba, &mut data[..len])
            .map_err(|_| "USB verification read")?;
        for &byte in &data[..len] {
            digest = (digest ^ u32::from(byte)).wrapping_mul(16777619);
        }
    }
    if disk.read_sectors(sectors - 64, &mut data) != Err(Error::Range)
        || disk.read_sectors(0, &mut data[..511]) != Err(Error::Range)
        || disk.write_sectors(0, &data) != Err(Error::Unsupported)
    {
        return Err("USB verification bounds");
    }
    Ok(digest)
}

// Common runtime block owner. Filesystems and paging do not select a PCI
// transport themselves; the PnP/boot lane donates an already admitted disk.
pub(crate) const DATA_DISKS: usize = 4;
pub(crate) const DISKS: usize = DATA_DISKS + 1;
pub(crate) enum Disk {
    Virtio(super::virtblk::Disk),
    Ahci(super::ahci::Disk),
    Usb(super::xhci::UsbDisk),
    Ehci(super::ehci::UsbDisk),
    Sd(super::sdhci::Disk),
}
macro_rules! transport {
    ($this:expr, $d:ident => $call:expr) => {
        match $this {
            Disk::Virtio($d) => $call,
            Disk::Ahci($d) => $call,
            Disk::Usb($d) => $call,
            Disk::Ehci($d) => $call,
            Disk::Sd($d) => $call,
        }
    };
}
impl Disk {
    pub(crate) fn enable_usb_writes(&mut self) {
        match self {
            Self::Usb(d) => d.enable_writes(),
            Self::Ehci(d) => d.enable_writes(),
            _ => {}
        }
    }

    pub(crate) fn restrict_usb(&mut self) {
        match self {
            Self::Usb(d) => d.restrict(),
            Self::Ehci(d) => d.restrict(),
            _ => {}
        }
    }

    pub(crate) fn usb_partition(&self, part: deados_kernel::io::partition::Partition) -> Option<Self> {
        match self {
            Self::Usb(d) => d.partition(part).map(Self::Usb),
            Self::Ehci(d) => d.partition(part).map(Self::Ehci),
            _ => None,
        }
    }

    pub(crate) fn writable(&self) -> bool {
        transport!(self,d=>d.writable())
    }
    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        transport!(self,d=>d.stop())
    }
}
impl Block for Disk {
    fn media_offset(&self) -> u64 {
        transport!(self,d=>d.media_offset())
    }
    fn sectors(&self) -> u64 {
        transport!(self,d=>d.sectors())
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        transport!(self,d=>d.read(sector,output))
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        transport!(self,d=>d.write(sector,input))
    }
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        transport!(self,d=>d.read_sectors(sector,output))
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        transport!(self,d=>d.write_sectors(sector,input))
    }
    fn replacement_pages(&self) -> usize {
        transport!(self,d=>d.replacement_pages())
    }
    fn stage_write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        transport!(self,d=>d.stage_write_sectors(sector,input))
    }
    fn complete_staged_writes(&mut self) -> Result<(), Error> {
        transport!(self,d=>d.complete_staged_writes())
    }
    fn abort_staged_writes(&mut self) {
        transport!(self,d=>d.abort_staged_writes())
    }
    fn flush(&mut self) -> Result<(), Error> {
        transport!(self,d=>d.flush())
    }
}
