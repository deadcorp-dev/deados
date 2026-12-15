//! Polled USB mass storage. The controller loan serializes each CBW,
//! optional data phase and CSW with enumeration and input polling.
use super::*;
pub(super) use bot::{MAX_TRANSFER, Plan};
use deados_kernel::{
    drivers::usb_storage::{self as bot, Command, Outcome},
    io::{
        foreign, partition,
        storage::{Block, Error, SECTOR, check_sectors},
    },
};

// Rings and wrappers belong to the slot. The controller loan serializes
// data phases across all slots. A timeout stops further controller use
// before any transaction can reuse the pinned payload.
const REQUEST: usize = 2 * RING_BYTES;
const STATUS: usize = REQUEST + 64;
const _: () = {
    assert!(bot::CBW <= 64 && STATUS + bot::CSW <= PAGE);
    assert!(MAX_TRANSFER >= PAGE && BULK_START % PAGE == 0);
};

pub(super) struct Drive {
    slot: u8,
    generation: u64,
    page: usize,
    plan: Plan,
    ep0: Producer,
    claimed: bool,
    writable: bool,
    input: Producer,
    output: Producer,
    tag: u32,
    sectors: u64,
}

impl Drive {
    pub(super) fn new(slot: u8, plan: Plan, ep0: Producer, generation: u64) -> Self {
        let page = ENDPOINT_PAGES + usize::from(slot - 1) * PAGE;
        Self {
            slot,
            generation,
            page,
            plan,
            ep0,
            claimed: false,
            writable: false,
            input: Producer::new(page),
            output: Producer::new(page + RING_BYTES),
            tag: 0,
            sectors: 0,
        }
    }
}

// Neither the controller nor a ring pointer escapes this synchronous
// borrow. A detached slot cannot be reused through an old disk handle.
struct Disk<'a> {
    hc: &'a mut Controller,
    drive: &'a mut Drive,
}

// Init and the desktop BSP serialize the controller, including all
// volume I/O. Disk loans keep a shared cell, never a pointer into a
// movable Devices value. Shutdown removes the controller from the cell.
use core::cell::{RefCell, RefMut};
type Bus = &'static RefCell<Option<Controller>>;
static mut BUS: RefCell<Option<Controller>> = RefCell::new(None);

pub(crate) struct Host(Bus);

impl Host {
    /// Called once by the single-controller boot path on the BSP.
    pub(crate) unsafe fn install(controller: Controller) -> Self {
        // SAFETY: init donates this non-Sync cell once, before scheduling.
        // Host and UsbDisk are !Send and the BSP owns all later access.
        let bus = unsafe { &*(&raw const BUS) };
        assert!(bus.borrow_mut().replace(controller).is_none());
        Self(bus)
    }

    pub(crate) fn controller(&self) -> RefMut<'_, Controller> {
        RefMut::map(self.0.borrow_mut(), |c| c.as_mut().expect("active xHCI"))
    }

    pub(crate) fn stop(self) -> Result<()> {
        self.0.borrow_mut().take().ok_or("missing xHCI")?.stop()
    }

    pub(crate) fn connections(&self) -> ([u64; SLOTS], bool) {
        let hc = self.controller();
        if hc.hot.failed {
            return ([0; SLOTS], false);
        }
        let generations = core::array::from_fn(|i| {
            hc.devices[i]
                .as_ref()
                .and_then(|d| d.storage.as_ref())
                .map_or(0, |drive| drive.generation)
        });
        // GET_MAX_LUN uses the same EP0 staging page as hub GET_STATUS.
        let ready = !hc.hub.as_ref().is_some_and(|hub| hub.pending.is_some());
        (generations, ready)
    }

    pub(crate) fn eject(&self, index: usize, generation: u64) -> Result<()> {
        self.controller().with_storage(index, |disk| {
            if generation == 0 || disk.drive.generation != generation {
                return Err("storage replaced");
            }
            // Leave the slot configured until physical disconnect. No more
            // I/O or mount attempts are allowed on this attachment.
            disk.invalidate();
            Ok(())
        })
    }

    pub(crate) fn open(
        &self,
        index: usize,
        generation: u64,
        allow_writes: bool,
    ) -> Result<UsbDisk> {
        let sectors = self.controller().with_storage(index, |disk| {
            if disk.drive.generation != generation {
                return Err("storage replaced");
            }
            disk.start()
        })?;
        Ok(UsbDisk {
            bus: self.0,
            index,
            generation,
            sectors,
            extent: None,
            allow_writes,
            writable: false,
        })
    }
}

pub(crate) struct UsbDisk {
    bus: Bus,
    index: usize,
    generation: u64,
    sectors: u64,
    extent: Option<partition::WriteExtent>,
    allow_writes: bool,
    writable: bool,
}

impl UsbDisk {
    pub(crate) fn writable(&self) -> bool {
        self.writable
    }

    /// Each loan keeps its original generation even after a port is reused.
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

    fn translate(&self, sector: u64, bytes: usize) -> core::result::Result<u64, Error> {
        if let Some(extent) = self.extent {
            return extent.translate(sector, bytes);
        }
        check_sectors(self.sectors, sector, bytes)?;
        Ok(sector)
    }

    pub(crate) fn enable_writes(&mut self) {
        if self.allow_writes {
            self.writable = self.access(|disk| disk.probe_writes()).unwrap_or(false);
        }
    }

    pub(crate) fn restrict(&mut self) {
        self.writable = false;
        self.allow_writes = false;
        if self.extent.is_some() {
            // Other volumes on this device keep their own permissions.
            return;
        }
        // A disconnected or replaced slot already rejects this loan.
        let _ = self.access(|disk| {
            disk.drive.writable = false;
            Ok(())
        });
    }

    fn access<T>(
        &self,
        action: impl FnOnce(&mut Disk<'_>) -> core::result::Result<T, Error>,
    ) -> core::result::Result<T, Error> {
        if self.sectors == 0 {
            return Err(Error::Absent);
        }
        let mut bus = self.bus.try_borrow_mut().map_err(|_| Error::Device)?;
        let hc = bus.as_mut().ok_or(Error::Absent)?;
        hc.with_storage(self.index, |disk| {
            if disk.drive.generation != self.generation || disk.sectors() != self.sectors {
                return Ok(Err(Error::Absent));
            }
            Ok(action(disk))
        })
        .map_err(|_| Error::Absent)?
    }

    pub(crate) fn stop(&mut self) -> core::result::Result<(), Error> {
        // Slot teardown and DMA retirement belong to the controller.
        // A timed-out transfer can still own its pinned staging page.
        self.sectors = 0;
        Ok(())
    }
}

impl Block for UsbDisk {
    fn replacement_pages(&self) -> usize {
        MAX_TRANSFER / deados_kernel::io::storage::STREAM_PAGE
    }
    fn media_offset(&self) -> u64 {
        self.extent.map_or(0, |e| e.start())
    }

    fn sectors(&self) -> u64 {
        self.extent.map_or(self.sectors, |e| e.sectors())
    }

    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> core::result::Result<(), Error> {
        self.read_sectors(sector, out)
    }

    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> core::result::Result<(), Error> {
        if self.sectors == 0 {
            return Err(Error::Absent);
        }
        let sector = self.translate(sector, out.len())?;
        self.access(|disk| disk.read_sectors(sector, out))
    }

    fn write(&mut self, sector: u64, bytes: &[u8; SECTOR]) -> core::result::Result<(), Error> {
        self.write_sectors(sector, bytes)
    }

    fn write_sectors(&mut self, sector: u64, bytes: &[u8]) -> core::result::Result<(), Error> {
        if !self.writable {
            return Err(Error::Unsupported);
        }
        let sector = self.translate(sector, bytes.len())?;
        self.access(|disk| disk.write_sectors(sector, bytes))
    }

    fn flush(&mut self) -> core::result::Result<(), Error> {
        if !self.writable {
            return Ok(());
        }
        self.access(|disk| disk.flush())
    }
}

impl Controller {
    fn with_storage<R>(
        &mut self,
        index: usize,
        visit: impl FnOnce(&mut Disk<'_>) -> Result<R>,
    ) -> Result<R> {
        let device = self
            .devices
            .get(index)
            .and_then(Option::as_ref)
            .ok_or("storage removed")?;
        if self.hot.failed || self.regs.read(self.port(device.port)) & 0x0002_0003 != 3 {
            return Err("storage offline");
        }
        let mut drive = self.devices[index]
            .as_mut()
            .and_then(|d| d.storage.take())
            .ok_or("storage unavailable")?;
        // Synchronous waiters latch port changes but never detach a slot.
        let result = visit(&mut Disk {
            hc: self,
            drive: &mut drive,
        });
        self.devices[index].as_mut().unwrap().storage = Some(drive);
        result
    }

    pub(crate) fn verify_storage(&mut self) -> Result<()> {
        for index in 0..SLOTS {
            if self.devices[index]
                .as_ref()
                .is_some_and(|d| d.storage.is_some())
            {
                self.with_storage(index, |disk| disk.verify())?;
            }
        }
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
enum Transfer {
    Complete,
    Short,
    Stalled,
}

enum Payload<'a> {
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

impl Disk<'_> {
    fn invalidate(&mut self) {
        self.drive.sectors = 0;
        self.drive.generation = 0;
        self.drive.writable = false;
    }

    fn retire(&mut self) -> Error {
        self.invalidate();
        Error::Device
    }

    fn probe_writes(&mut self) -> core::result::Result<bool, Error> {
        let mut header = [0; 4];
        let allowed = (|| {
            Ok::<_, &'static str>(
                self.execute(Command::ModeSense, &mut header)?
                    && bot::unprotected(header)
                    && self.execute(Command::Synchronize, &mut [])?,
            )
        })()
        .map_err(|_| self.retire())?;
        self.drive.writable = allowed;
        let _ = writeln!(
            Serial::emergency(),
            "deados: USB FAT32 write probe slot={} enabled={allowed}",
            self.drive.slot
        );
        Ok(allowed)
    }

    fn start(&mut self) -> Result<u64> {
        let sectors = self.configure()?;
        self.drive.sectors = sectors;
        let _ = writeln!(
            Serial::emergency(),
            "deados: USB storage slot={} LUN=0 sectors={sectors} initially read-only",
            self.drive.slot
        );
        Ok(sectors)
    }

    fn verify(&mut self) -> Result<()> {
        let sectors = self.start()?;
        self.probe().map_err(|_| "USB verification probe")?;
        if sectors < 105 {
            return Err("USB verification capacity");
        }
        let mut data = [0; MAX_TRANSFER + SECTOR];
        let mut digest = 2166136261u32;
        // Wrap both 16-entry rings and exercise the final legal extent.
        for n in 0..=40 {
            let (lba, len) = if n == 40 {
                (sectors - 65, data.len())
            } else {
                (n, SECTOR)
            };
            self.read_sectors(lba, &mut data[..len])
                .map_err(|_| "USB verification read")?;
            for &byte in &data[..len] {
                digest = (digest ^ u32::from(byte)).wrapping_mul(16777619);
            }
        }
        if self.read_sectors(sectors - 64, &mut data) != Err(Error::Range)
            || self.read_sectors(0, &mut data[..511]) != Err(Error::Range)
            || self.write_sectors(0, &data) != Err(Error::Unsupported)
        {
            return Err("USB verification bounds");
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: USB storage verified sectors={sectors} digest={digest:08x}"
        );
        Ok(())
    }
    // xHCI 4.6.6 and 4.6.8. A running, idle endpoint cannot use
    // Reset Endpoint. Drop and add its context to reset the host data
    // toggle after clearing both device endpoints during BOT recovery.
    fn configure_bulk(&mut self, replace: bool) -> Result<()> {
        let d = &mut self.drive;
        let hc = &mut self.hc;
        let slot = d.slot;
        let plan = d.plan;
        let dev = hc.devices[usize::from(slot - 1)]
            .as_ref()
            .ok_or("missing storage slot")?;
        let stride = hc.layout.stride;
        let dma = &hc.dma;
        dma.clear_input();
        let endpoints = (1 << plan.input.dci) | (1 << plan.output.dci);
        if replace {
            dma.write(INPUT, endpoints);
        }
        dma.write(INPUT + 4, 1 | endpoints);
        dma.slot(
            stride,
            u32::from(plan.input.dci.max(plan.output.dci)),
            dev.port,
            dev.speed,
            dev.route,
        );
        for (endpoint, kind, ring) in [(plan.input, 6, &d.input), (plan.output, 2, &d.output)] {
            let at = INPUT + (usize::from(endpoint.dci) + 1) * stride;
            dma.write(
                at + 4,
                u32::from(endpoint.packet) << 16
                    | u32::from(endpoint.burst) << 8
                    | kind << 3
                    | 3 << 1,
            );
            dma.pointer(at + 8, ring.dequeue(dma));
            dma.write(
                at + 16,
                if kind == 2 {
                    bot::CBW as u32
                } else {
                    SECTOR as u32
                },
            );
        }
        hc.command(Trb::new(12, dma.bus(INPUT), 0, u32::from(slot) << 24))?;
        Ok(())
    }

    fn configure(&mut self) -> Result<u64> {
        if core::mem::replace(&mut self.drive.claimed, true) {
            return Err("storage already claimed");
        }
        self.configure_bulk(false)?;
        let d = &mut self.drive;
        let hc = &mut self.hc;
        let slot = d.slot;
        let plan = d.plan;
        let config = hc.devices[usize::from(slot - 1)]
            .as_ref()
            .unwrap()
            .config
            .value;
        hc.control_out(slot, &mut d.ep0, [0, 9, config, 0, 0, 0, 0, 0])?;
        // BOT 3.2 permits a stall on a single-LUN device.
        let mut lun = [0];
        if hc.read_control(
            slot,
            &mut d.ep0,
            [0xa1, 0xfe, 0, 0, plan.interface, 0, 1, 0],
            &mut lun,
            true,
        )? && lun[0] > 15
        {
            return Err("invalid max LUN");
        }
        if !self.execute(Command::Ready, &mut [])? {
            // Clear initial unit attention once. Do not retry absent media.
            let mut sense = [0; 18];
            if !self.execute(Command::Sense, &mut sense)?
                || sense[0] & 0x7f != 0x70
                || sense[2] & 15 != 6
                || !self.execute(Command::Ready, &mut [])?
            {
                return Err("medium not ready");
            }
        }
        let mut capacity = [0; 8];
        if !self.execute(Command::Capacity, &mut capacity)? {
            return Err("capacity failed");
        }
        bot::sectors(capacity)
    }

    fn connected(&self) -> Result<()> {
        let dev = self.hc.devices[usize::from(self.drive.slot - 1)]
            .as_ref()
            .ok_or("storage removed")?;
        if self.hc.hot.failed || self.hc.regs.read(self.hc.port(dev.port)) & 0x0002_0003 != 3 {
            return Err("storage offline");
        }
        Ok(())
    }

    // xHCI 4.6.8. The stalled transfer is finished. Skip that TRB
    // before submitting the status phase or retrying its reception.
    fn clear_stall(&mut self, input: bool) -> Result<()> {
        self.connected()?;
        let d = &mut self.drive;
        let (ep, ring) = if input {
            (d.plan.input, &d.input)
        } else {
            (d.plan.output, &d.output)
        };
        let flags = (u32::from(d.slot) << 24) | (u32::from(ep.dci) << 16);
        self.hc.command(Trb::new(14, 0, 0, flags))?;
        self.hc.control_out(d.slot, &mut d.ep0, ep.clear_halt())?;
        self.hc
            .command(Trb::new(16, ring.dequeue(&self.hc.dma), 0, flags))?;
        Ok(())
    }

    fn reset_transport(&mut self) -> Result<()> {
        self.connected()?;
        let d = &mut self.drive;
        let hc = &mut self.hc;
        // BOT 5.3.4. No bulk transfer is outstanding. Do not ring
        // either endpoint again until both sides have been reset.
        hc.control_out(d.slot, &mut d.ep0, d.plan.reset())?;
        for ep in [d.plan.input, d.plan.output] {
            let at =
                OUTPUT + usize::from(d.slot - 1) * PAGE + usize::from(ep.dci) * hc.layout.stride;
            match hc.dma.read(at) & 7 {
                1 | 3 => (),
                2 => {
                    let flags = (u32::from(d.slot) << 24) | (u32::from(ep.dci) << 16);
                    hc.command(Trb::new(14, 0, 0, flags))?;
                }
                _ => return Err("bulk endpoint state"),
            }
            hc.control_out(d.slot, &mut d.ep0, ep.clear_halt())?;
        }
        self.configure_bulk(true)
    }

    fn transfer(&mut self, input: bool, offset: usize, len: usize) -> Result<Transfer> {
        let d = &mut self.drive;
        let hc = &mut self.hc;
        let (ring, dci) = if input {
            (&mut d.input, d.plan.input.dci)
        } else {
            (&mut d.output, d.plan.output.dci)
        };
        let td = Trb::new(1, hc.dma.bus(offset), len as u32, 1 << 5);
        let ptr = ring.queue_segment(&hc.dma, &[td], RING_LEN)?;
        fence(Ordering::SeqCst);
        hc.regs
            .write(hc.layout.doorbells + 4 * u64::from(d.slot), u32::from(dci));
        let event = hc
            .wait_completion(32, ptr, d.slot, dci, 0)
            .inspect_err(|reason| hc.hot.fail(reason))?;
        match (event.code(), event.status & 0xffffff) {
            (1, 0) => Ok(Transfer::Complete),
            (6, _) => Ok(Transfer::Stalled),
            (13, residual) if input && (1..=len as u32).contains(&residual) => Ok(Transfer::Short),
            _ => Err("unexpected bulk transfer completion"),
        }
    }

    fn copy_in(&self, offset: usize, bytes: &mut [u8]) {
        for (i, chunk) in bytes.chunks_mut(4).enumerate() {
            let word = self.hc.dma.read(offset + 4 * i).to_le_bytes();
            chunk.copy_from_slice(&word[..chunk.len()]);
        }
    }

    fn execute(&mut self, command: Command, bytes: &mut [u8]) -> Result<bool> {
        // Data-Out commands have their own single-attempt submission.
        // Never replay a valid command failure or an ambiguous xHC wait.
        for attempt in 0..=1 {
            self.connected()?;
            match self.transaction(command, Payload::In(bytes))? {
                Outcome::Passed => return Ok(true),
                Outcome::Failed => return Ok(false),
                Outcome::Reset if attempt == 0 && command.replayable() => self.reset_transport()?,
                Outcome::Reset => break,
            }
        }
        Err("bulk recovery exhausted")
    }

    fn stage(&self, offset: usize, data: &[u8]) {
        for (i, chunk) in data.chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            self.hc.dma.write(offset + 4 * i, u32::from_le_bytes(word));
        }
    }

    fn transaction(&mut self, command: Command, payload: Payload<'_>) -> Result<Outcome> {
        if self.hc.hot.failed {
            return Err("storage offline");
        }
        let request = self.drive.page + REQUEST;
        let status_at = self.drive.page + STATUS;
        let data_at = BULK_START + bot::payload_padding(self.hc.dma.bus(BULK_START));
        assert!(data_at + MAX_TRANSFER <= DMA_BYTES);
        let tag = self.drive.tag.wrapping_add(1);
        let (len, input) = match &payload {
            Payload::In(bytes) if !matches!(command, Command::Write(_)) => (bytes.len(), true),
            Payload::Out(bytes) if matches!(command, Command::Write(_)) => (bytes.len(), false),
            _ => return Err("bulk direction mismatch"),
        };
        let cbw = command.wrapper(tag, len)?;
        self.drive.tag = tag;
        self.stage(request, &cbw);
        if let Payload::Out(bytes) = &payload {
            self.stage(data_at, bytes);
        }
        if self.transfer(false, request, bot::CBW)? != Transfer::Complete {
            return Ok(Outcome::Reset);
        }
        let mut complete = true;
        if len != 0 {
            let data = self.transfer(input, data_at, len)?;
            if data == Transfer::Stalled {
                self.clear_stall(input)?;
            }
            complete = data == Transfer::Complete;
        }
        // BOT 5.3.3, figure 2. A status stall retries just the CSW.
        let mut status = self.transfer(true, status_at, bot::CSW)?;
        if status == Transfer::Stalled {
            self.clear_stall(true)?;
            status = self.transfer(true, status_at, bot::CSW)?;
        }
        if status != Transfer::Complete {
            return Ok(Outcome::Reset);
        }
        let mut csw = [0; bot::CSW];
        self.copy_in(status_at, &mut csw);
        let outcome = bot::outcome(tag, &csw, len, complete);
        if outcome == Outcome::Passed
            && let Payload::In(bytes) = payload
        {
            self.copy_in(data_at, bytes);
        }
        Ok(outcome)
    }

    fn probe(&mut self) -> core::result::Result<(), Error> {
        let slot = self.drive.slot;
        if let Some(table) = partition::scan(self)? {
            for part in table.entries() {
                let layout = foreign::probe(&mut partition::ReadOnly::new(self, part)?)?;
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: USB partition slot={slot} start={} sectors={} format={:?}",
                    part.start,
                    part.sectors,
                    layout.format
                );
            }
        } else {
            let layout = foreign::probe(self)?;
            let _ = writeln!(
                Serial::emergency(),
                "deados: USB whole disk slot={slot} format={:?}",
                layout.format
            );
        }
        Ok(())
    }
}

impl Block for Disk<'_> {
    fn sectors(&self) -> u64 {
        self.drive.sectors
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> core::result::Result<(), Error> {
        self.read_sectors(sector, out)
    }
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> core::result::Result<(), Error> {
        if self.sectors() == 0 || self.hc.hot.failed {
            return Err(Error::Absent);
        }
        check_sectors(self.sectors(), sector, out.len())?;
        for (i, chunk) in out.chunks_mut(bot::MAX_TRANSFER).enumerate() {
            let lba = sector + i as u64 * (bot::MAX_TRANSFER / SECTOR) as u64;
            if self.execute(Command::Read(lba as u32), chunk) != Ok(true) {
                return Err(self.retire());
            }
        }
        Ok(())
    }
    fn write(&mut self, sector: u64, bytes: &[u8; SECTOR]) -> core::result::Result<(), Error> {
        self.write_sectors(sector, bytes)
    }

    fn write_sectors(&mut self, sector: u64, bytes: &[u8]) -> core::result::Result<(), Error> {
        if !self.drive.writable {
            return Err(Error::Unsupported);
        }
        check_sectors(self.sectors(), sector, bytes.len())?;
        for (i, chunk) in bytes.chunks(bot::MAX_TRANSFER).enumerate() {
            let lba = sector + i as u64 * (bot::MAX_TRANSFER / SECTOR) as u64;
            // After submitting the command we cannot know how much was
            // committed on failure. Never replay any part of this write.
            if self.connected().is_err()
                || self.transaction(Command::Write(lba as u32), Payload::Out(chunk))
                    != Ok(Outcome::Passed)
            {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: USB write failed slot={} lba={lba}",
                    self.drive.slot
                );
                return Err(self.retire());
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> core::result::Result<(), Error> {
        if self.drive.writable && self.execute(Command::Synchronize, &mut []) != Ok(true) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: USB flush failed slot={}",
                self.drive.slot
            );
            return Err(self.retire());
        }
        Ok(())
    }
}
