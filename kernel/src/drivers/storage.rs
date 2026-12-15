//! Primary-master ATA PIO for the selected legacy IDE guest controller.
use crate::arch::{in8, in16, out8, out16};
use deados_kernel::io::storage::{Block, Error, SECTOR};
pub(crate) struct Ata {
    sectors: u64,
}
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
        Ok(Self { sectors })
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
                core::hint::spin_loop();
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
    fn command(&mut self, sector: u64, command: u8) -> Result<(), Error> {
        if sector >= self.sectors {
            return Err(Error::Range);
        }
        Self::wait_command_ready()?;
        unsafe {
            out8(0x1f6, 0xe0 | ((sector >> 24) as u8 & 15));
        }
        Self::delay();
        unsafe {
            out8(0x1f2, 1);
            out8(0x1f3, sector as u8);
            out8(0x1f4, (sector >> 8) as u8);
            out8(0x1f5, (sector >> 16) as u8);
            out8(0x1f7, command);
        }
        Self::delay();
        Self::wait(true)
    }
}
impl Block for Ata {
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.command(sector, 0x20)?;
        for pair in output.chunks_exact_mut(2) {
            pair.copy_from_slice(&unsafe { in16(0x1f0) }.to_le_bytes());
        }
        Self::delay();
        Self::wait(false)
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.command(sector, 0x30)?;
        for pair in input.chunks_exact(2) {
            unsafe {
                out16(0x1f0, u16::from_le_bytes(pair.try_into().unwrap()));
            }
        }
        Self::delay();
        Self::wait(false)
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

// Common runtime block owner. Filesystems and paging do not select a PCI
// transport themselves; the PnP/boot lane donates an already admitted disk.
pub(crate) const DATA_DISKS: usize = 4;
pub(crate) const DISKS: usize = DATA_DISKS + 1;
pub(crate) enum Disk {
    Virtio(super::virtblk::Disk),
    Ahci(super::ahci::Disk),
    Usb(super::xhci::UsbDisk),
}
macro_rules! transport {
    ($this:expr, $d:ident => $call:expr) => {
        match $this {
            Disk::Virtio($d) => $call,
            Disk::Ahci($d) => $call,
            Disk::Usb($d) => $call,
        }
    };
}
impl Disk {
    pub(crate) fn writable(&self) -> bool {
        transport!(self,d=>d.writable())
    }
    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        transport!(self,d=>d.stop())
    }
}
impl Block for Disk {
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
