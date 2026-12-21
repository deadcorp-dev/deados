//! High-speed Bulk-Only Transport. A single pinned payload and queue
//! head are loaned to one command at a time, independently of HID DMA.
use super::*;
pub(super) use bot::Plan;
use core::cell::{RefCell, RefMut};
use deados_kernel::io::partition;
use deados_kernel::{
    drivers::usb_storage::{self as bot, Command, Outcome},
    io::storage::{Block, Error, SECTOR, check_sectors},
};

pub(crate) const DRIVES: usize = 2;
pub(super) const CHUNK: usize = 4 * 4096;
const HEAD: usize = INPUT + 512;
const TD: usize = HEAD + 64;
const CBW: usize = HEAD + 128;
const CSW: usize = HEAD + 192;
const _: () = {
    assert!(bot::CBW <= 64 && bot::CSW <= 64 && CSW + 64 <= PAYLOAD);
    assert!(PAYLOAD % 4096 == 0 && CHUNK <= bot::MAX_TRANSFER && CHUNK <= 5 * 4096);
};

#[derive(Clone, Copy)]
pub(super) struct Drive {
    pub(super) dev: Device,
    generation: u64,
    config: u8,
    plan: Plan,
    state: [u32; 2],
    tag: u32,
    sectors: u64,
}

impl Drive {
    pub(super) fn new(dev: Device, config: u8, plan: Plan, generation: u64) -> Self {
        Self {
            dev,
            generation,
            config,
            plan,
            state: [0; 2],
            tag: 0,
            sectors: 0,
        }
    }

    fn connected(&self, hc: &Controller) -> bool {
        !hc.hot.failed
            && !hc.async_failed.get()
            && hc.read(4) & (HALT | HSE) == 0
            && hc.read(self.dev.root) & 0x2017 == 5
    }

    fn transfer(&mut self, hc: &Controller, input: bool, at: usize, len: usize) -> Result<usize> {
        if !self.connected(hc) {
            return Err("EHCI storage offline");
        }
        let ep = if input {
            self.plan.input
        } else {
            self.plan.output
        };
        let state = &mut self.state[usize::from(input)];
        let d = &hc.dma;
        d.head(
            HEAD,
            d.bus(HEAD) | 2,
            wire::bulk_head(self.dev.address, ep.dci),
            TD,
        );
        d.write(HEAD + 24, *state);
        // Only the aligned payload crosses page boundaries. The remaining
        // buffer pointers are page bases, including on the last short page.
        assert!(len > 0 && len <= CHUNK && (at == PAYLOAD || at % 4096 + len <= 4096));
        for page in 1..len.div_ceil(4096) {
            d.write(TD + 12 + page * 4, d.bus(at + page * 4096));
        }
        let pid = if input { wire::IN } else { 0 };
        d.td(TD, 1, at, wire::token(len, pid | wire::IOC));
        hc.submit(HEAD, TD, 2000)?;
        let actual = wire::transferred(len, d.read(TD + 8)).ok_or("EHCI bulk transfer")?;
        // EHCI 4.10-11. The controller advances toggle and ping in the
        // overlay. Keep them separately across IN and OUT submissions.
        *state = d.read(HEAD + 24) & (wire::DATA1 | 1);
        Ok(actual)
    }

    fn execute(&mut self, hc: &Controller, cmd: Command, out: &mut [u8]) -> Result<bool> {
        self.command(hc, cmd, out, &[])
    }

    fn command(
        &mut self,
        hc: &Controller,
        cmd: Command,
        out: &mut [u8],
        input: &[u8],
    ) -> Result<bool> {
        let write = matches!(cmd, Command::Write(_));
        if write == input.is_empty() || (write && !out.is_empty()) || !self.connected(hc) {
            return Err("EHCI storage direction");
        }
        let bytes = if write { input.len() } else { out.len() };
        if bytes > CHUNK {
            return Err("EHCI storage length");
        }
        self.tag = self.tag.wrapping_add(1);
        let cbw = cmd.wrapper(self.tag, bytes)?;
        for (i, chunk) in cbw.chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            hc.dma.write(CBW + 4 * i, u32::from_le_bytes(word));
        }
        if self.transfer(hc, false, CBW, bot::CBW)? != bot::CBW {
            return Err("short EHCI command wrapper");
        }
        // The schedule is stopped between transfers. Only full sectors
        // admitted by the shared command wrapper reach the pinned buffer.
        if write {
            for (i, word) in input.chunks_exact(4).enumerate() {
                hc.dma.write(
                    PAYLOAD + 4 * i,
                    u32::from_le_bytes(word.try_into().unwrap()),
                );
            }
        }
        let complete = bytes == 0 || self.transfer(hc, !write, PAYLOAD, bytes)? == bytes;
        if self.transfer(hc, true, CSW, bot::CSW)? != bot::CSW || !self.connected(hc) {
            return Err("invalid EHCI status transfer");
        }
        let mut status = [0; bot::CSW];
        hc.dma.copy(CSW, &mut status);
        match bot::outcome(self.tag, &status, bytes, complete) {
            Outcome::Passed => {
                hc.dma.copy(PAYLOAD, out);
                Ok(true)
            }
            Outcome::Failed => Ok(false),
            // No replay or reuse of the endpoint after a phase error.
            Outcome::Reset => Err("EHCI storage transport needs reset"),
        }
    }

    fn start(&mut self, hc: &Controller) -> Result<u64> {
        hc.control(self.dev, [0, 9, self.config, 0, 0, 0, 0, 0], &mut [])?;
        let mut lun = [0];
        hc.control(
            self.dev,
            [0xa1, 0xfe, 0, 0, self.plan.interface, 0, 1, 0],
            &mut lun,
        )?;
        if lun[0] > 15 {
            return Err("invalid max LUN");
        }
        self.sectors = bot::probe_capacity(|cmd, bytes| self.execute(hc, cmd, bytes))?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: EHCI storage addr={} LUN=0 sectors={} initially read-only",
            self.dev.address,
            self.sectors
        );
        Ok(self.sectors)
    }
}

// As for xHCI, disk loans must survive moves of Devices. Each BSP-only
// cell is installed once. A retired address is never reused on this boot.
pub(super) type Bus = &'static RefCell<Option<Controller>>;
static mut BUSES: [RefCell<Option<Controller>>; HOSTS] = [const { RefCell::new(None) }; HOSTS];

pub(crate) struct Host(pub(super) Bus);

impl Host {
    /// SAFETY: single BSP during startup, one installation per index.
    pub(crate) unsafe fn install(index: usize, hc: Controller) -> Self {
        // SAFETY: no mutable references to the static. All later access
        // uses the same RefCell through non-Send host and disk loans.
        let bus = unsafe { &(&*(&raw const BUSES))[index] };
        assert!(bus.borrow_mut().replace(hc).is_none());
        Self(bus)
    }
    pub(crate) fn controller(&self) -> RefMut<'_, Controller> {
        RefMut::map(self.0.borrow_mut(), |c| c.as_mut().expect("active EHCI"))
    }
    pub(crate) fn stop(self) -> Result<()> {
        self.0.borrow_mut().take().ok_or("missing EHCI")?.stop()
    }
    pub(crate) fn connections(&self) -> [u64; DRIVES] {
        let mut hc = self.controller();
        core::array::from_fn(|i| {
            if let Some(d) = hc.drives[i] {
                if d.connected(&hc) {
                    return d.generation;
                }
                hc.drives[i] = None;
            }
            0
        })
    }
    pub(crate) fn open(&self, index: usize, address: u64, allow_writes: bool) -> Result<UsbDisk> {
        let mut hc = self.controller();
        let mut drive = hc.drives[index].ok_or("EHCI storage absent")?;
        if drive.sectors != 0 || address != drive.generation || !drive.connected(&hc) {
            return Err("EHCI storage unavailable");
        }
        hc.drives[index] = None;
        let sectors = drive.start(&hc)?;
        hc.drives[index] = Some(drive);
        Ok(UsbDisk {
            bus: self.0,
            generation: address,
            index,
            sectors,
            allow_writes,
            writable: false,
            extent: None,
        })
    }
    pub(crate) fn verify_storage(&self) -> Result<usize> {
        let mut verified = 0;
        for (index, address) in self.connections().into_iter().enumerate() {
            if address == 0 {
                continue;
            }
            let mut disk = self.open(index, address, false)?;
            let digest = crate::drivers::storage::verify_usb_reads(&mut disk)?;
            self.eject(index, address)?;
            if disk.read(0, &mut [0; SECTOR]) != Err(Error::Absent)
                || self.connections()[index] != 0
            {
                return Err("EHCI ejected loan still valid");
            }
            let _ = writeln!(
                Serial::emergency(),
                "deados: EHCI verified sectors={} digest={digest:08x} ejected",
                disk.sectors()
            );
            verified += 1;
        }
        Ok(verified)
    }

    pub(crate) fn eject(&self, index: usize, address: u64) -> Result<()> {
        let mut hc = self.controller();
        let drive = hc.drives[index].ok_or("EHCI storage absent")?;
        if address != drive.generation || !drive.connected(&hc) {
            return Err("EHCI storage unavailable");
        }
        hc.drives[index] = None;
        Ok(())
    }
}

pub(crate) struct UsbDisk {
    bus: Bus,
    generation: u64,
    index: usize,
    sectors: u64,
    allow_writes: bool,
    writable: bool,
    extent: Option<partition::WriteExtent>,
}

impl UsbDisk {
    pub(crate) fn writable(&self) -> bool {
        self.writable
    }

    pub(crate) fn partition(&self, p: partition::Partition) -> Option<Self> {
        if !self.writable || self.extent.is_some() {
            return None;
        }
        Some(Self {
            extent: Some(partition::WriteExtent::fat32(p, self.sectors)?),
            allow_writes: false,
            ..*self
        })
    }

    pub(crate) fn enable_writes(&mut self) {
        if !self.allow_writes {
            return;
        }
        self.allow_writes = false;
        self.writable = self
            .access(|drive, hc| bot::probe_writes(|cmd, bytes| drive.execute(hc, cmd, bytes)))
            .unwrap_or(false);
        let _ = writeln!(
            Serial::emergency(),
            "deados: EHCI FAT32 write probe enabled={}",
            self.writable
        );
    }

    pub(crate) fn restrict(&mut self) {
        self.writable = false;
        self.allow_writes = false;
    }

    fn translate(&self, sector: u64, bytes: usize) -> core::result::Result<u64, Error> {
        if self.sectors == 0 {
            return Err(Error::Absent);
        }
        if let Some(extent) = self.extent {
            return extent.translate(sector, bytes);
        }
        check_sectors(self.sectors, sector, bytes)?;
        Ok(sector)
    }

    // Never replay writes. On any transport failure, leave the generation
    // detached so every loan (including partition views) fails closed.
    fn access<T>(
        &self,
        op: impl FnOnce(&mut Drive, &Controller) -> Result<T>,
    ) -> core::result::Result<T, Error> {
        if self.sectors == 0 {
            return Err(Error::Absent);
        }
        let mut bus = self.bus.try_borrow_mut().map_err(|_| Error::Device)?;
        let hc = bus.as_mut().ok_or(Error::Absent)?;
        if hc.drives[self.index]
            .is_none_or(|d| d.generation != self.generation || d.sectors != self.sectors)
        {
            return Err(Error::Absent);
        }
        let mut drive = hc.drives[self.index].take().ok_or(Error::Absent)?;
        let result = op(&mut drive, hc).map_err(|_| Error::Device)?;
        hc.drives[self.index] = Some(drive);
        Ok(result)
    }

    pub(crate) fn stop(&mut self) -> core::result::Result<(), Error> {
        self.restrict();
        self.sectors = 0;
        Ok(())
    }
}

impl Block for UsbDisk {
    fn replacement_pages(&self) -> usize {
        CHUNK / deados_kernel::io::storage::STREAM_PAGE
    }
    fn sectors(&self) -> u64 {
        self.extent.map_or(self.sectors, |e| e.sectors())
    }
    fn media_offset(&self) -> u64 {
        self.extent.map_or(0, |e| e.start())
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> core::result::Result<(), Error> {
        self.read_sectors(sector, out)
    }
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> core::result::Result<(), Error> {
        let sector = self.translate(sector, out.len())?;
        self.access(|drive, hc| {
            for (i, chunk) in out.chunks_mut(CHUNK).enumerate() {
                let lba = sector + i as u64 * (CHUNK / SECTOR) as u64;
                if !drive.execute(hc, Command::Read(lba as u32), chunk)? {
                    return Err("EHCI read failed");
                }
            }
            Ok(())
        })
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> core::result::Result<(), Error> {
        self.write_sectors(sector, input)
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> core::result::Result<(), Error> {
        if !self.writable {
            return Err(Error::Unsupported);
        }
        let sector = self.translate(sector, input.len())?;
        self.access(|drive, hc| {
            for (i, chunk) in input.chunks(CHUNK).enumerate() {
                let lba = sector + i as u64 * (CHUNK / SECTOR) as u64;
                if drive.command(hc, Command::Write(lba as u32), &mut [], chunk) != Ok(true) {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: USB write failed EHCI addr={} lba={lba}",
                        drive.dev.address
                    );
                    return Err("EHCI write failed");
                }
            }
            Ok(())
        })
    }
    fn flush(&mut self) -> core::result::Result<(), Error> {
        if !self.writable {
            return Ok(());
        }
        self.access(|drive, hc| {
            if drive.execute(hc, Command::Synchronize, &mut []) != Ok(true) {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: USB flush failed EHCI addr={}",
                    drive.dev.address
                );
                return Err("EHCI flush failed");
            }
            Ok(())
        })
    }
}
