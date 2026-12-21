//! Diagnostic miniport for the EliteBook Intel 6300. Live switch
//! queries use the CSR mapping. Never advertises an Ethernet port.
use super::{
    bootlog,
    clock::{Clock, ticks},
    hal::{DmaBuffer, DmaPool, MmioMapping},
    pci::{Bar, Function, Inventory, Record},
};
use deados_abi as abi;
use deados_kernel::drivers::wlan::iwl6300::{self as hw, Image, Registers, calibration, rx};
use deados_kernel::memory::PhysicalMemory;
#[path = "iwl6300_lab.rs"]
mod diagnostics;
use diagnostics::Lab;

type RxPool<'a, 'b> = (&'a mut DmaPool, &'a mut PhysicalMemory<'b>, Test);
#[derive(Clone, Copy)]
pub(crate) enum Test {
    Receive,
    Calibrate,
    Runtime,
    Scan,
    Lab,
}
impl Test {
    pub(crate) fn from_command(command: &str) -> Option<Self> {
        command.split_ascii_whitespace().find_map(|arg| match arg {
            "iwl6300-rx" => Some(Self::Receive),
            "iwl6300-calibrate" => Some(Self::Calibrate),
            "iwl6300-runtime" => Some(Self::Runtime),
            "iwl6300-scan" => Some(Self::Scan),
            "iwl6300-lab" | "iwl6300-wifi" => Some(Self::Lab),
            _ => None,
        })
    }
}

pub(crate) const BAR_BYTES: u64 = 8192;
pub(crate) struct Adapter {
    pub(crate) bar: Bar,
    pub(crate) base: u64,
    pci: Function,
}

impl Adapter {
    pub(crate) fn from_record(record: Record, inventory: &Inventory) -> Option<Self> {
        if record.header != 0
            || !record.matches(0x8086, 0x4238, 0x0280)
            || record.revision != 0x3e
            || record.capabilities.malformed
        {
            return None;
        }
        let pci = inventory.function(record);
        if pci.read(0x2c) != 0x1111_8086 {
            return None;
        }
        let bar = record.bars[0]?;
        let Bar::Memory {
            base,
            wide: true,
            prefetch: false,
        } = bar
        else {
            return None;
        };
        if base == 0 || base % BAR_BYTES != 0 || base.checked_add(BAR_BYTES).is_none() {
            return None;
        }
        Some(Self { bar, base, pci })
    }
}

// Only the boot-selected diagnostic is eligible. No caller-supplied
// firmware, channels, test level or DMA addresses are accepted.
struct Deferred {
    image: Image<'static>,
    board: hw::Board,
    test: Option<Test>,
    unstarted: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Snapshot {
    pub startup: abi::WlanStartup,
    pub progress: abi::WlanProgress,
    pub fault: abi::WlanFirmwareFault,
}

pub(crate) struct Controller {
    diagnostics: rx::Diagnostics,
    deferred: Option<Deferred>,
    lab: Option<Lab>,
    pci: Function,
    saved: u16,
    mmio: MmioMapping,
    hz: u64,
    pub(crate) scan: Option<hw::scan::Networks>,
    startup: abi::WlanStartup,
    // Never re-post the INIT buffers while replaying their results.
    calibration: Option<(DmaBuffer<rx::RxMemory>, calibration::Results)>,
}

impl Registers for Controller {
    fn read(&mut self, offset: u32) -> u32 {
        // SAFETY: PnP reserves BAR0 exclusively. All accesses are aligned
        // dwords within the fixed CSR/HBUS windows.
        unsafe { self.mmio.read32(offset.into()).expect("6300 read") }
    }
    fn write(&mut self, offset: u32, value: u32) {
        unsafe { self.mmio.write32(offset.into(), value).expect("6300 write") }
    }
    fn delay_us(&self, us: u32) {
        let start = ticks();
        let limit = (self.hz * u64::from(us)).div_ceil(1_000_000);
        while ticks().wrapping_sub(start) < limit {
            core::hint::spin_loop();
        }
    }
}

struct Receiver<'a> {
    nic: &'a mut Controller,
    ram: &'a DmaBuffer<rx::RxMemory>,
    commands: Option<&'a DmaBuffer<calibration::Memory>>,
    management: Option<&'a DmaBuffer<calibration::ManagementRing>>,
    profile: hw::lab::Profile,
    setup_only: bool,
    listen: Option<hw::scan::Band>,
    target: Option<&'a mut hw::scan::Target>,
}
impl Registers for Receiver<'_> {
    fn read(&mut self, o: u32) -> u32 {
        self.nic.read(o)
    }
    fn write(&mut self, o: u32, v: u32) {
        self.nic.write(o, v);
    }
    fn delay_us(&self, us: u32) {
        self.nic.delay_us(us);
    }
}
impl Receiver<'_> {
    fn record_control(&mut self, packet: &[u8]) {
        let t = &mut self.nic.startup;
        if let Some(id) = t.ids.get_mut(usize::from(t.received)) {
            *id = packet[4];
            t.received += 1;
        }
        let length = u16::from_le_bytes([packet[0], packet[1]]) & 0x3fff;
        if packet[4] == 0x66 && length >= 8 && packet[8] < 32 {
            t.operations |= 1 << packet[8];
        }
        if packet[4] == t.command && packet[6] == t.index && packet[7] == 4 {
            t.reply = packet[4];
            t.flags = packet[5];
            t.length = length;
            if length == 5 && packet[4] == 0x18 {
                t.word = u32::from(packet[8]);
            } else if length == 8 {
                t.word = u32::from_le_bytes(packet[8..12].try_into().unwrap());
            }
        }
    }
}

impl rx::Transport for Receiver<'_> {
    fn profile(&self) -> hw::lab::Profile {
        self.profile
    }
    fn listen_band(&self) -> Option<hw::scan::Band> {
        self.listen
    }
    fn target(&mut self) -> Option<&mut hw::scan::Target> {
        self.target.as_deref_mut()
    }
    fn setup_only(&self) -> bool {
        self.setup_only
    }
    fn micros(&self) -> u32 {
        // Only wrapping differences over one bounded band scan are used.
        ((u128::from(ticks()) * 1_000_000) / u128::from(self.nic.hz)) as u32
    }
    fn diagnostics(&mut self) -> &mut rx::Diagnostics {
        &mut self.nic.diagnostics
    }
    fn bus_address(&self) -> u64 {
        self.ram.bus_address()
    }
    fn post(&mut self, d: &[u32; 32]) {
        // SAFETY: fresh, zeroed and pinned through shutdown. Only the CPU
        // writes descriptors, before ownership is published to the device.
        unsafe {
            core::ptr::write_volatile(&raw mut (*self.ram.as_ptr()).descriptors, *d);
        }
    }
    fn closed(&mut self) -> u32 {
        // SAFETY: device-owned aligned status word in the same pinned run.
        unsafe { core::ptr::read_volatile(&raw const (*self.ram.as_ptr()).status[0]) }
    }
    fn prefix(&mut self, index: usize) -> [u8; 40] {
        // SAFETY: array indexing bounds-checks the completed slot. The
        // protocol has acquired it and does not recycle slots during startup.
        let packet = unsafe {
            let buffer = &raw const (*self.ram.as_ptr()).buffers[index];
            core::ptr::read_volatile(buffer.cast::<[u8; 40]>())
        };
        self.record_control(&packet);
        packet
    }
    fn master(&mut self, enable: bool) -> bool {
        let disabled = (self.nic.saved | 0x402) & !4;
        let command = if enable { disabled | 4 } else { disabled };
        self.nic.pci.set_command(command);
        self.nic.pci.command() == command
    }
}

impl calibration::Transport for Receiver<'_> {
    fn copy_packet(&mut self, slot: usize, out: &mut [u8; 4096]) {
        // SAFETY: the ring has acquired this completed page. It cannot
        // be posted again until the caller has finished copying it.
        unsafe {
            let page = (&raw const (*self.ram.as_ptr()).buffers[slot]).cast::<u32>();
            for (i, dst) in out.chunks_exact_mut(4).enumerate() {
                dst.copy_from_slice(&core::ptr::read_volatile(page.add(i)).to_le_bytes());
            }
        }
        // The streaming ring also contains frames. Trace only a reply
        // to the outstanding receiver setup command on the host queue.
        let t = &self.nic.startup;
        if matches!(out[4], 0x98 | 0x10 | 0x14 | 0x95 | 0x18 | 0x4e)
            && out[4] == t.command
            && out[6] == t.index
            && out[7] == 4
        {
            self.record_control(out);
        }
    }

    fn management_base(&self) -> u64 {
        self.management.map_or(0, DmaBuffer::bus_address)
    }
    fn stage_management(
        &mut self,
        slot: u8,
        descriptor: [u8; 128],
        command: &[u8],
    ) -> Result<(), hw::Error> {
        let data = command.get(60..62) == Some(&[8, 0x41]);
        if (data && command.len() > 2048) || (!data && (slot > 5 || command.len() > 256)) {
            return Err(hw::Error::CommandQueue);
        }
        let index = slot as usize;
        let ring = self
            .management
            .as_ref()
            .ok_or(hw::Error::CommandQueue)?
            .as_ptr();
        // SAFETY: lengths and indices are bounded above. The initial
        // exchanges have dedicated buffers. The single protected data
        // buffer and its TFD are reused only after a matching completion.
        // The serialized owner publishes Q0 after these writes.
        unsafe {
            core::ptr::copy_nonoverlapping(
                command.as_ptr(),
                if data {
                    (&raw mut (*ring).data).cast()
                } else {
                    (&raw mut (*ring).command[index]).cast()
                },
                command.len(),
            );
            core::ptr::write_volatile(&raw mut (*ring).entries[index], descriptor);
        }
        Ok(())
    }
    fn command_base(&self) -> u64 {
        self.commands.map_or(0, DmaBuffer::bus_address)
    }
    fn post_command(&mut self, index: u8, descriptor: [u8; 128], header: [u8; 4], data: &[u8]) {
        let buffer = self
            .commands
            .as_ref()
            .expect("checked command allocation")
            .as_ptr();
        assert!(data.len() <= 4088);
        if header[0] != 0x80 {
            let t = &mut self.nic.startup;
            t.command = header[0];
            t.index = index;
            t.reply = 0;
            t.flags = 0;
            t.length = 0;
            t.word = 0;
        }
        // SAFETY: the pinned command page is exclusive to the one outstanding
        // command. Source bytes are CPU-owned, from a different allocation.
        // The doorbell is advanced only after the release fence in submit().
        unsafe {
            let body = (&raw mut (*buffer).command).cast::<u8>();
            core::ptr::copy_nonoverlapping(header.as_ptr(), body, 4);
            core::ptr::copy_nonoverlapping(data.as_ptr(), body.add(4), data.len());
            core::ptr::write_volatile(&raw mut (*buffer).ring[usize::from(index)], descriptor);
        }
    }
}

impl Controller {
    fn snapshot(&self) -> Snapshot {
        use hw::Error;
        let diag = &self.diagnostics;
        let s = &diag.scan;
        let mut p = abi::WlanProgress {
            index: s.index,
            band: s.band,
            expected: s.expected,
            results: s.results,
            last: s.last,
            length: s.length,
            channel: s.channel,
            status: s.status,
            ..Default::default()
        };
        p.cause = match diag.cause {
            None => 0,
            Some(Error::ReceiverConfig) => abi::WLAN_FW_RECEIVER_CONFIG,
            Some(Error::ReceiverPending(id)) => {
                p.last = id;
                abi::WLAN_FW_RECEIVER_PENDING
            }
            Some(Error::ReceiverSetup) => abi::WLAN_FW_RECEIVER_SETUP,
            Some(Error::ScanReply(_)) => abi::WLAN_FW_SCAN_INVALID,
            Some(Error::ScanTimeout(_)) => abi::WLAN_FW_SCAN_TIMEOUT,
            Some(Error::Interrupt(bits)) => {
                p.interrupt = bits;
                abi::WLAN_FW_INIT_ERROR
            }
            Some(Error::Blocked) => abi::WLAN_FW_DEFERRED,
            Some(Error::Queue) => abi::WLAN_FW_RX_FAILED,
            Some(Error::CommandQueue) => abi::WLAN_FW_COMMAND_FAILED,
            Some(Error::ReplayTimeout(_)) => abi::WLAN_FW_REPLAY_TIMEOUT,
            Some(Error::ReplayReply(_) | Error::ReplayStatus(_, _)) => abi::WLAN_FW_REPLAY_REJECTED,
            Some(Error::Coexistence) => abi::WLAN_FW_COEX_FAILED,
            Some(Error::Crystal) => abi::WLAN_FW_CRYSTAL_FAILED,
            Some(Error::CalibrationReply) => abi::WLAN_FW_CALIB_INVALID,
            Some(Error::CalibrationEmpty) => abi::WLAN_FW_CALIB_EMPTY,
            Some(Error::CalibrationTimeout) => abi::WLAN_FW_CALIB_TIMEOUT,
            Some(Error::CalibrationFull) => abi::WLAN_FW_CALIB_FULL,
            Some(Error::CommandTimeout) => abi::WLAN_FW_COMMAND_TIMEOUT,
            Some(error) => deados_kernel::drivers::wlan::probe_failure(error),
        };
        for (failed, bit) in [
            (diag.stop.halt, abi::WLAN_STOP_HALT),
            (diag.stop.tx, abi::WLAN_STOP_TX),
            (diag.stop.queue, abi::WLAN_STOP_QUEUE),
            (diag.stop.scheduler, abi::WLAN_STOP_SCHEDULER),
            (diag.stop.rx, abi::WLAN_STOP_RX),
            (diag.stop.drain, abi::WLAN_STOP_DRAIN),
            (diag.stop.pci, abi::WLAN_STOP_PCI),
            (diag.stop.reset, abi::WLAN_STOP_RESET),
        ] {
            if failed {
                p.stop |= bit;
            }
        }
        if s.submitted {
            p.flags |= abi::WLAN_SCAN_POSTED;
        }
        if s.ack {
            p.flags |= abi::WLAN_SCAN_ACK;
        }
        if s.started {
            p.flags |= abi::WLAN_SCAN_STARTED;
        }
        if s.complete {
            p.flags |= abi::WLAN_SCAN_DONE;
        }
        Snapshot {
            startup: self.startup,
            progress: p,
            fault: diag
                .fault
                .map_or_else(Default::default, |f| abi::WlanFirmwareFault {
                    valid: 1,
                    id: f.id,
                    line: f.line,
                    command: f.command,
                }),
        }
    }

    pub(crate) fn start(
        adapter: Adapter,
        mmio: MmioMapping,
        firmware: Option<&'static [u8]>,
        report: &mut abi::WlanRadio,
        startup: &mut Snapshot,
        rx_pool: Option<RxPool<'_, '_>>,
    ) -> Result<Self, &'static str> {
        report.firmware = abi::WLAN_PROBE_PCI;
        let pci = adapter.pci;
        let saved = pci.command();
        if saved == u16::MAX {
            return Err("PCI unavailable");
        }
        let mut controller = Self {
            pci,
            saved,
            mmio,
            hz: Clock::calibrate_tsc().inspect_err(|_| report.firmware = abi::WLAN_PROBE_TIMER)?,
            diagnostics: rx::Diagnostics::default(),
            deferred: None,
            lab: None,
            calibration: None,
            scan: None,
            startup: abi::WlanStartup::default(),
        };
        // Memory decode, INTx masked, no bus mastering.
        pci.set_command((saved | 0x402) & !4);
        if pci.command() & 0x406 != 0x402 {
            controller.stop()?;
            return Err("PCI command");
        }
        let result = controller.initialize(firmware, rx_pool, report);
        *startup = controller.snapshot();
        report.calibration_records = controller
            .calibration
            .as_ref()
            .map_or(0, |(_, result)| result.slots.count_ones() as u8);
        match result {
            Ok(status) => {
                report.firmware = status;
                Ok(controller)
            }
            Err(error) => {
                report.firmware = deados_kernel::drivers::wlan::probe_failure(error);
                // No live switch query is possible after releasing the BAR.
                report.rf_switch = 0;
                bootlog::line(format_args!("deados: iwl6300 initialization {error:?}"));
                controller
                    .stop()
                    .inspect_err(|_| report.firmware = abi::WLAN_PROBE_RESTORE)?;
                Err("radio probe")
            }
        }
    }

    fn initialize(
        &mut self,
        firmware: Option<&'static [u8]>,
        rx_pool: Option<RxPool<'_, '_>>,
        report: &mut abi::WlanRadio,
    ) -> Result<u8, hw::Error> {
        let mut words = [0; hw::WORDS];
        hw::read_shadow(self, &mut words)?;
        let board = hw::decode(&words)?;
        let (channels_2g, channels_5g) = board.channels.counts();
        // Preserve validated board data even if firmware or shutdown fails.
        *report = abi::WlanRadio {
            mac: board.mac,
            nvm_version: board.version,
            radio: board.radio,
            calibration: board.calibration,
            channels_2g,
            channels_5g,
            ..Default::default()
        };
        let allowed = hw::radio_allowed(self)?;
        let status = match firmware {
            None => 0,
            Some(bytes) => match Image::parse(bytes) {
                None => abi::WLAN_FW_REJECTED,
                Some(image) => {
                    let test = rx_pool.as_ref().map(|pool| pool.2);
                    if matches!(test, Some(Test::Lab)) {
                        let (pool, memory, _) = rx_pool.unwrap();
                        if board.calibration != 6 || board.crystal.is_none() {
                            return Ok(abi::WLAN_PROBE_TRIM);
                        }
                        self.lab = Lab::reserve(pool, memory, image, board);
                        report.rf_switch = self.switch();
                        return Ok(if self.lab.is_some() {
                            abi::WLAN_FW_LAB_READY
                        } else {
                            abi::WLAN_FW_RX_FAILED
                        });
                    }
                    let status = if allowed {
                        self.probe_init(&image, rx_pool, &board)?
                    } else {
                        abi::WLAN_FW_DEFERRED
                    };
                    if status == abi::WLAN_FW_DEFERRED {
                        self.deferred = Some(Deferred {
                            image,
                            board,
                            test,
                            unstarted: !allowed,
                        });
                    }
                    status
                }
            },
        };
        bootlog::line(format_args!(
            "deados: iwl6300 NVM={:04x} calibration={} RF allowed={} channels={}/{} firmware={} (diagnostics only)",
            board.version, board.calibration, allowed, channels_2g, channels_5g, status
        ));
        report.rf_switch = self.switch();
        Ok(status)
    }

    /// Only a blocked pre-launch check gets automatic late boot processing.
    /// A block during an actual transaction requires an explicit retry.
    pub(crate) fn resume(
        &mut self,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
        report: &mut abi::WlanRadio,
        startup: &mut Snapshot,
        boot: bool,
    ) -> Result<u32, hw::Error> {
        if self.deferred.as_ref().is_none_or(|d| boot && !d.unstarted) {
            return Ok(1168); // No pending startup.
        }
        if !hw::resume_ready(self, boot)? {
            report.rf_switch = self.switch();
            return Ok(21); // Still blocked. Preserve the request.
        }
        if self.pci.command() & 0x406 != 0x402 {
            return Err(hw::Error::Quiesce);
        }
        let mut pending = self.deferred.take().expect("checked deferred startup");
        // A mid-flight RF block reaches here only after clean teardown.
        // Old DMA runs stay pinned. Never reuse their rings or results.
        self.diagnostics = rx::Diagnostics::default();
        self.startup = abi::WlanStartup::default();
        self.calibration = None;
        self.scan = None;
        let result = self.probe_init(
            &pending.image,
            pending.test.map(|test| (pool, memory, test)),
            &pending.board,
        );
        *startup = self.snapshot();
        report.calibration_records = self
            .calibration
            .as_ref()
            .map_or(0, |(_, result)| result.slots.count_ones() as u8);
        report.rf_switch = self.switch();
        report.firmware = result?;
        if report.firmware == abi::WLAN_FW_DEFERRED {
            if boot {
                pending.unstarted = false;
                self.deferred = Some(pending);
            } else {
                report.firmware = abi::WLAN_FW_RF_INTERRUPTED;
            }
            return Ok(21);
        }
        Ok(match report.firmware {
            abi::WLAN_FW_INIT_IRQ
            | abi::WLAN_FW_INIT_REPLY
            | abi::WLAN_FW_CALIB_COMPLETE
            | abi::WLAN_FW_RUNTIME_ACK
            | abi::WLAN_FW_SCAN_COMPLETE => 0,
            _ => 31, // Failed diagnostic. Exact result remains in the inventory.
        })
    }

    fn probe_init(
        &mut self,
        image: &Image<'_>,
        pool: Option<RxPool<'_, '_>>,
        board: &hw::Board,
    ) -> Result<u8, hw::Error> {
        let result = if let Some((pool, memory, test)) = pool {
            let profile = hw::lab::Profile::standard(board.radio)?;
            let (commands, crystal) =
                if matches!(test, Test::Calibrate | Test::Runtime | Test::Scan) {
                    let Some(crystal) = board.crystal else {
                        return Ok(abi::WLAN_PROBE_TRIM);
                    };
                    if board.calibration != 6 {
                        return Ok(abi::WLAN_FW_COMMAND_FAILED);
                    }
                    let Ok(buffer) = pool.allocate::<calibration::Memory>(memory, 32) else {
                        return Ok(abi::WLAN_FW_COMMAND_FAILED);
                    };
                    (Some(buffer), Some(crystal))
                } else {
                    (None, None)
                };
            match pool.allocate::<rx::RxMemory>(memory, 32) {
                Ok(buffer) => {
                    self.startup.stage = 1;
                    // DmaPool pins the private run even after a stop timeout.
                    let mut receiver = Receiver {
                        nic: self,
                        ram: &buffer,
                        commands: commands.as_ref(),
                        profile,
                        setup_only: false,
                        listen: None,
                        target: None,
                        management: None,
                    };
                    match crystal {
                        None => rx::probe(&mut receiver, image).map(|()| abi::WLAN_FW_INIT_REPLY),
                        Some(crystal) => calibration::probe(&mut receiver, image, crystal)
                            .and_then(|results| {
                                bootlog::line(format_args!(
                                    "deados: iwl6300 INIT calibration slots={:04x} opcodes={:08x}",
                                    results.slots, results.operations
                                ));
                                self.calibration = Some((buffer, results));
                                if matches!(test, Test::Runtime | Test::Scan) {
                                    self.probe_runtime(
                                        image,
                                        pool,
                                        memory,
                                        commands,
                                        crystal,
                                        board,
                                        matches!(test, Test::Scan),
                                    )
                                } else {
                                    Ok(abi::WLAN_FW_CALIB_COMPLETE)
                                }
                            }),
                    }
                }
                Err(reason) => {
                    bootlog::line(format_args!("deados: iwl6300 RX allocation {reason}"));
                    Err(hw::Error::Queue)
                }
            }
        } else {
            hw::start_isolated(self, image).map(|()| abi::WLAN_FW_INIT_IRQ)
        };
        Self::init_status(result)
    }

    fn init_status(result: Result<u8, hw::Error>) -> Result<u8, hw::Error> {
        use hw::Error;
        let Err(error) = result else { return result };
        bootlog::line(format_args!("deados: iwl6300 INIT {error:?}"));
        Ok(match error {
            Error::Verify | Error::ProcessorRunning => abi::WLAN_FW_FAILED,
            Error::Blocked => abi::WLAN_FW_DEFERRED,
            Error::StartupTimeout(flags) if flags & 1 != 0 => abi::WLAN_FW_NO_REPLY,
            Error::StartupTimeout(_) => abi::WLAN_FW_INIT_TIMEOUT,
            Error::CommandQueue => abi::WLAN_FW_COMMAND_FAILED,
            Error::CommandTimeout => abi::WLAN_FW_COMMAND_TIMEOUT,
            Error::Coexistence => abi::WLAN_FW_COEX_FAILED,
            Error::Crystal => abi::WLAN_FW_CRYSTAL_FAILED,
            Error::CalibrationTimeout => abi::WLAN_FW_CALIB_TIMEOUT,
            Error::CalibrationEmpty => abi::WLAN_FW_CALIB_EMPTY,
            Error::CalibrationFull => abi::WLAN_FW_CALIB_FULL,
            Error::CalibrationReply => abi::WLAN_FW_CALIB_INVALID,
            Error::Queue => abi::WLAN_FW_RX_FAILED,
            Error::Reply => abi::WLAN_FW_BAD_REPLY,
            Error::Interrupt(_) | Error::StaleInterrupt => abi::WLAN_FW_INIT_ERROR,
            _ => return Err(error),
        })
    }

    fn probe_runtime(
        &mut self,
        image: &Image<'_>,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
        commands: Option<DmaBuffer<calibration::Memory>>,
        crystal: [u8; 2],
        board: &hw::Board,
        discover: bool,
    ) -> Result<u8, hw::Error> {
        use hw::Error;
        let profile = hw::lab::Profile::standard(board.radio)?;
        let scan = discover.then_some((&board.channels, board.mac));
        // INIT quiesced both engines, reset the processor and revoked bus
        // mastering. Never substitute a previous boot's calibration data.
        if self.pci.command() & 6 != 2 {
            return Err(Error::Quiesce);
        }
        let Ok(ram) = pool.allocate::<rx::RxMemory>(memory, 32) else {
            return Ok(abi::WLAN_FW_RUNTIME_QUEUE);
        };
        let Some((init, results)) = self.calibration.take() else {
            return Err(Error::CalibrationReply);
        };
        // SAFETY: the old RX run is pinned and no longer published to the
        // device. Runtime exclusively owns the new RX allocation, with a
        // zero status word, while the old one is borrowed immutably.
        let records = unsafe { &(*init.as_ptr()).buffers };
        self.diagnostics = rx::Diagnostics::default();
        self.startup = abi::WlanStartup {
            stage: 2,
            // Runtime resets the command trace. Keep the mask of the
            // validated INIT records provided for replay.
            operations: results.operations,
            ..Default::default()
        };
        let result = calibration::replay(
            &mut Receiver {
                nic: self,
                ram: &ram,
                commands: commands.as_ref(),
                profile,
                setup_only: false,
                listen: None,
                target: None,
                management: None,
            },
            image,
            records,
            results,
            crystal,
            scan,
        );
        self.calibration = Some((init, results));
        // A scan must never log SSIDs, even in a verbose boot.
        bootlog::line(format_args!(
            "deados: iwl6300 runtime {:?}",
            result
                .as_ref()
                .map(|scan| scan.as_ref().map(|s| (s.channels, s.count)))
        ));
        self.runtime_status(result)
    }

    fn runtime_status(
        &mut self,
        result: Result<Option<hw::scan::Networks>, hw::Error>,
    ) -> Result<u8, hw::Error> {
        use hw::Error;
        Ok(match result {
            Ok(None) => abi::WLAN_FW_RUNTIME_ACK,
            Ok(Some(networks)) => {
                self.scan = Some(networks);
                abi::WLAN_FW_SCAN_COMPLETE
            }
            Err(Error::Coexistence) => abi::WLAN_FW_COEX_FAILED,
            Err(Error::Crystal) => abi::WLAN_FW_CRYSTAL_FAILED,
            Err(Error::ReceiverConfig) => abi::WLAN_FW_RECEIVER_CONFIG,
            Err(Error::ReceiverPending(_)) => abi::WLAN_FW_RECEIVER_PENDING,
            Err(Error::ReceiverSetup) => abi::WLAN_FW_RECEIVER_SETUP,
            Err(Error::ScanTimeout(_)) => abi::WLAN_FW_SCAN_TIMEOUT,
            Err(Error::ScanReply(_)) => abi::WLAN_FW_SCAN_INVALID,
            Err(Error::ReplayTimeout(_)) => abi::WLAN_FW_REPLAY_TIMEOUT,
            Err(Error::ReplayReply(_) | Error::ReplayStatus(_, _) | Error::CalibrationReply) => {
                abi::WLAN_FW_REPLAY_REJECTED
            }
            Err(Error::Queue | Error::CommandQueue) => abi::WLAN_FW_RUNTIME_QUEUE,
            Err(Error::StartupTimeout(flags)) if flags & 1 != 0 => abi::WLAN_FW_RUNTIME_NO_REPLY,
            Err(
                Error::StartupTimeout(_)
                | Error::Reply
                | Error::Verify
                | Error::StaleInterrupt
                | Error::Interrupt(_),
            ) => abi::WLAN_FW_RUNTIME_FAILED,
            Err(error) => return Err(error),
        })
    }

    pub(crate) fn switch(&mut self) -> u8 {
        match hw::radio_allowed(self) {
            Ok(true) => abi::WLAN_RF_ALLOWED,
            Ok(false) => abi::WLAN_RF_BLOCKED,
            Err(_) => 0,
        }
    }

    pub(crate) fn stop(mut self) -> Result<(), &'static str> {
        let failed = self.associated() && self.service_link(true, None).is_err();
        // Never re-enable a previous owner's DMA on shutdown.
        self.pci.set_command(self.saved & !4);
        if self.pci.command() != self.saved & !4 {
            return Err("PCI restore");
        }
        if failed {
            return Err("WLAN shutdown");
        }
        Ok(())
    }
}
