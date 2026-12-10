//! Native AHCI, direct-attached SATA disks, one synchronous DMA command per
//! port. A controller is claimed before any engine is reprogrammed; each
//! disk owns a disjoint register range and permanently pinned DMA buffer.
use super::{
    clock::{Clock, ticks},
    hal::{BootMmio, DmaBuffer, DmaPool, MmioMapping},
    pci::{self, Function},
    serial::Serial,
};
use core::{
    fmt::Write,
    mem::{offset_of, size_of},
    sync::atomic::{Ordering, fence},
};
use deados_bootinfo::BootInfo;
use deados_kernel::{
    drivers::ahci_protocol::{self as protocol, ATA, ATAPI, Command, DATA_BYTES, Identify, PORTS},
    io::storage::{Block, Error, SECTOR, check_sectors},
    memory::PhysicalMemory,
};

const GHC: u64 = 0x04;
const IS: u64 = 0x08;
const PI: u64 = 0x0c;
const VS: u64 = 0x10;
const CAP2: u64 = 0x24;
const BOHC: u64 = 0x28;
const AE: u32 = 1 << 31;
const IE: u32 = 1 << 1;
const ST: u32 = 1;
const FRE: u32 = 1 << 4;
const FR: u32 = 1 << 14;
const CR: u32 = 1 << 15;
const P_CMD: u64 = 0x18;
const P_IS: u64 = 0x10;
const P_IE: u64 = 0x14;
const P_TFD: u64 = 0x20;
const P_SIG: u64 = 0x24;
const P_SSTS: u64 = 0x28;
const P_SCTL: u64 = 0x2c;
const P_SERR: u64 = 0x30;
const P_SACT: u64 = 0x34;
const P_CI: u64 = 0x38;
const PORT_MULTIPLIER: u32 = 1 << 17;
const BUSY: u32 = 0x88; // BSY / DRQ
const TASK_ERROR: u32 = 0x21; // DF / ERR
const IRQ_ERROR: u32 = (1 << 30) | (1 << 29) | (1 << 28) | (1 << 27) | (1 << 26) | (1 << 24);
const ENGINE_BITS: u32 = ST | CR | FRE | FR;

fn read(regs: &MmioMapping, at: u64) -> u32 {
    unsafe { regs.read32(at).expect("AHCI register") }
}
fn write(regs: &MmioMapping, at: u64, value: u32) {
    unsafe { regs.write32(at, value).expect("AHCI register") };
}
fn wait(hz: u64, ms: u64, mut condition: impl FnMut() -> bool) -> bool {
    let start = ticks();
    let cycles = (hz / 1000).saturating_mul(ms);
    loop {
        if condition() {
            return true;
        }
        if ticks().wrapping_sub(start) >= cycles {
            return false;
        }
        core::hint::spin_loop();
    }
}
fn stop_engine(regs: &MmioMapping, hz: u64) -> bool {
    write(regs, P_IE, 0);
    write(regs, P_CMD, read(regs, P_CMD) & !ST);
    if !wait(hz, 500, || read(regs, P_CMD) & CR == 0) {
        return false;
    }
    write(regs, P_CMD, read(regs, P_CMD) & !FRE);
    wait(hz, 500, || read(regs, P_CMD) & ENGINE_BITS == 0)
}

pub(crate) fn matches(r: pci::Record) -> bool {
    (r.class, r.subclass, r.interface, r.header) == (1, 6, 1, 0)
}

/// Read-only admission of the firmware-decoded ABAR. The implemented port
/// bitmap determines its standard AHCI register span; no BAR sizing write.
pub(crate) struct Probe {
    pci: Function,
    regs: MmioMapping,
    base: u64,
    cap: u32,
    pi: u32,
    version: u32,
    pub(crate) bytes: u64,
}
impl Probe {
    pub(crate) fn inspect(
        record: pci::Record,
        inventory: &pci::Inventory,
        boot: &BootInfo<'_>,
        mapper: &mut BootMmio,
    ) -> Result<Self, &'static str> {
        if !matches(record) || record.capabilities.malformed {
            return Err("AHCI PCI class/capabilities");
        }
        let pci = inventory.function(record);
        // No firmware resource assignment, D-state transition or active MSI
        // transfer is attempted in this initial driver.
        if pci.command() & 2 == 0 {
            return Err("AHCI BAR not decoded");
        }
        for (offset, mask) in [
            (record.capabilities.msi, 1),
            (record.capabilities.msix, 1 << 15),
        ] {
            if offset.is_some_and(|at| pci.read16(u16::from(at) + 2).is_none_or(|x| x & mask != 0))
            {
                return Err("AHCI firmware message interrupt active");
            }
        }
        let Some(pci::Bar::Memory {
            base,
            wide: false,
            prefetch: false,
        }) = record.bars[5]
        else {
            return Err("AHCI ABAR");
        };
        if base & 1023 != 0 {
            return Err("AHCI ABAR alignment");
        }
        let regs = unsafe { mapper.map(boot, base, protocol::GLOBAL_BYTES) }?;
        let cap = read(&regs, 0);
        let pi = read(&regs, PI);
        let version = read(&regs, VS);
        if version >> 16 != 1 || version & 0xffff > 0x301 {
            return Err("AHCI version");
        }
        let bytes = protocol::extent(cap, pi).ok_or("AHCI port geometry")?;
        // CAP.NP can be sparse, but implemented registers must fit the
        // firmware-assigned naturally aligned minimum BAR power of two.
        if base & (bytes.next_power_of_two() - 1) != 0 {
            return Err("AHCI ABAR span alignment");
        }
        Ok(Self {
            pci,
            regs,
            base,
            cap,
            pi,
            version,
            bytes,
        })
    }
    pub(crate) fn base(&self) -> u64 {
        self.base
    }
    pub(crate) fn start(
        self,
        boot: &BootInfo<'_>,
        mapper: &mut BootMmio,
    ) -> Result<(Controller, [Option<Port>; PORTS]), &'static str> {
        let hz = Clock::calibrate_tsc()?;
        // Establish all port mappings before any controller state changes.
        let mut ports = [const { None }; PORTS];
        for (index, slot) in ports.iter_mut().enumerate() {
            if self.pi & (1 << index) == 0 {
                continue;
            }
            let at = protocol::port_offset(index).unwrap();
            let regs = unsafe { mapper.map(boot, self.base + at, protocol::PORT_BYTES) }?;
            *slot = Some(Port {
                regs,
                pci: self.pci,
                hz,
                index,
                s64: self.cap & (1 << 31) != 0,
            });
        }
        if self.version & 0xffff >= 0x200 && read(&self.regs, CAP2) & 1 != 0 {
            // Claim OS ownership without changing W1C ownership-change status.
            write(&self.regs, BOHC, (read(&self.regs, BOHC) & !8) | 2);
            if !wait(hz, 2000, || read(&self.regs, BOHC) & 0x13 == 2) {
                return Err("AHCI BIOS ownership");
            }
        }
        // Firmware has relinquished AHCI. Preserve ports until their DMA
        // engines actually stop, then disable bus mastering before rebasing.
        write(&self.regs, GHC, (read(&self.regs, GHC) | AE) & !(IE | 1));
        let prepared = (|| {
            if read(&self.regs, GHC) & (AE | IE | 1) != AE || read(&self.regs, PI) != self.pi {
                return Err("AHCI enable/PI");
            }
            for port in ports.iter().flatten() {
                if !stop_engine(&port.regs, hz)
                    || read(&port.regs, P_CI) != 0
                    || read(&port.regs, P_SACT) != 0
                {
                    return Err("AHCI firmware engine busy");
                }
                write(&port.regs, P_IS, u32::MAX);
            }
            Ok(())
        })();
        self.pci.set_command((self.pci.command() | 0x402) & !4);
        prepared?;
        if self.pci.command() & 0x406 != 0x402 {
            return Err("AHCI PCI command");
        }
        write(&self.regs, IS, self.pi);
        self.pci.set_command(self.pci.command() | 4);
        if self.pci.command() & 0x406 != 0x406 {
            self.pci.set_command(self.pci.command() & !4);
            return Err("AHCI bus mastering");
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: AHCI ABAR={:#x} version={:#x} ports={:#010x} slots={} dma64={}",
            self.base,
            self.version,
            self.pi,
            ((self.cap >> 8) & 31) + 1,
            self.cap & (1 << 31) != 0
        );
        Ok((
            Controller {
                pci: self.pci,
                regs: self.regs,
                pi: self.pi,
            },
            ports,
        ))
    }
}
pub(crate) struct Controller {
    pci: Function,
    regs: MmioMapping,
    pi: u32,
}
impl Controller {
    /// All port disk owners have been stopped before terminal handoff.
    pub(crate) fn stop(self) -> Result<(), Error> {
        write(&self.regs, GHC, read(&self.regs, GHC) & !IE);
        self.pci.set_command(self.pci.command() & !4);
        write(&self.regs, IS, self.pi);
        if self.pci.command() & 4 != 0 || read(&self.regs, GHC) & IE != 0 {
            return Err(Error::Device);
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: AHCI controller retired ABAR={:#x} busmaster=off",
            self.regs.extent().start
        );
        Ok(())
    }
}

pub(crate) struct Port {
    regs: MmioMapping,
    pci: Function,
    hz: u64,
    pub(crate) index: usize,
    s64: bool,
}
impl Port {
    pub(crate) fn signature(&self) -> Option<u32> {
        // DET=0: nothing attached. DET=1 or a sleeping link is present but
        // is not yet a usable disk; do not invent a successful probe.
        let status = read(&self.regs, P_SSTS);
        if status & 15 == 0 {
            None
        } else if status & 0xf0f != 0x103 {
            Some(0)
        } else {
            Some(read(&self.regs, P_SIG))
        }
    }
    pub(crate) fn is_packet(signature: u32) -> bool {
        signature == ATAPI
    }
    pub(crate) fn is_disk(signature: u32) -> bool {
        signature == ATA
    }
    /// The engine is already stopped and belongs exclusively to this port.
    pub(crate) fn start(
        self,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Disk, Error> {
        if self.signature() != Some(ATA)
            || read(&self.regs, P_CMD) & (ENGINE_BITS | PORT_MULTIPLIER) != 0
            || read(&self.regs, P_SCTL) & 15 != 0
            || self.pci.command() & 4 == 0
        {
            return Err(Error::Unsupported);
        }
        // All allocations are below 4 GiB even on a 64-bit HBA. Retain pins
        // if any command/engine fails, rather than give live DMA RAM away.
        let dma = pool.allocate::<Dma>(memory, 32).map_err(|_| Error::Full)?;
        let mut disk = Disk {
            port: self,
            dma,
            capacity: 0,
            writable: false,
            model: [b' '; 40],
            live: true,
            commands: 0,
        };
        let result = disk.initialize();
        if let Err(error) = result {
            let _ = disk.stop();
            return Err(error);
        }
        Ok(disk)
    }
}

#[repr(C, align(128))]
struct Table {
    fis: [u8; 64],
    packet: [u8; 16],
    reserved: [u8; 48],
    prd: [u32; 4],
}
#[repr(C, align(4096))]
struct Dma {
    list: [[u32; 8]; 32],
    received: [u8; 256],
    table: Table,
    data: [u8; DATA_BYTES],
}
const _: () = assert!(
    offset_of!(Dma, list) == 0
        && offset_of!(Dma, received) == 1024
        && offset_of!(Dma, table) == 1280
        && offset_of!(Table, prd) == 128
        && size_of::<[u32; 8]>() == 32
        && offset_of!(Dma, data) == 1536
        && size_of::<Dma>() % 4096 == 0
);

pub(crate) struct Disk {
    port: Port,
    dma: DmaBuffer<Dma>,
    capacity: u64,
    writable: bool,
    model: [u8; 40],
    live: bool,
    commands: u64,
}
impl Disk {
    fn initialize(&mut self) -> Result<(), Error> {
        let p = &self.port.regs;
        let base = self.dma.bus_address();
        let address = |offset: usize| base + offset as u64;
        write(p, 0, address(offset_of!(Dma, list)) as u32);
        write(p, 8, address(offset_of!(Dma, received)) as u32);
        if self.port.s64 {
            write(p, 4, 0);
            write(p, 12, 0);
        }
        // Do not enable a DMA engine until both base registers read back
        // the pinned allocations (and 64-bit upper halves are zero).
        if read(p, 0) != address(offset_of!(Dma, list)) as u32
            || read(p, 8) != address(offset_of!(Dma, received)) as u32
            || self.port.s64 && (read(p, 4) != 0 || read(p, 12) != 0)
        {
            return Err(Error::Device);
        }
        write(p, P_SERR, u32::MAX);
        write(p, P_IS, u32::MAX);
        // No port multiplier, ATAPI, or link power-management commands.
        let cmd = read(p, P_CMD) & !((1 << 24) | (1 << 25) | (1 << 26) | (1 << 27));
        write(p, P_CMD, cmd | FRE);
        if !wait(self.port.hz, 500, || read(p, P_CMD) & FR != 0) {
            return Err(Error::Timeout);
        }
        if !wait(self.port.hz, 5000, || read(p, P_TFD) & BUSY == 0) {
            return Err(Error::Timeout);
        }
        write(p, P_CMD, cmd | FRE | ST);
        if !wait(self.port.hz, 500, || {
            read(p, P_CMD) & (ST | CR | FRE | FR) == ENGINE_BITS
        }) {
            return Err(Error::Timeout);
        }
        self.issue(Command::identify())?;
        let mut raw = [0; SECTOR];
        unsafe { core::ptr::copy_nonoverlapping(self.data(), raw.as_mut_ptr(), SECTOR) };
        let id = Identify::parse(&raw)?;
        self.capacity = id.sectors;
        self.writable = id.flush;
        self.model = id.model;
        let _ = writeln!(
            Serial::emergency(),
            "deados: AHCI disk port={} model='{}' sectors={} writable={}",
            self.port.index,
            core::str::from_utf8(&id.model).unwrap().trim_end(),
            self.capacity,
            self.writable
        );
        Ok(())
    }
    fn data(&self) -> *mut u8 {
        unsafe { self.dma.as_ptr().cast::<u8>().add(offset_of!(Dma, data)) }
    }
    fn issue(&mut self, cmd: Command) -> Result<(), Error> {
        let result = self.command(cmd);
        if result.is_err() {
            let _ = self.stop();
        }
        result
    }
    fn command(&mut self, cmd: Command) -> Result<(), Error> {
        if !self.live || self.port.pci.command() & 4 == 0 {
            return Err(Error::Device);
        }
        let p = &self.port.regs;
        if read(p, P_SSTS) & 0xf0f != 0x103 {
            return Err(Error::Absent);
        }
        if read(p, P_CI) != 0 || read(p, P_SACT) != 0 || read(p, P_CMD) & ENGINE_BITS != ENGINE_BITS
        {
            return Err(Error::Device);
        }
        if !wait(self.port.hz, 5000, || read(p, P_TFD) & BUSY == 0) {
            return Err(Error::Timeout);
        }
        if read(p, P_TFD) & TASK_ERROR != 0 {
            return Err(Error::Device);
        }
        let base = self.dma.bus_address();
        let header = cmd
            .header(base + offset_of!(Dma, table) as u64)
            .ok_or(Error::Range)?;
        let prd = cmd
            .prd(base + offset_of!(Dma, data) as u64)
            .ok_or(Error::Range)?;
        // The single slot and table are CPU-owned until CI bit 0 is issued.
        let dma = self.dma.as_ptr();
        unsafe {
            (&raw mut (*dma).list[0]).write_volatile(header);
            (&raw mut (*dma).table.fis).write_volatile(cmd.fis);
            (&raw mut (*dma).table.prd).write_volatile(prd);
        }
        write(p, P_IS, u32::MAX);
        write(p, P_SERR, u32::MAX);
        fence(Ordering::SeqCst);
        write(p, P_CI, 1);
        let mut failed = false;
        let done = wait(self.port.hz, 30000, || {
            let status = read(p, P_IS);
            if status & IRQ_ERROR != 0 || read(p, P_TFD) & TASK_ERROR != 0 {
                failed = true;
                return true;
            }
            read(p, P_CI) & 1 == 0
        });
        if !done {
            return Err(Error::Timeout);
        }
        fence(Ordering::SeqCst);
        if failed
            || read(p, P_IS) & IRQ_ERROR != 0
            || read(p, P_TFD) & (BUSY | TASK_ERROR) != 0
            || read(p, P_CI) != 0
            || read(p, P_SACT) != 0
        {
            return Err(Error::Device);
        }
        let transferred = unsafe { (&raw const (*dma).list[0][1]).read_volatile() };
        if transferred as usize != cmd.bytes {
            return Err(Error::Device);
        }
        write(p, P_IS, u32::MAX);
        self.commands += 1;
        Ok(())
    }
    /// Explicit read-only hardware probe: compare a multi-command transfer
    /// with individual sectors, check end-of-disk and pre-submission refusal.
    pub(crate) fn verify(&mut self) -> Result<(), Error> {
        if self.capacity < 65 {
            return Err(Error::Range);
        }
        let mut batch = [0u8; DATA_BYTES + SECTOR];
        let mut single = [0u8; SECTOR];
        self.read_sectors(0, &mut batch)?;
        self.read(0, &mut single)?;
        if single != batch[..SECTOR] {
            return Err(Error::Corrupt);
        }
        self.read((DATA_BYTES / SECTOR) as u64, &mut single)?;
        if single != batch[DATA_BYTES..] {
            return Err(Error::Corrupt);
        }
        self.read(self.capacity - 1, &mut single)?;
        let commands = self.commands;
        let last = single;
        if self.read(self.capacity, &mut single) != Err(Error::Range)
            || single != last
            || self.write(self.capacity, &last) != Err(Error::Range)
            || self.read_sectors(self.capacity - 1, &mut batch[..2 * SECTOR]) != Err(Error::Range)
            || self.commands != commands
        {
            return Err(Error::Device);
        }
        self.flush()?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: AHCI port={} bulk/readback/bounds/flush verification passed",
            self.port.index
        );
        Ok(())
    }
    pub(crate) fn model(&self) -> &str {
        core::str::from_utf8(&self.model).unwrap().trim()
    }
    /// Fault-injection fixture only: an EIO on the final sector must not
    /// publish bytes, leave the DMA engine active, or admit another command.
    pub(crate) fn verify_failure(&mut self) -> Result<(), Error> {
        let mut output = [0x5a; SECTOR];
        if self.read(self.capacity - 1, &mut output) != Err(Error::Device)
            || output != [0x5a; SECTOR]
            || self.live
            || read(&self.port.regs, P_CMD) & ENGINE_BITS != 0
            || read(&self.port.regs, P_CI) != 0
            || read(&self.port.regs, P_SACT) != 0
            || read(&self.port.regs, 0) != 0
            || read(&self.port.regs, 8) != 0
            || self.port.pci.command() & 4 == 0
            || self.read(0, &mut output) != Err(Error::Device)
        {
            return Err(Error::Device);
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: AHCI port={} injected EIO refused output and retired DMA; other ports remain enabled",
            self.port.index
        );
        Ok(())
    }
    pub(crate) fn writable(&self) -> bool {
        self.writable && self.live
    }
    /// Stop command DMA first, then received-FIS DMA, before clearing addresses.
    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        let was_live = core::mem::replace(&mut self.live, false);
        let p = &self.port.regs;
        if !stop_engine(p, self.port.hz) || read(p, P_CI) != 0 || read(p, P_SACT) != 0 {
            // Quarantine the entire HBA on ambiguous DMA ownership. Other
            // ports test BME before each command; every DMA allocation stays pinned.
            self.port.pci.set_command(self.port.pci.command() & !4);
            return Err(Error::Device);
        }
        write(p, 0, 0);
        write(p, 8, 0);
        if self.port.s64 {
            write(p, 4, 0);
            write(p, 12, 0);
        }
        write(p, P_IS, u32::MAX);
        if read(p, 0) != 0
            || read(p, 8) != 0
            || self.port.s64 && (read(p, 4) != 0 || read(p, 12) != 0)
        {
            self.port.pci.set_command(self.port.pci.command() & !4);
            return Err(Error::Device);
        }
        if was_live {
            let _ = writeln!(
                Serial::emergency(),
                "deados: AHCI port={} retired commands={} engine=stopped",
                self.port.index,
                self.commands
            );
        }
        Ok(())
    }
}
impl Block for Disk {
    fn sectors(&self) -> u64 {
        self.capacity
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.read_sectors(sector, output)
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.write_sectors(sector, input)
    }
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        check_sectors(self.capacity, sector, output.len())?;
        for (i, chunk) in output.chunks_mut(DATA_BYTES).enumerate() {
            self.issue(Command::transfer(
                sector + (i * (DATA_BYTES / SECTOR)) as u64,
                chunk.len(),
                false,
            )?)?;
            unsafe { core::ptr::copy_nonoverlapping(self.data(), chunk.as_mut_ptr(), chunk.len()) };
        }
        Ok(())
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        check_sectors(self.capacity, sector, input.len())?;
        if !self.writable() {
            return Err(Error::Unsupported);
        }
        for (i, chunk) in input.chunks(DATA_BYTES).enumerate() {
            // Only the CPU owns data before issue; copy at most the checked
            // contiguous buffer length, never expose a user's physical pages.
            unsafe { core::ptr::copy_nonoverlapping(chunk.as_ptr(), self.data(), chunk.len()) };
            self.issue(Command::transfer(
                sector + (i * (DATA_BYTES / SECTOR)) as u64,
                chunk.len(),
                true,
            )?)?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        if !self.live {
            return Err(Error::Device);
        }
        if self.writable {
            self.issue(Command::flush())
        } else {
            Ok(())
        }
    }
}
