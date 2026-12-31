//! Primary-master ATA PIO for the selected legacy IDE guest controller.
use crate::arch::{in8, in16, out8, read_words, write_words};
use deados_kernel::io::storage::{Block, Error, SECTOR, check_sectors};
pub(crate) struct Ata {
    sectors: u64,
    /// Sectors in each data block of the multiple-sector commands. One
    /// selects the ordinary commands, which request every sector.
    block: usize,
}
// The sector count register holds eight bits; zero means 256.
const COMMAND_SECTORS: usize = 256;
const BUSY_SPINS: usize = 64;
impl Ata {
    /// The caller grants exclusive primary IDE task-file/control ports on the
    /// BSP. No AP, DMA, IRQ handler, firmware or second driver may use them.
    pub(crate) unsafe fn probe() -> Result<Self, Error> {
        unsafe {
            out8(0x3f6, 2);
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
            block: if multiple { block.into() } else { 1 },
        })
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
    fn delay() {
        for _ in 0..4 {
            let _ = unsafe { in8(0x3f6) };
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
        for _ in 0..2_000_000 {
            let status = unsafe { in8(0x1f7) };
            if matches!(status, 0 | 255) {
                return Err(Error::Absent);
            }
            if status & 0x80 != 0 {
                // An emulated controller completes the command on a thread
                // that each status read holds up. Leave it time to run.
                for _ in 0..BUSY_SPINS {
                    core::hint::spin_loop();
                }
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
    fn command(&mut self, sector: u64, count: usize, command: u8) -> Result<(), Error> {
        Self::wait_command_ready()?;
        unsafe {
            out8(0x1f6, 0xe0 | ((sector >> 24) as u8 & 15));
        }
        Self::delay();
        unsafe {
            out8(0x1f2, count as u8);
            out8(0x1f3, sector as u8);
            out8(0x1f4, (sector >> 8) as u8);
            out8(0x1f5, (sector >> 16) as u8);
            out8(0x1f7, command);
        }
        Self::delay();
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
        let command = if self.block > 1 { 0xc4 } else { 0x20 };
        for (i, group) in output.chunks_mut(COMMAND_SECTORS * SECTOR).enumerate() {
            let first = sector + (i * COMMAND_SECTORS) as u64;
            self.command(first, group.len() / SECTOR, command)?;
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
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        check_sectors(self.sectors, sector, input.len())?;
        let command = if self.block > 1 { 0xc5 } else { 0x30 };
        for (i, group) in input.chunks(COMMAND_SECTORS * SECTOR).enumerate() {
            let first = sector + (i * COMMAND_SECTORS) as u64;
            self.command(first, group.len() / SECTOR, command)?;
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
    fn flush(&mut self) -> Result<(), Error> {
        Self::wait_command_ready()?;
        unsafe {
            out8(0x1f7, 0xe7);
        }
        Self::delay();
        Self::wait(false)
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
