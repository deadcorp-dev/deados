//! One batch of Intel 6000 notifications, shared by the ALIVE and
//! calibration tests. Only the opt-in runtime scan recycles completed slots.
use super::{
    ALIVE, Error, Firmware, Image, RESET, Registers, Stage, check_status, halted, prepare_start,
    read, reset_processor, wait,
};
use core::{
    mem::{offset_of, size_of},
    sync::atomic::{Ordering, fence},
};

const KEEP_WARM: u32 = 0x197c;
const STATUS: u32 = 0x1bc0;
const BASE: u32 = 0x1bc4;
const TAIL: u32 = 0x1bc8;
const HEAD: u32 = 0x1bcc;
const CONFIG: u32 = 0x1c00;
const RX_STATUS: u32 = 0x1c44;
const RX_IDLE: u32 = 1 << 24;
const STOP_MASTER: u32 = 1 << 9;
const MASTER_DISABLED: u32 = 1 << 8;
const RING_LOG: u32 = 5;
const PAGE: usize = 4096;
const POSTED: usize = 16;
// Both the INIT slot mask and the streaming reader consume one message
// per completed 4 KiB page. Without FH_RCSR_CHNL0_RX_CONFIG_SINGLE_FRAME_MSK
// several notifications can share a page and only the first is observed.
const SINGLE_FRAME: u32 = 1 << 15;
const CONFIG_VALUE: u32 = (1 << 31) | (RING_LOG << 20) | SINGLE_FRAME | (1 << 12) | (0x10 << 4) | 4;

#[repr(C, align(4096))]
pub struct RxMemory {
    pub descriptors: [u32; 1 << RING_LOG],
    pad: [u8; 128],
    pub status: [u32; 4],
    reserved: [u8; PAGE - 272],
    warm: [u8; PAGE],
    pub buffers: [[u8; PAGE]; POSTED],
}
const _: () = {
    assert!(offset_of!(RxMemory, descriptors) == 0);
    assert!(offset_of!(RxMemory, status) == 256);
    assert!(offset_of!(RxMemory, warm) == PAGE);
    assert!(offset_of!(RxMemory, buffers) == 2 * PAGE);
    assert!(size_of::<RxMemory>() == (2 + POSTED) * PAGE);
    assert!(POSTED % 8 == 0 && POSTED + 2 <= 1 << RING_LOG);
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fault {
    pub id: u32,
    pub line: u32,
    pub command: u32,
}

// Intel DVM iwl_error_event_table. Only read fixed metadata from the
// validated image's 80 KiB device data SRAM. No event log or frame data.
fn firmware_fault(io: &mut impl Registers, base: u32) -> Option<Fault> {
    const TABLE_BYTES: u32 = 37 * 4;
    if base & 3 != 0 || !(0x800000..=0x814000 - TABLE_BYTES).contains(&base) {
        return None;
    }
    let mut field = |word: u32| {
        io.write(super::MEM_RADDR, base + word * 4);
        read(io, super::MEM_RDATA).ok()
    };
    let valid = field(0)?;
    if valid == 0 {
        return None;
    }
    let fault = Fault {
        id: field(1)?,
        line: field(9)?,
        command: field(22)?,
    };
    (field(0)? == valid).then_some(fault)
}

#[derive(Default, Clone, Copy)]
pub struct Diagnostics {
    pub fault: Option<Fault>,
    pub cause: Option<Error>,
    pub stop: Shutdown,
    pub scan: super::scan::Trace,
    pub transport: super::calibration::QueueTrace,
}

/// Each field marks a separate failed verification. All remaining
/// shutdown steps still run even when more than one has failed.
#[derive(Default, Clone, Copy)]
pub struct Shutdown {
    pub halt: bool,
    pub tx: bool,
    pub queue: bool,
    pub scheduler: bool,
    pub rx: bool,
    pub drain: bool,
    pub pci: bool,
    pub reset: bool,
}

impl Diagnostics {
    pub(super) fn record<T>(&mut self, result: &Result<T, Error>) {
        if let Err(e) = result
            && *e != Error::Quiesce
        {
            self.cause.get_or_insert(*e);
        }
    }
}

pub trait Transport: Registers {
    fn profile(&self) -> super::lab::Profile {
        super::lab::Profile::Baseline
    }
    fn listen_band(&self) -> Option<super::scan::Band> {
        None
    }
    fn target(&mut self) -> Option<&mut super::scan::Target> {
        None
    }
    fn setup_only(&self) -> bool {
        false
    }
    fn diagnostics(&mut self) -> &mut Diagnostics;
    fn micros(&self) -> u32;
    fn bus_address(&self) -> u64;
    fn post(&mut self, descriptors: &[u32; 32]);
    fn closed(&mut self) -> u32;
    fn prefix(&mut self, index: usize) -> [u8; 40];
    /// Set PCI bus mastering and confirm the new command word.
    fn master(&mut self, enable: bool) -> bool;
}

pub(super) struct Batch {
    descriptors: [u32; 32],
    base: u64,
    consumed: usize,
    published: usize,
    error_table: Option<u32>,
}

impl Batch {
    fn prepare(base: u64) -> Result<Self, Error> {
        if base == 0
            || base % PAGE as u64 != 0
            || base > (1u64 << 36) - size_of::<RxMemory>() as u64
        {
            return Err(Error::Queue);
        }
        let mut descriptors = [0; 32];
        for (i, d) in descriptors[..POSTED].iter_mut().enumerate() {
            let address = base + (offset_of!(RxMemory, buffers) + i * PAGE) as u64;
            *d = (address >> 8) as u32;
        }
        // Mirror the same pages in the second half of the descriptor
        // ring. Only the first half is initially visible to the device.
        descriptors.copy_within(..POSTED, POSTED);
        Ok(Self {
            descriptors,
            base,
            consumed: 0,
            published: POSTED,
            error_table: None,
        })
    }

    fn program(&self, io: &mut impl Transport) -> Result<(), Error> {
        halted(io)?;
        let base = (self.base >> 8) as u32;
        let status = ((self.base + offset_of!(RxMemory, status) as u64) >> 4) as u32;
        let warm = ((self.base + offset_of!(RxMemory, warm) as u64) >> 4) as u32;
        io.write(CONFIG, 0);
        wait(io, RX_STATUS, RX_IDLE, 2000, Error::Queue)?;
        io.write(TAIL, 0);
        if read(io, HEAD)? != 0 {
            return Err(Error::Queue);
        }
        io.write(KEEP_WARM, warm);
        io.write(BASE, base);
        io.write(STATUS, status);
        if read(io, BASE)? != base || read(io, STATUS)? != status || read(io, KEEP_WARM)? != warm {
            return Err(Error::Queue);
        }
        io.post(&self.descriptors);
        fence(Ordering::Release);
        io.write(CONFIG, CONFIG_VALUE);
        // Verify the packet layout before publishing descriptors or
        // granting PCI bus mastering. Stop on unsupported readback.
        let required = (3 << 30) | SINGLE_FRAME;
        if read(io, CONFIG)? & required != CONFIG_VALUE & required {
            return Err(Error::Queue);
        }
        io.write(TAIL, POSTED as u32);
        if read(io, TAIL)? != POSTED as u32 {
            return Err(Error::Queue);
        }
        Ok(())
    }

    pub(super) fn next(
        &mut self,
        io: &mut impl Transport,
    ) -> Result<Option<(usize, [u8; 40])>, Error> {
        // The hardware writes the closed index after the packet. Consume
        // only completed slots. Nothing is ever re-posted here.
        let closed = io.closed() as usize & 0xfff;
        if !(self.consumed..=POSTED).contains(&closed) {
            return Err(Error::Queue);
        }
        fence(Ordering::Acquire);
        if self.consumed == closed {
            return Ok(None);
        }
        let index = self.consumed;
        self.consumed += 1;
        Ok(Some((index, io.prefix(index))))
    }
    pub(super) fn pending(&self, io: &mut impl Transport) -> Result<usize, Error> {
        let closed = (io.closed() & 0xfff) as usize;
        let pending = closed.wrapping_sub(self.consumed) & 31;
        if closed >= 32 || pending > self.published - self.consumed {
            return Err(Error::Queue);
        }
        Ok(pending)
    }

    /// Switch permanently to streaming only after the last replay ACK.
    /// No more than 16 of the 32 descriptors are live, so no page can
    /// be owned by the CPU and the radio at the same time.
    pub(super) fn receive_packet(
        &mut self,
        io: &mut impl super::calibration::Transport,
        out: &mut [u8; PAGE],
    ) -> Result<Option<usize>, Error> {
        let pending = self.pending(io)?;
        // Validate against the previous tail before publishing new pages.
        let next = POSTED + (self.consumed & !7);
        if next > self.published {
            fence(Ordering::Release);
            io.write(TAIL, (next % 32) as u32);
            self.published = next;
        }
        if pending == 0 {
            return Ok(None);
        }
        fence(Ordering::Acquire);
        let slot = self.consumed % POSTED;
        io.copy_packet(slot, out);
        self.consumed += 1;
        let len = usize::from(u16::from_le_bytes([out[0], out[1]]) & 0x3fff);
        if !(4..=PAGE - 4).contains(&len) {
            return Err(Error::Queue);
        }
        Ok(Some(len))
    }

    pub(super) fn record<T>(&mut self, io: &mut impl Transport, result: &Result<T, Error>) {
        io.diagnostics().record(result);
        // Interrupt status is acknowledged by reset. Snapshot before
        // either queue shutdown path, once per validated ALIVE.
        if let Err(Error::Interrupt(bits)) = result
            && bits & (1 << 25) != 0
            && bits & (1 << 29) == 0
            && let Some(base) = self.error_table.take()
        {
            let fault = firmware_fault(io, base);
            io.diagnostics().fault = fault;
        }
    }

    fn poll(&mut self, io: &mut impl Transport, stage: Stage) -> Result<bool, Error> {
        while let Some((_, prefix)) = self.next(io)? {
            if alive_reply(&prefix, stage)? {
                self.error_table = Some(u32::from_le_bytes(prefix[28..32].try_into().unwrap()));
                return Ok(true);
            }
        }
        Ok(false)
    }
}

// FH length excludes its own dword and includes the four-byte command
// header. Only consume the common 32-byte ALIVE payload. Longer INIT
// reports can contain board-specific data after this prefix.
fn alive_reply(bytes: &[u8; 40], stage: Stage) -> Result<bool, Error> {
    let len = u16::from_le_bytes([bytes[0], bytes[1]]) & 0x3fff;
    if !(4..=4092).contains(&len) || bytes[4] == 2 {
        return Err(Error::Reply);
    }
    if bytes[4] != 1 {
        return Ok(false);
    }
    if len < 36
        || bytes[5] != 0
        || bytes[7] & 0x80 == 0
        || bytes[8 + 13]
            != match stage {
                Stage::Init => 9,
                Stage::Runtime => 0,
            }
        || bytes[8 + 28..8 + 32] != 1u32.to_le_bytes()
    {
        return Err(Error::Reply);
    }
    Ok(true)
}

fn receive(io: &mut impl Transport, batch: &mut Batch, stage: Stage) -> Result<(), Error> {
    batch.program(io)?;
    prepare_start(io)?;
    if !io.master(true) {
        return Err(Error::Queue);
    }
    io.write(RESET, 0);
    let mut last = 0;
    let mut reply = false;
    for _ in 0..10000 {
        last = check_status(io)?;
        reply = reply || batch.poll(io, stage)?;
        if last & ALIVE != 0 && reply {
            return Ok(());
        }
        io.delay_us(50);
    }
    Err(Error::StartupTimeout(last))
}

fn stop(io: &mut impl Transport, settings: &super::lab::Settings) -> Result<(), Error> {
    // Always revoke PCI DMA and attempt reset, even after an idle timeout.
    let idle = super::calibration::wait_access(io)
        .and_then(|_| read(io, RX_STATUS))
        .and_then(|_| {
            io.write(CONFIG, 0);
            wait(io, RX_STATUS, RX_IDLE, 2000, Error::Quiesce)
        });
    let stopped = io.diagnostics().stop;
    let link =
        if idle.is_ok() && !stopped.halt && !stopped.tx && !stopped.queue && !stopped.scheduler {
            settings.restore_scan(io)
        } else {
            // Do not access the peripheral window after an uncertain stop.
            // Quiesce already takes precedence and retires this controller.
            Ok(())
        };
    let drained = read(io, RESET).and_then(|state| {
        io.write(RESET, state | STOP_MASTER);
        wait(io, RESET, MASTER_DISABLED, 2000, Error::Quiesce)
    });
    let off = io.master(false);
    // Restore PRPH while MAC access is held, before the final reset.
    let power = settings.restore_power(io);
    let reset = reset_processor(io);
    let interface = settings.restore_interface(io);
    let status = &mut io.diagnostics().stop;
    status.rx = idle.is_err();
    status.drain = drained.is_err();
    status.pci = !off;
    status.reset = reset.is_err();
    if status.pci || status.rx || status.drain || status.reset {
        return Err(Error::Quiesce);
    }
    link.and(power).and(interface)
}

/// Start just the initialization image and require both a fresh interrupt
/// and a valid ALIVE notification before reporting success.
///
/// The transport owns its pinned coherent allocation through shutdown.
pub fn probe(io: &mut impl Transport, image: &Image<'_>) -> Result<(), Error> {
    with_alive(io, image, Stage::Init, false, |_, _| Ok(()))
}

pub(super) fn with_alive<R: Transport, T>(
    io: &mut R,
    image: &Image<'_>,
    stage: Stage,
    scanning: bool,
    after: impl FnOnce(&mut R, &mut Batch) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut runtime = Running::start(io, image, stage, scanning)?;
    let result = after(io, &mut runtime.batch);
    runtime.batch.record(io, &result);
    runtime.stop(io).and(result)
}

#[must_use]
pub(super) struct Running {
    pub(super) batch: Batch,
    settings: super::lab::Settings,
    firmware: Firmware,
}

impl Running {
    pub(super) fn start(
        io: &mut impl Transport,
        image: &Image<'_>,
        stage: Stage,
        scanning: bool,
    ) -> Result<Self, Error> {
        let mut batch = Batch::prepare(io.bus_address())?;
        let firmware = Firmware::start(io, image, stage)?;
        if let Err(error) = prepare_start(io) {
            return firmware.release(io).and(Err(error));
        }
        // Request the 6000 flow-handler clock via a dword PRPH access.
        io.write(0x444, (3 << 24) | 0x3004);
        io.write(0x44c, 1 << 9);
        io.delay_us(30);
        let mut settings = super::lab::Settings::default();
        let profile = io.profile();
        let result = (|| {
            // No inherited transmit work may become reachable when PCI
            // mastering is enabled for the receive-only handshake.
            for channel in 0..8 {
                if read(io, 0x1d00 + 32 * channel)? & (3 << 30) != 0 {
                    return Err(Error::Busy);
                }
            }
            if scanning {
                settings.prepare_scan(io)?;
            }
            settings.apply(io, profile)?;
            receive(io, &mut batch, stage)?;
            Ok(())
        })();
        batch.record(io, &result);
        let runtime = Self {
            batch,
            settings,
            firmware,
        };
        match result {
            Ok(()) => Ok(runtime),
            Err(error) => runtime.stop(io).and(Err(error)),
        }
    }

    pub(super) fn stop(self, io: &mut impl Transport) -> Result<(), Error> {
        let stopped = stop(io, &self.settings);
        self.firmware.release(io).and(stopped)
    }
}

#[cfg(test)]
mod tests {
    use super::super as hw;
    use super::super::{GP, HW_REV, IF_CONFIG, INT, INT_MASK, MEM_RDATA, MEM_WDATA};
    use super::*;

    fn alive() -> [u8; 40] {
        let mut frame = [0; 40];
        frame[0] = 36;
        frame[3] = 0x80;
        frame[4] = 1;
        frame[7] = 0x80;
        frame[8] = 221;
        frame[9] = 9;
        frame[21] = 9;
        frame[36] = 1;
        frame
    }

    #[test]
    fn only_a_valid_unsolicited_init_alive_qualifies() {
        let mut frame = alive();
        assert_eq!(alive_reply(&frame, Stage::Init), Ok(true));
        for (index, value) in [
            (0, 35),
            (1, 0x10),
            (4, 2),
            (5, 1),
            (7, 0),
            (21, 0),
            (36, 0),
            (39, 1),
        ] {
            let mut bad = frame;
            bad[index] = value;
            assert_eq!(alive_reply(&bad, Stage::Init), Err(Error::Reply));
        }
        frame[4] = 0xa1;
        assert_eq!(alive_reply(&frame, Stage::Init), Ok(false));
    }

    #[test]
    fn descriptors_and_closed_index_stay_in_the_first_batch() {
        for bad in [0, 1, 1 << 36, (1 << 36) - PAGE as u64, u64::MAX] {
            assert!(matches!(Batch::prepare(bad), Err(Error::Queue)));
        }
        let mut batch = Batch::prepare(0x1_0000_0000).unwrap();
        assert_eq!(batch.descriptors[0], 0x1000020);
        assert_eq!(batch.descriptors[7], 0x1000090);
        assert_eq!(batch.descriptors[16], batch.descriptors[0]);
        let mut device = Device::new(Case::Normal);
        device.frames[0][0] = 4;
        device.frames[0][4] = 0xa1;
        device.frames[1] = alive();
        device.closed = 0x12340001;
        assert_eq!(batch.poll(&mut device, Stage::Init), Ok(false));
        device.closed = 2;
        assert_eq!(batch.poll(&mut device, Stage::Init), Ok(true));
        assert_eq!(batch.poll(&mut device, Stage::Init), Ok(false));
        for invalid in [1, 17, 4095] {
            device.closed = invalid;
            assert_eq!(batch.poll(&mut device, Stage::Init), Err(Error::Queue));
        }
    }

    #[derive(PartialEq, Clone, Copy, Debug)]
    enum Case {
        Normal,
        Stale,
        Blocked,
        BadBase,
        MasterDenied,
        NoMessage,
        NoSignal,
        Invalid,
        Fatal,
        Stuck,
        Transmitting,
        BadScheduler,
        NoAck,
        NoCompletion,
        WrongSequence,
        CommandStuck,
        CommandBlocked,
        UnexpectedResult,
        WrongStage,
        SecondTimeout,
        Premature,
        Rejected,
        WrongQueue,
        Malformed,
        DuplicateAlive,
        ScanAbort,
        QuietWait,
        LateDma,
        ScanRfKill,
        RejectGio,
        RejectRetry,
        RejectL1,
        ScanSilent,
        FirstScanTimeout,
        DelayedStop,
        SchedulerStuck,
        RejectExtension,
        IgnoreRestore,
        NoScanClock,
        HbusLost,
        HbusTransient,
        HbusAfterHold,
        HbusLate,
        ThreeRequests,
        SecondScanDma,
        ScanDmaError,
        DmaBusLost,
        ScanFirmwareError,
        PowerAssert,
        BeforeAntenna,
        AntennaTimeout,
        ReceiverRejected,
        PowerStale,
        MissingBasic,
        RetryRejected,
        RetryStale,
        MissingRing,
        OverlapRing,
        ManagementEnable,
        ManagementIdle,
        ManagementStop,
        AuthNoBeacon,
        AuthNoTx,
        AuthNoReply,
        AuthFailed,
        AuthDenied,
        AuthEarly,
        AuthRfBlock,
        AuthWrongPeer,
        AssocDenied,
        AssocNoTx,
        AssocFailed,
        AssocMissing,
        AssocBadAid,
        AssocRfBlock,
        AssocStale,
        AssocEarly,
        WpaSuccess,
        WpaEarly,
        WpaBadMic,
        WpaRetry,
        WpaExhaust,
        WpaStale,
        WpaPreposted,
        WpaLost,
        WpaSecondFailed,
        WpaBlocked,
        WpaShutdown,
        KeyArrives,
        KeyDuringRxon,
        KeyAfterPower,
        KeySplitByAck,
        KeyTimingRejected,
        KeyRxonStale,
        KeyPowerTimeout,
        KeyShutdownTimeout,
        KeyNoTim,
        KeyBadTim,
        KeyEarly,
        KeyBeforeAssoc,
        KeyWrongAp,
        KeyBadCrc,
        KeyMissing,
        KeyNoCompletion,
        Temperature,
        ActiveUntilHalt,
        AbortAndStuck,
        NoHalt,
        NoDrain,
        NoReset,
        CoexTimeout,
        CrystalInvalid,
        NoResults,
        FullBatch,
        CalibrationBurst,
        SingleFrameIgnored,
        RejectPower,
        RestorePower,
    }

    impl Case {
        fn wpa(self) -> bool {
            use Case::*;
            matches!(
                self,
                WpaSuccess
                    | WpaEarly
                    | WpaBadMic
                    | WpaRetry
                    | WpaExhaust
                    | WpaStale
                    | WpaPreposted
                    | WpaLost
                    | WpaSecondFailed
                    | WpaBlocked
                    | WpaShutdown
            )
        }

        fn one_record(self) -> bool {
            // The EliteBook trace with 0x62 had one retained result and
            // a four-byte acknowledgement for replay command index 2.
            matches!(
                self,
                Self::Temperature
                    | Self::FirstScanTimeout
                    | Self::PowerAssert
                    | Self::BeforeAntenna
            )
        }

        fn scan_target(self, index: u8) -> (u8, u8) {
            match index - self.first_scan() {
                0 => (1, 1),
                1 if matches!(self, Self::ThreeRequests | Self::SecondScanDma) => (2, 1),
                _ => (36, 0),
            }
        }

        fn first_scan(self) -> u8 {
            if self == Self::CalibrationBurst {
                8
            } else if self.one_record() {
                6
            } else {
                7
            }
        }
    }

    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    enum StationReply {
        Accepted,
        Padded,
        Full,
        MissingStatus,
        Zero,
        Stale,
        Timeout,
        BroadcastRejected,
    }

    struct Device {
        diag: Diagnostics,
        lab: u8,
        listen: Option<hw::scan::Band>,
        target: Option<hw::scan::Target>,
        station_reply: StationReply,
        auth_staged: bool,
        auth_posts: u8,
        data_posts: u16,
        data_staged: bool,
        status: u8,
        tx: [u8; 1548],
        reply: Option<&'static [u8]>,
        clock: core::cell::Cell<u32>,
        apmg: u32,
        pci_state: u32,
        pending_stop: u8,
        bus_reads: u32,
        pending_polls: u8,
        case: Case,
        frames: [[u8; 40]; POSTED],
        closed: u32,
        regs: [u32; 2048],
        mastering: bool,
        launches: usize,
        resets: usize,
        scd: [u32; 256],
        posted: bool,
        runtime: bool,
        submitted: usize,
    }

    #[test]
    fn fault_table_requires_aligned_contained_sram_and_valid_entry() {
        let mut io = Device::new(Case::Normal);
        for address in [0, 0x7ffffc, 0x800001, 0x814000 - 37 * 4 + 4, u32::MAX] {
            assert_eq!(firmware_fault(&mut io, address), None);
            assert_eq!(io.regs[0x40c / 4], 0);
        }
        for invalid in [0, u32::MAX] {
            io.regs[MEM_WDATA as usize / 4] = invalid;
            assert_eq!(firmware_fault(&mut io, 0x800000), None);
        }
        io.regs[MEM_WDATA as usize / 4] = 1;
        assert!(firmware_fault(&mut io, 0x814000 - 37 * 4).is_some());
    }

    impl Registers for Device {
        fn read(&mut self, offset: u32) -> u32 {
            match offset {
                HW_REV => 0x74,
                INT if self.pending_polls != 0 => {
                    self.pending_polls -= 1;
                    if self.pending_polls == 0 {
                        match self.case {
                            Case::LateDma => self.regs[2] = 0xa0000001,
                            Case::ScanRfKill => self.regs[9] &= !hw::RADIO_ALLOWED,
                            Case::QuietWait => self.closed += 4,
                            _ => unreachable!(),
                        }
                    }
                    self.regs[2]
                }
                0x450 | 0x1eb0 | 0x1eb8 if self.pending_polls != 0 => {
                    panic!("diagnostic register read during scan wait: {offset:x}");
                }
                0x010 | 0x1eb8 | 0x1de4 | 0x1de8
                    if matches!(self.case, Case::ScanDmaError | Case::DmaBusLost)
                        && self.regs[2] == 0xa0000001 =>
                {
                    assert_eq!(self.regs[8], 0, "capture DMA before halt");
                    match offset {
                        0x010 => 0x80010000,
                        0x1eb8 if self.case == Case::DmaBusLost => 0xa5a5a5a2,
                        0x1eb8 => 0x80,
                        0x1de4 => 23,
                        _ => 42,
                    }
                }
                0x450 | 0x1eb0 | 0x1eb8 | RX_STATUS
                    if self.submitted >= 8
                        && matches!(
                            self.case,
                            Case::HbusLost
                                | Case::HbusAfterHold
                                | Case::HbusTransient
                                | Case::HbusLate
                        ) =>
                {
                    self.bus_reads += 1;
                    if self.case == Case::HbusLost
                        || self.case == Case::HbusTransient && self.bus_reads == 1
                        || self.case == Case::HbusAfterHold && self.regs[8] & 1 == 0
                        || self.case == Case::HbusLate && self.bus_reads >= 3
                    {
                        return 0xa5a5a5a1;
                    }
                    match offset {
                        0x450 => match self.regs[0x448 / 4] {
                            0x03002c78 => self.submitted as u32,
                            0x03003010 => self.pci_state,
                            reg => self.scd[(reg as usize & 0x3ff) / 4],
                        },
                        0x1eb0 => 0x07ff0000,
                        RX_STATUS => RX_IDLE,
                        _ => 0,
                    }
                }
                GP if self.case == Case::NoScanClock && self.submitted >= 8 => {
                    self.regs[9] | hw::GOING_TO_SLEEP
                }
                GP => self.regs[GP as usize / 4] | hw::CLOCK_READY,
                MEM_RDATA
                    if matches!(self.case, Case::ScanFirmwareError | Case::PowerAssert)
                        && self.regs[2] == 0x82000001
                        && (0x800040..=0x800098).contains(&self.regs[0x40c / 4]) =>
                {
                    assert_eq!(self.regs[8], 0, "must snapshot before reset");
                    match self.regs[0x40c / 4] {
                        0x800040 => 1,
                        0x800044 if self.case == Case::PowerAssert => 5,
                        0x800064 if self.case == Case::PowerAssert => 1181,
                        0x800098 if self.case == Case::PowerAssert => 0x04050095,
                        0x800044 => 0x1234,
                        0x800064 => 45,
                        0x800098 => 0x04070080,
                        _ => panic!("unexpected field"),
                    }
                }
                MEM_RDATA if matches!(self.regs[0x40c / 4], 0x809da0 | 0x8095a0 | 0x809580) => {
                    self.regs[0x40c / 4] += 4;
                    0
                }
                MEM_RDATA => self.regs[MEM_WDATA as usize / 4],
                0x450 => match self.regs[0x448 / 4] {
                    0x0300300c => self.apmg,
                    0x03003010 => self.pci_state,
                    0x03002c78 => self.submitted as u32,
                    0x03002c10 | 0x03002d1c if self.pending_stop != 0 => {
                        if self.case == Case::DelayedStop {
                            self.pending_stop -= 1;
                        }
                        if self.regs[0x448 / 4] == 0x03002c10 {
                            0x80
                        } else {
                            0x9f
                        }
                    }
                    0x03002c00 if self.case == Case::BadScheduler => 0xfffff000,
                    0x03002c00 if self.runtime => 0x808f80,
                    0x03002c00 => 0x809780,
                    reg => self.scd[(reg as usize & 0x3ff) / 4],
                },
                0x1eb0 if matches!(self.case, Case::CommandStuck | Case::AbortAndStuck) => 0,
                0x1eb0 if self.case == Case::ActiveUntilHalt && self.regs[8] & 1 == 0 => 0,
                0x1eb0
                    if matches!(
                        self.case,
                        Case::ManagementIdle | Case::KeyShutdownTimeout | Case::WpaShutdown
                    ) =>
                {
                    0x07f70000
                }
                0x1eb0 => 0x07ff0000,
                CONFIG if self.case == Case::SingleFrameIgnored => {
                    self.regs[CONFIG as usize / 4] & !0x8000
                }
                BASE if self.case == Case::BadBase => 0,
                RX_STATUS if self.case == Case::Stuck && self.launches != 0 => 0,
                RX_STATUS => RX_IDLE,
                0x1d00 if self.case == Case::Transmitting => 1 << 31,
                _ => self.regs[offset as usize / 4],
            }
        }
        fn write(&mut self, offset: u32, v: u32) {
            match offset {
                0x1e98 if self.case == Case::RejectRetry => (),
                0x03c if self.case == Case::RejectGio => (),
                0x448 if self.pending_polls != 0 => panic!("indirect read during scan wait"),
                INT if self.case != Case::Stale => self.regs[2] &= !v,
                INT => (),
                0x44c if self.regs[0x444 / 4] & 0xffff != 0x3004 => {
                    let reg = self.regs[0x444 / 4];
                    match reg {
                        0x03002d0c => {
                            if !(self.case == Case::ManagementStop && v & 8 == 0) {
                                self.scd[0x10c / 4] = 0x80 | (v & 31);
                            }
                        }
                        0x03002d1c => self.scd[0x11c / 4] = 0x80 | (v & 31),
                        0x03002c10 => {
                            if v == 0
                                && matches!(self.case, Case::DelayedStop | Case::SchedulerStuck)
                            {
                                self.pending_stop = 6;
                            }
                            self.scd[4] = v;
                        }
                        0x03002e44 => {
                            if !matches!(
                                (self.case, v),
                                (Case::RejectExtension, 0) | (Case::IgnoreRestore, 0xfffff)
                            ) {
                                self.scd[0x244 / 4] = v;
                            }
                        }
                        0x03003010 if self.case == Case::RejectL1 => (),
                        0x03003010 => self.pci_state = v,
                        0x0300300c => {
                            if self.case != Case::RejectPower
                                && !(self.case == Case::RestorePower && self.launches != 0)
                            {
                                self.apmg = v;
                            }
                        }
                        _ => panic!("unexpected scheduler write"),
                    }
                    if self.case == Case::CommandBlocked && self.scd[4] != 0 {
                        self.regs[9] &= !hw::RADIO_ALLOWED;
                    }
                }
                0x1d60 if v != 0 && self.case == Case::ManagementEnable => (),
                0x460 if self.data_staged => {
                    let slot = (self.auth_posts as u16 + self.data_posts) as u8;
                    assert!(self.mastering);
                    assert_eq!(self.scd[0x68 / 4], u32::from(slot));
                    assert_eq!(v, u32::from(slot.wrapping_add(1)));
                    self.scd[0x68 / 4] = v;
                    self.regs[0x460 / 4] = v;
                    self.data_staged = false;
                    self.data_posts += 1;
                    if self.status != 0 {
                        self.auth_packet(0x1c, 44);
                    }
                }
                0x460 if v == 0 => {
                    assert_eq!(self.regs[0x19d0 / 4], 0x3000);
                    assert_eq!(self.scd[0x10c / 4] & 8, 0);
                    assert!(self.mastering);
                    self.regs[0x460 / 4] = 0;
                }
                0x460 if v == 2 => {
                    assert!(self.mastering && self.auth_staged);
                    assert_eq!(self.auth_posts, 1);
                    assert_eq!(self.scd[0x68 / 4], 1);
                    self.auth_posts = 2;
                    self.auth_staged = false;
                    self.regs[0x460 / 4] = v;
                    self.scd[0x68 / 4] = 2;
                    if !matches!(
                        self.case,
                        Case::AssocNoTx | Case::AssocEarly | Case::KeyEarly | Case::KeyNoCompletion
                    ) {
                        self.auth_packet(0x1c, 44);
                    }
                    if self.case == Case::KeyBeforeAssoc {
                        self.auth_packet(0xc0, 64);
                        self.auth_packet(0xc1, 143);
                    }
                    if !matches!(self.case, Case::AssocMissing | Case::AssocStale) {
                        self.auth_packet(0xc0, 64);
                        self.auth_packet(0xc1, 45);
                    }
                    if self.case.wpa()
                        || matches!(
                            self.case,
                            Case::KeyArrives
                                | Case::KeyTimingRejected
                                | Case::KeyRxonStale
                                | Case::KeyPowerTimeout
                                | Case::KeyShutdownTimeout
                                | Case::KeyEarly
                                | Case::KeyWrongAp
                                | Case::KeyBadCrc
                                | Case::KeyNoCompletion
                        )
                    {
                        self.auth_packet(0xc0, 64);
                        self.auth_packet(0xc1, 143);
                    }
                    if matches!(self.case, Case::AssocEarly | Case::KeyEarly) {
                        self.auth_packet(0x1c, 44);
                    }
                }
                0x460 if v == 1 => {
                    assert!(self.mastering && self.auth_staged);
                    assert_eq!(self.auth_posts, 0);
                    self.auth_posts += 1;
                    self.auth_staged = false;
                    self.scd[0x68 / 4] = 1;
                    assert_eq!(self.scd[4], 0x88);
                    assert_eq!(self.scd[0x10c / 4], 0x9b);
                    assert_eq!(self.regs[0x1d60 / 4], 0x80000008);
                    self.regs[0x460 / 4] = 1;
                    let early = self.case == Case::AuthEarly;
                    if !early && self.case != Case::AuthNoTx {
                        self.auth_packet(0x1c, 44);
                    }
                    if self.case != Case::AuthNoReply {
                        self.auth_packet(0xc0, 64);
                        self.auth_packet(0xc1, 42);
                    }
                    if self.case == Case::AssocStale {
                        self.auth_packet(0xc0, 64);
                        self.auth_packet(0xc1, 45);
                    }
                    if early {
                        self.auth_packet(0x1c, 44);
                    }
                }
                0x460 if (3..=6).contains(&v) => {
                    assert!(self.mastering && self.auth_staged && self.case.wpa());
                    assert_eq!(self.submitted, 40);
                    assert_eq!(self.scd[0x68 / 4], v - 1);
                    assert_eq!(self.auth_posts, v as u8 - 1);
                    self.auth_posts += 1;
                    self.auth_staged = false;
                    self.regs[0x460 / 4] = v;
                    self.scd[0x68 / 4] = v;
                    if v == 3 && self.case == Case::WpaEarly {
                        self.auth_packet(0xc0, 64);
                        self.auth_packet(0xc1, 199);
                    }
                    if !(v == 4 && self.case == Case::WpaLost) {
                        self.auth_packet(0x1c, 44);
                    }
                    if (v == 3 && self.case != Case::WpaEarly)
                        || (v == 4 && self.case == Case::WpaRetry)
                        || (v >= 4 && self.case == Case::WpaExhaust)
                    {
                        self.auth_packet(0xc0, 64);
                        self.auth_packet(0xc1, 199);
                        if self.case == Case::WpaPreposted {
                            // Even the right slot and status cannot confirm
                            // a descriptor which is not yet published.
                            self.auth_packet(0x1c, 44);
                        }
                    }
                }
                0x460 if v != 0x400 => {
                    assert!(self.mastering && self.posted);
                    assert_eq!(v, 0x401 + self.submitted as u32);
                    assert_eq!(self.regs[0x19e0 / 4], 0x2000);
                    assert_eq!(self.regs[0x1de0 / 4], 0x80000008);
                    assert_eq!(self.scd[4], if self.auth_posts == 2 { 0x88 } else { 0x80 });
                    assert_eq!(self.scd[0x11c / 4], 0x9f);
                    let index = self.submitted;
                    self.submitted += 1;
                    self.posted = false;
                    if index < 2 {
                        if index == 0 && self.case == Case::CoexTimeout {
                            return;
                        }
                        let id = if index == 0 { 0x5a } else { 0xb0 };
                        let reply = &mut self.frames[self.closed as usize];
                        reply[..8].copy_from_slice(&[8, 0, 0, 0, id, 0, index as u8, 4]);
                        if index == 1 && self.case == Case::CrystalInvalid {
                            reply[8] = 7;
                        }
                        self.closed += 1;
                        if index == 0 && self.case.one_record() {
                            self.frames[2][..8].copy_from_slice(&[8, 0, 0, 0, 0x62, 0, 0, 128]);
                            self.closed += 1;
                        }
                    } else if self.listen.is_some() && index >= 4 {
                        let broadcast = if self.listen == Some(hw::scan::Band::Ghz2) {
                            33
                        } else {
                            11
                        };
                        let id = match index {
                            37 => 0x14,
                            38 => 0x10,
                            39 => 0x95,
                            i if i >= broadcast + 2 && self.target.is_some() => 0x4e,
                            i if i >= broadcast && self.target.is_some() => 0x18,
                            4 => 0x98,
                            i if i % 2 == 1 => 0x10,
                            _ => 0x95,
                        };
                        if index == 38
                            && matches!(self.case, Case::KeyDuringRxon | Case::KeySplitByAck)
                        {
                            self.auth_packet(0xc0, 64);
                            if self.case == Case::KeyDuringRxon {
                                self.auth_packet(0xc1, 143);
                            }
                        }
                        let reply = &mut self.frames[self.closed as usize % POSTED];
                        reply[..8].copy_from_slice(&[4, 0, 0, 0, id, 0, index as u8, 4]);
                        match (index, self.case) {
                            (37, Case::KeyTimingRejected) => reply[5] = 0x40,
                            (38, Case::KeyRxonStale) => reply[6] -= 1,
                            (39, Case::KeyPowerTimeout) => return,
                            _ => {}
                        }
                        if id == 0x18 {
                            reply[0] = 5;
                            reply[8] = 1;
                            use StationReply::*;
                            if index == broadcast {
                                if self.station_reply == BroadcastRejected {
                                    reply[8] = 2;
                                }
                            } else {
                                match self.station_reply {
                                    Timeout => return,
                                    Stale => reply[6] -= 1,
                                    MissingStatus => reply[0] = 4,
                                    Padded => {
                                        reply[0] = 8;
                                        reply[9..12].fill(0);
                                    }
                                    Zero => reply[8] = 0,
                                    Full => reply[8] = 2,
                                    Accepted => {}
                                    BroadcastRejected => unreachable!(),
                                }
                            }
                        }
                        if id == 0x4e && index == broadcast + 2 && self.case == Case::RetryRejected
                        {
                            reply[5] = 0x40;
                        }
                        if id == 0x4e && index == broadcast + 3 && self.case == Case::RetryStale {
                            reply[6] -= 1;
                        }
                        if index == 8 && self.case == Case::PowerStale {
                            reply[6] -= 2;
                        }
                        self.closed = (self.closed + 1) % 32;
                        if index == 38 && self.case == Case::KeySplitByAck {
                            self.auth_packet(0xc1, 143);
                        }
                        if index == 39 && self.case == Case::KeyAfterPower {
                            self.auth_packet(0xc0, 64);
                            self.auth_packet(0xc1, 143);
                        }
                        if index == 36
                            && self.case != Case::AuthNoBeacon
                            && self.target.as_ref().is_some_and(|t| {
                                t.authentication != hw::scan::Authentication::Disabled
                            })
                        {
                            self.auth_packet(0xc0, 64);
                            self.auth_packet(
                                0xc1,
                                if self.case == Case::KeyNoTim { 86 } else { 92 },
                            );
                        }
                        if self.target.is_some() && index == 6 {
                            // The first tuned channel sees one complete beacon. Later
                            // channels are quiet and the setup has to retune.
                            for (len, id) in [(64, 0xc0), (86, 0xc1)] {
                                let slot = &mut self.frames[self.closed as usize % POSTED];
                                *slot = [0; 40];
                                slot[..8].copy_from_slice(&[len, 0, 0, 0, id, 0, 0, 128]);
                                self.closed = (self.closed + 1) % 32;
                            }
                        }
                    } else if self.runtime && index >= usize::from(self.case.first_scan()) {
                        if matches!(self.case, Case::ScanDmaError | Case::DmaBusLost) {
                            self.regs[2] = 0xa0000001;
                            return;
                        }
                        if self.case == Case::ScanFirmwareError {
                            self.regs[2] = 0x82000001;
                            return;
                        }
                        if matches!(
                            self.case,
                            Case::HbusLost | Case::HbusAfterHold | Case::HbusLate
                        ) {
                            return;
                        }
                        if self.case == Case::FirstScanTimeout || self.case == Case::NoScanClock {
                            return;
                        }
                        if self.case == Case::ScanSilent && index == 8 {
                            return;
                        }
                        if self.case == Case::SecondScanDma && index == 8 {
                            self.regs[2] = 0xa0000001;
                            return;
                        }
                        let (channel, band) = self.case.scan_target(index as u8);
                        let i = self.closed as usize;
                        for j in i..i + 4 {
                            self.frames[j % POSTED] = [0; 40];
                        }
                        self.frames[i % POSTED][..12].copy_from_slice(&[
                            8,
                            0,
                            0,
                            0,
                            0x80,
                            0,
                            index as u8,
                            4,
                            1,
                            0,
                            0,
                            0,
                        ]);
                        self.frames[(i + 1) % POSTED][..8]
                            .copy_from_slice(&[24, 0, 0, 0, 0x82, 0, 0, 128]);
                        self.frames[(i + 1) % POSTED][20..25]
                            .copy_from_slice(&[channel, band, 0, 0, 1]);
                        self.frames[(i + 2) % POSTED][..10]
                            .copy_from_slice(&[20, 0, 0, 0, 0x83, 0, 0, 128, channel, band]);
                        let status = if matches!(self.case, Case::ScanAbort | Case::AbortAndStuck) {
                            2
                        } else {
                            1
                        };
                        self.frames[(i + 3) % POSTED][..12].copy_from_slice(&[
                            16, 0, 0, 0, 0x84, 0, 0, 128, 1, status, 0, channel,
                        ]);
                        if matches!(
                            self.case,
                            Case::QuietWait | Case::LateDma | Case::ScanRfKill
                        ) {
                            self.pending_polls = 50;
                        } else {
                            self.closed += 4;
                        }
                    } else if self.runtime && index >= usize::from(self.case.first_scan() - 3) {
                        let id =
                            [0x98, 0x10, 0x95][index + 3 - usize::from(self.case.first_scan())];
                        let reply = &mut self.frames[self.closed as usize];
                        reply[..8].copy_from_slice(&[4, 0, 0, 0, id, 0, index as u8, 4]);
                        match (self.case, id) {
                            (Case::AntennaTimeout, 0x98) => return,
                            (Case::ReceiverRejected, 0x10) => {
                                reply[0] = 8;
                                reply[8] = 1;
                            }
                            (Case::PowerAssert, 0x95) => {
                                self.regs[2] = 0x82000001;
                                return;
                            }
                            (Case::PowerStale, 0x95) => reply[6] -= 1,
                            _ => (),
                        }
                        self.closed += 1;
                    } else if self.runtime {
                        if self.case == Case::NoAck
                            || (index == 3 && self.case == Case::SecondTimeout)
                        {
                            return;
                        }
                        let reply = &mut self.frames[self.closed as usize];
                        reply[..8].copy_from_slice(&[
                            if index == 2 && !self.case.one_record() {
                                8
                            } else {
                                4
                            },
                            0,
                            0,
                            0,
                            0xb0,
                            0,
                            index as u8,
                            4,
                        ]);
                        self.closed += 1;
                        match self.case {
                            Case::WrongSequence if index == 3 => reply[6] = 2,
                            Case::WrongQueue => reply[7] = 3,
                            Case::Malformed => reply[0] = 6,
                            Case::Rejected => reply[8] = 7,
                            Case::DuplicateAlive => reply[4] = 1,
                            Case::Premature => {
                                self.frames[4][..8].copy_from_slice(&[4, 0, 0, 0, 0xb0, 0, 3, 4]);
                                self.closed += 1;
                            }
                            Case::BeforeAntenna if index == 2 => {
                                self.frames[self.closed as usize][..8]
                                    .copy_from_slice(&[4, 0, 0, 0, 0x98, 0, 3, 4]);
                                self.closed += 1;
                            }
                            Case::Temperature if index == 2 => {
                                self.frames[self.closed as usize][..8]
                                    .copy_from_slice(&[8, 0, 0, 0, 0x62, 0, 0, 128]);
                                self.closed += 1;
                            }
                            _ => (),
                        }
                    } else if self.case != Case::NoAck {
                        self.frames[3][..8].copy_from_slice(&[4, 0, 0, 0, 0x65, 0, 2, 4]);
                        if self.case == Case::WrongSequence {
                            self.frames[3][6] = 0;
                        }
                        self.closed = 4;
                        if self.case == Case::NoResults {
                            return;
                        }
                        if self.case == Case::FullBatch {
                            for frame in &mut self.frames[4..] {
                                frame[..8].copy_from_slice(&[4, 0, 0, 0, 0x62, 0, 0, 128]);
                            }
                            self.closed = 16;
                            return;
                        }
                        self.frames[4][..16].copy_from_slice(&[
                            12, 0, 0, 0, 0x66, 0, 0, 128, 9, 0, 1, 1, 1, 2, 3, 4,
                        ]);
                        self.closed = 5;
                        // Model three results in one burst. This mock holds only
                        // the first 40 bytes of each DMA page. With packing, only
                        // the first result is visible through that prefix.
                        if self.case == Case::CalibrationBurst && self.read(CONFIG) & 0x8000 != 0 {
                            for (op, value) in [(11, 0x55), (16, 0xaa)] {
                                self.frames[self.closed as usize][..16].copy_from_slice(&[
                                    12, 0, 0, 0, 0x66, 0, 0, 128, op, 0, 1, 1, value, 2, 3, 4,
                                ]);
                                self.closed += 1;
                            }
                        }
                        if self.case != Case::NoCompletion {
                            self.frames[self.closed as usize][..8]
                                .copy_from_slice(&[4, 0, 0, 0, 0x67, 0, 0, 128]);
                            self.closed += 1;
                        }
                    }
                }
                RESET if v == 0 => {
                    if self.lab != 0 {
                        assert_eq!(
                            self.regs[0] & 0xff0f,
                            if self.lab >= 2 { 0xd304 } else { 0x2c03 }
                        );
                        assert_eq!(
                            self.apmg,
                            if self.lab >= 3 {
                                0x00400081
                            } else {
                                0x02000081
                            }
                        );
                    }
                    self.launches += 1;
                    self.regs[8] = 0;
                    if self.case != Case::NoSignal {
                        self.regs[2] |= ALIVE;
                    }
                    if self.case == Case::Fatal {
                        self.regs[2] |= 1 << 25;
                    }
                    if self.mastering && self.case != Case::NoMessage {
                        let mut frame = alive();
                        if self.runtime && self.case != Case::WrongStage {
                            assert_eq!(self.regs[MEM_WDATA as usize / 4], 0x02020202);
                            frame[21] = 0;
                            if matches!(self.case, Case::ScanFirmwareError | Case::PowerAssert) {
                                frame[28..32].copy_from_slice(&0x800040u32.to_le_bytes());
                            }
                        }
                        if self.case == Case::Invalid {
                            frame[36] = 0;
                        }
                        self.frames[0] = frame;
                        self.closed = 1;
                        if self.case == Case::UnexpectedResult {
                            self.closed = 2;
                        }
                    }
                }
                RESET if v == hw::NEVO_RESET && self.case == Case::NoHalt => (),
                RESET if v == hw::SOFTWARE_RESET => {
                    assert!(!self.mastering);
                    self.resets += 1;
                    self.regs[8] = if self.case == Case::NoReset { 0 } else { 0x101 };
                }
                RESET if v & STOP_MASTER != 0 && self.case == Case::NoDrain => (),
                RESET if v & STOP_MASTER != 0 => self.regs[8] = MASTER_DISABLED,
                _ => self.regs[offset as usize / 4] = v,
            }
        }
        fn delay_us(&self, us: u32) {
            self.clock.set(self.clock.get().wrapping_add(us));
        }
    }
    impl Device {
        fn auth_packet(&mut self, id: u8, len: u8) {
            let frame = &mut self.frames[self.closed as usize % POSTED];
            *frame = [0; 40];
            frame[..8].copy_from_slice(&[len, 0, 0, 0, id, 0, 0, if id == 0x1c { 0 } else { 128 }]);
            self.closed = (self.closed + 1) % 32;
        }

        fn new(case: Case) -> Self {
            Self {
                diag: Diagnostics::default(),
                lab: 0,
                listen: None,
                target: None,
                station_reply: StationReply::Accepted,
                auth_staged: false,
                auth_posts: 0,
                data_posts: 0,
                data_staged: false,
                status: 1,
                tx: [0; 1548],
                reply: None,
                clock: core::cell::Cell::new(u32::MAX - 80_000),
                apmg: 0x02000081,
                pci_state: 0x200,
                pending_stop: 0,
                bus_reads: 0,
                pending_polls: 0,
                case,
                frames: [[0; 40]; POSTED],
                closed: 0,
                regs: [0; 2048],
                mastering: false,
                launches: 0,
                resets: 0,
                scd: [0; 256],
                posted: false,
                runtime: false,
                submitted: 0,
            }
        }
    }
    impl Transport for Device {
        fn profile(&self) -> hw::lab::Profile {
            if self.lab == 0 {
                Default::default()
            } else {
                hw::lab::Profile::from_test(self.lab, 0x771c).unwrap()
            }
        }
        fn setup_only(&self) -> bool {
            self.lab != 0
        }
        fn target(&mut self) -> Option<&mut hw::scan::Target> {
            self.target.as_mut()
        }
        fn listen_band(&self) -> Option<hw::scan::Band> {
            self.listen
        }
        fn micros(&self) -> u32 {
            if self.listen.is_some() {
                return self.clock.get();
            }
            self.bus_reads * 10
        }
        fn diagnostics(&mut self) -> &mut Diagnostics {
            &mut self.diag
        }
        fn bus_address(&self) -> u64 {
            0x100000
        }
        fn post(&mut self, d: &[u32; 32]) {
            assert!(!self.mastering);
            assert_eq!(d[0], 0x1020);
        }
        fn closed(&mut self) -> u32 {
            self.closed
        }
        fn prefix(&mut self, i: usize) -> [u8; 40] {
            self.frames[i]
        }

        fn master(&mut self, enable: bool) -> bool {
            if enable {
                if self.regs[0x100 / 4] & 0x20800000 == 0x20800000 {
                    assert!(self.runtime);
                    assert_eq!(self.pci_state, 0xa00, "L1 disabled before runtime DMA");
                    assert_ne!(self.regs[0] & (1 << 19), 0);
                    assert_eq!(self.regs[0x3c / 4] & 2, 2);
                }
                assert_eq!(self.read(BASE), 0x1000);
                assert_eq!(self.read(STATUS), 0x10010);
                assert_eq!(self.read(KEEP_WARM), 0x10100);
                assert_eq!(self.read(TAIL), POSTED as u32);
                assert_eq!(self.read(CONFIG), 0x80509104);
                assert_eq!(self.read(INT_MASK), 0);
                if self.case == Case::MasterDenied {
                    return false;
                }
            }
            self.mastering = enable;
            true
        }
    }

    impl hw::calibration::Transport for Device {
        fn copy_packet(&mut self, slot: usize, out: &mut [u8; 4096]) {
            out.fill(0);
            out[..40].copy_from_slice(&self.frames[slot]);
            if self.target.is_some() {
                let ghz2 = self.listen == Some(hw::scan::Band::Ghz2);
                let channel = if ghz2 { 1 } else { 36 };
                match out[4] {
                    0xc0 => {
                        out[24] = u8::from(ghz2);
                        out[26] = channel;
                    }
                    0x1c if self.data_posts != 0 => {
                        out[6] = (u16::from(self.auth_posts) + self.data_posts - 1) as u8;
                        out[8] = 1;
                        out[37..40].copy_from_slice(&[8, 8, 0x41]);
                        out[40] = self.status;
                    }
                    0x1c if self.auth_posts > 2 => {
                        let slot = self.auth_posts - 1;
                        out[6] = if slot == 3 && self.case == Case::WpaStale {
                            2
                        } else {
                            slot
                        };
                        out[8] = 1;
                        out[37..40].copy_from_slice(&[8, 8, 1]);
                        out[40] = match (slot, self.case) {
                            (2, Case::WpaSecondFailed)
                            | (3, Case::WpaRetry)
                            | (3.., Case::WpaExhaust) => 0x83,
                            _ => 1,
                        };
                        out[44] = slot + 1;
                    }
                    0x1c if self.auth_posts == 2 => {
                        out[6] = 1;
                        out[8] = 1;
                        out[40] = if self.case == Case::AssocFailed {
                            0x83
                        } else {
                            1
                        };
                        out[44] = 2;
                    }
                    0xc1 if self.reply.is_some() => {
                        let frame = self.reply.take().unwrap();
                        let len = frame.len();
                        out[8..10].copy_from_slice(&(len as u16).to_le_bytes());
                        out[12..12 + len].copy_from_slice(frame);
                        out[12 + len] = 3;
                    }
                    0xc1 if out[0] == 88 => {
                        // Independent AES-CCM vector for the scripted M3 GTK, PN 1.
                        out[8] = 76;
                        out[12..88].copy_from_slice(&[
                            8, 66, 0, 0, 255, 255, 255, 255, 255, 255, 2, 0, 0, 0, 0, 0, 2, 0, 0,
                            0, 0, 3, 0, 0, 1, 0, 0, 96, 0, 0, 0, 0, 199, 217, 182, 45, 164, 95,
                            203, 88, 215, 224, 240, 197, 169, 29, 13, 213, 113, 187, 75, 204, 102,
                            171, 195, 32, 90, 135, 98, 192, 156, 252, 250, 141, 171, 76, 132, 234,
                            79, 33, 156, 172, 25, 212, 180, 129,
                        ]);
                        out[88] = 3;
                    }
                    0xc1 if out[0] == 199 => {
                        out[8] = 187;
                        out[12..14].copy_from_slice(&[8, 2]);
                        out[16..22].copy_from_slice(&[2, 1, 2, 3, 4, 5]);
                        out[22] = 2;
                        out[28] = 2;
                        out[36..44].copy_from_slice(&[170, 170, 3, 0, 0, 0, 136, 142]);
                        out[44..199].copy_from_slice(&THIRD);
                        if self.case == Case::WpaBadMic {
                            out[44 + 81] ^= 1;
                        }
                        out[199] = 3;
                    }
                    0xc1 if out[0] == 143 => {
                        out[8] = 131;
                        out[12..14].copy_from_slice(&[8, 2]);
                        out[16..22].copy_from_slice(&[2, 1, 2, 3, 4, 5]);
                        out[22] = if self.case == Case::KeyWrongAp { 4 } else { 2 };
                        out[28] = 2;
                        out[36..44].copy_from_slice(&[170, 170, 3, 0, 0, 0, 136, 142]);
                        out[44..53].copy_from_slice(&[2, 3, 0, 95, 2, 0, 138, 0, 16]);
                        out[61..93].fill(51);
                        out[143] = if self.case == Case::KeyBadCrc { 2 } else { 3 };
                    }
                    0xc1 if out[0] == 45 => {
                        out[8] = 33;
                        out[12] = 0x10;
                        out[16..22].copy_from_slice(&[2, 1, 2, 3, 4, 5]);
                        out[22] = 2;
                        out[28] = 2;
                        out[36] = 17;
                        out[38] = if self.case == Case::AssocDenied {
                            17
                        } else {
                            0
                        };
                        out[40] = if self.case == Case::AssocBadAid { 0 } else { 7 };
                        out[41..46].copy_from_slice(&[192, 1, 1, 130, 3]);
                    }
                    0x1c => {
                        out[8] = 1;
                        out[38] = 0xb0;
                        out[40] = if self.case == Case::AuthFailed {
                            0x83
                        } else {
                            1
                        };
                        out[44] = 1;
                    }
                    0xc1 if out[0] == 42 => {
                        out[8] = 30;
                        out[12] = 0xb0;
                        out[16..22].copy_from_slice(&[2, 1, 2, 3, 4, 5]);
                        out[22] = if self.case == Case::AuthWrongPeer {
                            4
                        } else {
                            2
                        };
                        out[28] = 2;
                        out[38] = 2;
                        out[40] = if self.case == Case::AuthDenied { 13 } else { 0 };
                        out[42] = 3;
                    }
                    0xc1 => {
                        out[8] = 74;
                        out[12] = 128;
                        out[16..22].fill(255);
                        out[22] = 2;
                        out[28] = 2;
                        out[44] = 100;
                        out[46] = 17;
                        out[48..59]
                            .copy_from_slice(&[0, 4, 84, 101, 115, 116, 3, 1, channel, 48, 20]);
                        out[59..79].copy_from_slice(&[
                            1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0,
                        ]);
                        let basic = if self.case == Case::MissingBasic {
                            12
                        } else if ghz2 {
                            0x82
                        } else {
                            0x8c
                        };
                        out[79..86].copy_from_slice(&[1, 2, 18, 24, 50, 1, basic]);
                        if out[0] == 92 {
                            out[8] = 80;
                            out[36..44].copy_from_slice(&0x1000193e8u64.to_le_bytes());
                            let count = if self.case == Case::KeyBadTim { 2 } else { 1 };
                            out[86..92].copy_from_slice(&[5, 4, count, 2, 0, 0]);
                            out[92] = 3;
                        } else {
                            out[86] = 3;
                        }
                    }
                    _ => {}
                }
            }
        }
        fn stage_management(&mut self, slot: u8, tfd: [u8; 128], cmd: &[u8]) -> Result<(), Error> {
            assert!(self.mastering && !self.auth_staged && !self.data_staged);
            if cmd[60..62] == [8, 0x41] {
                assert_eq!(slot, (u16::from(self.auth_posts) + self.data_posts) as u8);
                assert_eq!(cmd[..4], [0x1c, 0, slot, 0]);
                assert_eq!(cmd[4..6], ((cmd.len() - 60) as u16).to_le_bytes());
                assert_eq!(cmd[8..12], [0x18, 0x20, 0, 0]);
                assert_eq!(cmd[48..60], [12, 136, 48, 0, 0, 1, 1, 8, 0, 0, 0, 0]);
                assert_eq!(cmd[84..86], (self.data_posts + 1).to_le_bytes());
                assert_eq!(tfd[3], 3);
                let mut address = 0x308800u32;
                for (field, size) in tfd[4..22].chunks_exact(6).zip([20, 64, cmd.len() - 84]) {
                    assert_eq!(field[..4], address.to_le_bytes());
                    assert_eq!(field[4..], ((size as u16) << 4).to_le_bytes());
                    address += size as u32;
                }
                self.tx[..cmd.len() - 60].copy_from_slice(&cmd[60..]);
                self.data_staged = true;
                return Ok(());
            }
            if slot >= 2 {
                assert!(self.case.wpa() && slot <= 5);
                assert_eq!(slot, self.auth_posts);
                assert_eq!(self.submitted, 40);
                let payload: &[u8] = if slot == 2 { &SECOND } else { &FOURTH };
                assert_eq!(cmd[..4], [0x1c, 0, slot, 0]);
                assert_eq!(cmd[4..6], [(32 + payload.len()) as u8, 0]);
                assert_eq!(cmd[8..12], [0x18, 0x20, 0, 0]);
                assert_eq!(cmd[16..44], [0; 28]);
                assert_eq!(cmd[48..60], [12, 128 + slot, 48, 0, 0, 1, 1, 8, 0, 0, 0, 0]);
                assert_eq!(cmd[60..64], [8, 1, 0, 0]);
                assert_eq!(cmd[64..70], [2, 0, 0, 0, 0, 0]);
                assert_eq!(cmd[70..76], [2, 1, 2, 3, 4, 5]);
                assert_eq!(cmd[76..82], cmd[64..70]);
                assert_eq!(cmd[84..92], [170, 170, 3, 0, 0, 0, 136, 142]);
                assert_eq!(&cmd[92..], payload);
                assert_eq!(tfd[3], 3);
                let mut offset = 0;
                for (field, n) in tfd[4..22].chunks_exact(6).zip([20, 64, 8 + payload.len()]) {
                    assert_eq!(
                        &field[..4],
                        &(0x308000 + u32::from(slot) * 256 + offset).to_le_bytes()
                    );
                    assert_eq!(&field[4..], &((n as u16) << 4).to_le_bytes());
                    offset += n as u32;
                }
                assert_eq!(offset as usize, cmd.len());
                self.auth_staged = true;
                if self.case == Case::WpaBlocked {
                    self.regs[9] &= !hw::RADIO_ALLOWED;
                }
                return Ok(());
            }
            if slot == 1 {
                assert_eq!(self.regs[0x460 / 4], 1);
                assert_eq!(
                    &tfd[..22],
                    &[
                        0, 0, 0, 3, 0, 129, 48, 0, 64, 1, 20, 129, 48, 0, 0, 4, 84, 129, 48, 0, 80,
                        2
                    ]
                );
                assert!(tfd[22..].iter().all(|b| *b == 0));
                assert_eq!(&cmd[..6], &[28, 0, 1, 0, 61, 0]);
                assert_eq!(&cmd[48..58], &[12, 129, 48, 0, 0, 1, 1, 8, 3, 0]);
                assert_eq!(&cmd[60..64], &[0; 4]);
                assert_eq!(
                    &cmd[64..82],
                    &[2, 0, 0, 0, 0, 0, 2, 1, 2, 3, 4, 5, 2, 0, 0, 0, 0, 0]
                );
                assert_eq!(
                    &cmd[84..],
                    &[
                        17, 0, 1, 0, 0, 4, 84, 101, 115, 116, 1, 3, 2, 18, 24, 48, 20, 1, 0, 0, 15,
                        172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0
                    ]
                );
                self.auth_staged = true;
                if self.case == Case::AssocRfBlock {
                    self.regs[9] &= !hw::RADIO_ALLOWED;
                }
                return Ok(());
            }
            assert_eq!(slot, 0);
            assert_eq!(self.regs[0x460 / 4], 0);
            assert_eq!(
                &tfd[..22],
                &[
                    0, 0, 0, 3, 0, 128, 48, 0, 64, 1, 20, 128, 48, 0, 0, 4, 84, 128, 48, 0, 96, 0
                ]
            );
            assert!(tfd[22..].iter().all(|b| *b == 0));
            let mut expected = [0; 90];
            expected[0] = 0x1c;
            expected[4] = 30;
            expected[8..10].copy_from_slice(&[8, 32]);
            expected[16..18].copy_from_slice(&[10, 66]);
            expected[44..48].fill(255);
            expected[48..57].copy_from_slice(&[12, 128, 48, 0, 0, 1, 1, 8, 2]);
            expected[60] = 0xb0;
            expected[64] = 2;
            expected[70..76].copy_from_slice(&[2, 1, 2, 3, 4, 5]);
            expected[76] = 2;
            expected[86] = 1;
            assert_eq!(*cmd, expected);
            self.auth_staged = true;
            if self.case == Case::AuthRfBlock {
                self.regs[9] &= !hw::RADIO_ALLOWED;
            }
            Ok(())
        }

        fn management_base(&self) -> u64 {
            match self.case {
                Case::MissingRing => 0,
                Case::OverlapRing => 0x208000,
                _ => 0x300000,
            }
        }
        fn command_base(&self) -> u64 {
            0x200000
        }
        fn post_command(&mut self, index: u8, descriptor: [u8; 128], header: [u8; 4], data: &[u8]) {
            assert!(self.mastering);
            assert!(!self.posted);
            assert_eq!(self.scd[4], if self.auth_posts == 2 { 0x88 } else { 0x80 });
            assert_eq!(self.regs[0x1de0 / 4], 0x80000008);
            assert_eq!(index as usize, self.submitted);
            let split = header[0] == 0x80;
            let first = if split { 20 } else { 4 + data.len() };
            assert_eq!(
                descriptor[..8],
                [0, 0, 0, if split { 2 } else { 1 }, 0, 128, 32, 0]
            );
            assert_eq!(
                u16::from_le_bytes([descriptor[8], descriptor[9]]) as usize,
                first << 4
            );
            if split {
                assert_eq!(&descriptor[10..14], &0x208014u32.to_le_bytes());
                assert_eq!(
                    u16::from_le_bytes([descriptor[14], descriptor[15]]) as usize,
                    (4 + data.len() - first) << 4
                );
                assert!(descriptor[16..].iter().all(|v| *v == 0));
            }
            if index == 0 {
                assert_eq!(header, [0x5a, 0, 0, 4], "disable WiMAX coexistence first");
                assert_eq!(data, [0; 68]);
            } else if index == 1 {
                assert_eq!(header, [0xb0, 0, 1, 4]);
                assert_eq!(data, [15, 0, 1, 1, 0x21, 0x37, 0, 0]);
            } else if let Some(band) = self.listen
                && index >= 4
            {
                let retune = if band == hw::scan::Band::Ghz2 { 31 } else { 9 };
                if index >= retune {
                    assert!(self.target.is_some());
                    assert_eq!(
                        header,
                        [
                            match index - retune {
                                0 => 0x10,
                                1 => 0x95,
                                2 | 3 => 0x18,
                                4 | 5 => 0x4e,
                                6 => 0x14,
                                7 => 0x10,
                                8 => 0x95,
                                _ => unreachable!(),
                            },
                            0,
                            index,
                            4
                        ]
                    );
                    match index - retune {
                        0 => {
                            assert_eq!(&data[8..14], &[2, 0, 0, 0, 0, 0]);
                            assert_eq!(&data[30..32], &[0; 2]);
                            assert_eq!(data[36] & 32, 0);
                            assert_eq!(data[40], if band == hw::scan::Band::Ghz2 { 1 } else { 36 });
                        }
                        1 if self.target.as_ref().unwrap().authentication
                            != hw::scan::Authentication::Disabled =>
                        {
                            assert_eq!(data, [2, 64, 2, 0])
                        }
                        1 => assert_eq!(data, [32, 64, 127, 0]),
                        6 => {
                            assert_eq!(self.auth_posts, 2);
                            assert_eq!(data.len(), 20);
                            assert_eq!(data[..8], 0x1000193e8u64.to_le_bytes());
                            assert_eq!(data[8..12], [100, 0, 0, 0]);
                            assert_eq!(data[12..16], 97304u32.to_le_bytes());
                            assert_eq!(data[16..], [1, 0, 2, 0]);
                        }
                        7 => {
                            assert_eq!(data.len(), 50);
                            assert_eq!(data[..6], [2, 1, 2, 3, 4, 5]);
                            assert_eq!(data[8..14], [2, 0, 0, 0, 0, 0]);
                            assert_eq!(data[28..32], [0x15, 1, 7, 0]);
                            assert_eq!(data[36..41], [0x3c, 0, 0, 0, 1]);
                        }
                        8 => assert_eq!(data, [2, 64, 2, 0]),
                        4 | 5 => {
                            assert_eq!(data.len(), 88);
                            if self.case.wpa() {
                                assert!(
                                    data[20..84]
                                        .chunks_exact(4)
                                        .all(|rate| rate == [10, 66, 0, 0])
                                );
                            }
                            assert_eq!(data[0], if index == retune + 4 { 15 } else { 0 });
                            assert_eq!(
                                data[20..24],
                                if band == hw::scan::Band::Ghz2 {
                                    [10, 66, 0, 0]
                                } else {
                                    [13, 64, 0, 0]
                                }
                            );
                        }
                        _ => {
                            let mut expected = [0; 92];
                            if index == retune + 2 {
                                expected[4..10].fill(255);
                                expected[12] = 15;
                            } else {
                                expected[4] = 2;
                            }
                            assert_eq!(data, expected);
                        }
                    }
                } else if index == 4 {
                    assert_eq!(header, [0x98, 0, 4, 4]);
                    assert_eq!(data, [7, 0, 0, 0]);
                } else if index % 2 == 1 {
                    assert_eq!(header, [0x10, 0, index, 4]);
                    let n = (index - 5) / 2;
                    let channel = if band == hw::scan::Band::Ghz2 {
                        1 + n
                    } else {
                        36 + n * 4
                    };
                    assert_eq!(data[36..42], [0x44, 0, 0, 0, channel, 0]);
                    assert_eq!(data[32] & 1, u8::from(band == hw::scan::Band::Ghz2));
                } else {
                    assert_eq!(header, [0x95, 0, index, 4]);
                    assert_eq!(data, [32, 64, 127, 0]);
                }
            } else if self.runtime && index >= self.case.first_scan() {
                assert_eq!(self.regs[0x1e98 / 4] & 2, 2);
                assert_eq!(self.regs[0x100 / 4] & 0x20800000, 0x20800000);
                assert_eq!(self.regs[0x240 / 4] >> 16, 0xffff);
                assert_eq!(self.pci_state, 0xa00);
                assert_eq!(self.scd[0x244 / 4], 0);
                assert_eq!(header, [0x80, 0, index, 4]);
                assert_eq!(data.len(), 776);
                assert_eq!(data[768], self.case.scan_target(index).0);
            } else if self.runtime && index >= self.case.first_scan() - 3 {
                let setup = usize::from(index + 3 - self.case.first_scan());
                let id = [0x98, 0x10, 0x95][setup];
                assert_eq!(
                    header,
                    [id, 0, index, 4],
                    "configure unassociated receiver before scan"
                );
                match id {
                    0x98 => assert_eq!(data, [7, 0, 0, 0]),
                    0x10 => {
                        assert_eq!(data.len(), 50);
                        assert_eq!(data[..6], [2, 1, 2, 3, 4, 5]);
                        assert_eq!(data[8..14], [0; 6]);
                        assert_eq!(data[16..22], data[..6]);
                        assert_eq!(data[24], 3);
                        assert_eq!(data[26..30], [14, 60, 255, 15]);
                        assert_eq!(data[30..32], [0, 0]);
                        assert_eq!(data[36..42], [4, 0, 0, 0, 1, 0]);
                    }
                    0x95 => assert_eq!(data, [32, 64, 127, 0], "16 dBm in half-dBm units"),
                    _ => unreachable!(),
                }
            } else if self.runtime {
                assert_eq!(header, [0xb0, 0, index, 4]);
                match index - 2 {
                    0 => assert_eq!(data, [9, 0, 1, 1, 1, 2, 3, 4]),
                    1 if self.case == Case::CalibrationBurst => {
                        assert_eq!(data, [11, 0, 1, 1, 0x55, 2, 3, 4])
                    }
                    2 if self.case == Case::CalibrationBurst => {
                        assert_eq!(data, [16, 0, 1, 1, 0xaa, 2, 3, 4])
                    }
                    1 => assert_eq!(data, [16, 0, 1, 1, 5, 6, 7, 8, 9, 10, 11, 12]),
                    _ => panic!("unexpected command"),
                }
            } else {
                assert_eq!(header, [0x65, 0, 2, 4]);
                assert_eq!(data.len(), 92);
                for field in data[..12].chunks_exact(4) {
                    assert_eq!(
                        field,
                        if self.lab == 4 {
                            [255; 4]
                        } else {
                            [0x5f, 0, 0, 0]
                        }
                    );
                }
            }
            self.posted = true;
        }
    }

    #[test]
    fn streaming_wraps_without_reposting_any_unread_page() {
        let mut batch = Batch::prepare(0x100000).unwrap();
        let mut device = Device::new(Case::Normal);
        let mut packet = [0; 4096];
        for i in 0..96 {
            let slot = i % 16;
            device.frames[slot][0] = 4;
            device.frames[slot][4] = i as u8;
            device.closed = ((i + 1) % 32) as u32;
            assert_eq!(batch.receive_packet(&mut device, &mut packet), Ok(Some(4)));
            assert_eq!(packet[4], i as u8);
            assert!(batch.published - batch.consumed < 16);
            assert_eq!(batch.published, (i & !7) + 16);
        }
        device.closed = 9;
        assert_eq!(
            batch.receive_packet(&mut device, &mut packet),
            Err(Error::Queue)
        );
        assert_eq!(batch.published, 104);
        device.closed = 0;
        assert_eq!(batch.receive_packet(&mut device, &mut packet), Ok(None));
        assert_eq!(device.read(TAIL), 16);
        device.closed = 31;
        assert_eq!(
            batch.receive_packet(&mut device, &mut packet),
            Err(Error::Queue)
        );
        device.closed = 1;
        device.frames[0][..2].copy_from_slice(&4093u16.to_le_bytes());
        assert_eq!(
            batch.receive_packet(&mut device, &mut packet),
            Err(Error::Queue)
        );
    }

    #[test]
    fn station_table_requires_a_matching_beacon_and_both_replies() {
        use StationReply::*;
        use hw::scan::Band::*;
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let mut records = [[0u8; 4096]; 16];
        records[2][..16]
            .copy_from_slice(&[12, 0, 0, 0x80, 0x66, 0, 0, 128, 9, 0, 1, 1, 1, 2, 3, 4]);
        records[6][..20].copy_from_slice(&[
            16, 0, 0, 0, 0x66, 0, 0, 128, 16, 0, 1, 1, 5, 6, 7, 8, 9, 10, 11, 12,
        ]);
        let results = hw::calibration::Results {
            slots: (1 << 2) | (1 << 6),
            operations: (1 << 9) | (1 << 16),
        };
        let mut flags = [0; 64];
        flags[4..=16].fill(1);
        flags[0x22] = 1;
        flags[0x24] = 1;
        let failed = Err(Error::ReceiverSetup);
        for (band, station, name, status, expected, commands) in [
            (Ghz2, false, b"Test", Accepted, Ok(1), 31),
            (Ghz2, true, b"test", Accepted, Ok(1), 31),
            (Ghz2, true, b"Test", Accepted, Ok(1), 35),
            (Ghz5, true, b"Test", Accepted, Ok(1), 13),
            (Ghz2, true, b"Test", Padded, Ok(1), 35),
            (Ghz2, true, b"Test", Zero, failed, 35),
            (Ghz2, true, b"Test", Full, failed, 35),
            (Ghz2, true, b"Test", MissingStatus, failed, 35),
            (Ghz2, true, b"Test", Stale, failed, 35),
            (Ghz2, true, b"Test", Timeout, failed, 35),
            (Ghz2, true, b"Test", BroadcastRejected, failed, 34),
        ] {
            let mut device = Device::new(Case::Normal);
            device.runtime = true;
            device.listen = Some(band);
            device.target = if station {
                hw::scan::Target::station(name)
            } else {
                hw::scan::Target::new(name)
            };
            device.station_reply = status;
            device.regs[2] = ALIVE;
            device.regs[8] = 0x101;
            device.regs[9] = hw::RADIO_ALLOWED;
            let result = hw::calibration::replay(
                &mut device,
                &image,
                &records,
                results,
                [0x21, 0x37],
                Some((&hw::Channels::new(flags), [2, 1, 2, 3, 4, 5])),
            );
            assert_eq!(result.map(|s| s.unwrap().count), expected);
            assert_eq!(device.submitted, commands);
            assert_eq!(
                device.target.as_ref().unwrap().station_acknowledged(),
                matches!(commands, 35 | 13) && expected.is_ok()
            );
            assert_eq!(device.scd[4], 0);
            assert_eq!(device.read(CONFIG), 0);
            assert!(!device.mastering);
            assert_eq!(device.resets, 1);
        }
    }

    // Independent synthetic EAPOL vectors for this simulated AP and
    // board MAC (Python hmac and cryptography AES key wrap). The PMK is
    // bytes 0..31, the client nonce is 0x55, the AP nonce is 0x33.
    const SECOND: [u8; 121] = [
        2, 3, 0, 117, 2, 1, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 85, 85, 85, 85, 85, 85, 85, 85, 85,
        85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85, 85,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 232, 128, 238, 116, 178, 206, 3, 123, 142, 131, 48, 217, 64, 234, 91, 57, 0, 22, 48,
        20, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0,
    ];
    const THIRD: [u8; 155] = [
        2, 3, 0, 151, 2, 19, 202, 0, 16, 0, 0, 0, 0, 0, 0, 0, 1, 51, 51, 51, 51, 51, 51, 51, 51,
        51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51, 51,
        51, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 120, 45, 38, 168, 220, 203, 34, 250, 245, 212, 197, 71, 190, 243, 81, 192, 0, 56,
        7, 219, 88, 46, 65, 69, 125, 155, 46, 202, 206, 17, 29, 225, 241, 231, 167, 22, 96, 108,
        167, 254, 140, 175, 61, 248, 29, 98, 145, 151, 136, 36, 120, 116, 130, 145, 77, 48, 83, 23,
        198, 183, 26, 246, 1, 114, 14, 154, 254, 237, 54, 172, 4, 106, 241, 213,
    ];
    const FOURTH: [u8; 99] = [
        2, 3, 0, 95, 2, 3, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 96, 135, 150, 38, 245,
        252, 39, 121, 18, 125, 37, 210, 250, 254, 191, 0, 0,
    ];

    fn retained_device(case: Case) -> (Device, Option<hw::calibration::Link>) {
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let mut records = [[0u8; 4096]; 16];
        records[2][..16]
            .copy_from_slice(&[12, 0, 0, 0x80, 0x66, 0, 0, 128, 9, 0, 1, 1, 1, 2, 3, 4]);
        records[6][..20].copy_from_slice(&[
            16, 0, 0, 0, 0x66, 0, 0, 128, 16, 0, 1, 1, 5, 6, 7, 8, 9, 10, 11, 12,
        ]);
        let results = hw::calibration::Results {
            slots: (1 << 2) | (1 << 6),
            operations: (1 << 9) | (1 << 16),
        };

        let mut flags = [0; 64];
        flags[4..=16].fill(1);
        flags[4] = 0x1009;
        let channels = hw::Channels::new(flags);
        let local = [2, 1, 2, 3, 4, 5];
        let mut device = Device::new(case);
        device.runtime = true;
        device.listen = Some(hw::scan::Band::Ghz2);
        let key = core::array::from_fn(|i| i as u8);
        let material = deados_protection::wpa2::Material::new(&key, &[85; 32]).unwrap();
        device.target = hw::scan::Target::connect(b"Test", material);
        device.regs[2] = ALIVE;
        device.regs[8] = 0x101;
        device.regs[9] = hw::RADIO_ALLOWED;
        let mut held = None;
        let start = |device: &mut Device, held: &mut _| {
            hw::calibration::replay_with_link(
                device,
                &image,
                &records,
                results,
                [0x21, 0x37],
                Some((&channels, local)),
                held,
            )
        };
        start(&mut device, &mut held).unwrap();
        if held.is_some() {
            assert!(matches!(start(&mut device, &mut held), Err(Error::Busy)));
        }
        (device, held)
    }

    include!("ip_test.rs");

    #[test]
    fn retained_link_owns_dma_until_stop_and_preserves_group_replay_state() {
        let local = [2, 1, 2, 3, 4, 5];
        for (case, reason) in [
            (Case::WpaBadMic, "bad mic"),
            (Case::WpaSuccess, "disconnect"),
            (Case::WpaSuccess, "timeout"),
            (Case::WpaSuccess, "missed"),
            (Case::WpaSuccess, "radio"),
            (Case::WpaSuccess, "deauth"),
            (Case::WpaShutdown, "stop fault"),
        ] {
            let (mut device, held) = retained_device(case);
            if case == Case::WpaBadMic {
                assert!(held.is_none());
            } else {
                let mut link = held.unwrap();
                assert!(device.mastering);
                assert_eq!(device.resets, 0);
                assert_eq!(link.status(), (7, 1, 0, 0, 0));
                for _ in 0..40 {
                    device.delay_us(100_000);
                    device.auth_packet(0x9d, 8);
                    device.auth_packet(0xc0, 64);
                    device.auth_packet(0xc1, 92);
                    link.poll(&mut device).unwrap();
                }
                for _ in 0..2 {
                    device.auth_packet(0xc0, 64);
                    device.auth_packet(0xc1, 88);
                    link.poll(&mut device).unwrap();
                }
                assert_eq!(link.status(), (7, 1, 40, 1, 1));
                let expected = match reason {
                    "timeout" => {
                        device.delay_us(3_000_000);
                        Err(Error::Radio)
                    }
                    "missed" => {
                        let slot = device.closed as usize % POSTED;
                        device.auth_packet(0xa2, 20);
                        device.frames[slot][8] = 5;
                        Err(Error::Radio)
                    }
                    "radio" => {
                        device.regs[9] &= !hw::RADIO_ALLOWED;
                        Err(Error::Blocked)
                    }
                    "deauth" => {
                        device.auth_packet(0xc0, 64);
                        link.poll(&mut device).unwrap();
                        device.target = None;
                        let slot = device.closed as usize % POSTED;
                        device.auth_packet(0xc1, 38);
                        let frame = &mut device.frames[slot];
                        frame[8] = 26;
                        frame[12] = 0xc0;
                        frame[16..22].copy_from_slice(&local);
                        frame[22] = 2;
                        frame[28] = 2;
                        frame[38] = 3;
                        Err(Error::Radio)
                    }
                    _ => Ok(()),
                };
                assert_eq!(link.poll(&mut device), expected, "{reason}");
                assert_eq!(
                    link.stop(&mut device),
                    if case == Case::WpaShutdown {
                        Err(Error::Quiesce)
                    } else {
                        Ok(())
                    }
                );
            }
            assert_eq!(device.scd[4], 0);
            assert_eq!(device.read(CONFIG), 0);
            assert!(!device.mastering);
            assert_eq!(device.resets, 1);
        }
    }

    #[test]
    fn authentication_is_one_request_with_separate_firmware_and_peer_results() {
        use Case::*;
        use hw::scan::Authentication::*;
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let mut records = [[0u8; 4096]; 16];
        records[2][..16]
            .copy_from_slice(&[12, 0, 0, 0x80, 0x66, 0, 0, 128, 9, 0, 1, 1, 1, 2, 3, 4]);
        records[6][..20].copy_from_slice(&[
            16, 0, 0, 0, 0x66, 0, 0, 128, 16, 0, 1, 1, 5, 6, 7, 8, 9, 10, 11, 12,
        ]);
        let results = hw::calibration::Results {
            slots: (1 << 2) | (1 << 6),
            operations: (1 << 9) | (1 << 16),
        };
        for (case, nvm, expected, posts, assoc) in [
            (WpaSuccess, 0x1009, Ok(Handshake(7)), 4, true),
            (WpaEarly, 0x1009, Ok(Handshake(7)), 4, true),
            (WpaBadMic, 0x1009, Ok(KeyTimeout(7)), 3, true),
            (WpaRetry, 0x1009, Ok(Handshake(7)), 5, true),
            (WpaExhaust, 0x1009, Ok(KeyTxFailed(0x83)), 6, true),
            (WpaPreposted, 0x1009, Err(Error::ReceiverSetup), 4, true),
            (WpaStale, 0x1009, Err(Error::ReceiverSetup), 4, true),
            (WpaLost, 0x1009, Ok(KeyTxTimeout(3)), 4, true),
            (WpaSecondFailed, 0x1009, Ok(KeyTxFailed(0x83)), 3, true),
            (WpaBlocked, 0x1009, Err(Error::Blocked), 2, true),
            (WpaShutdown, 0x1009, Err(Error::Quiesce), 4, true),
            (KeyArrives, 0x1009, Ok(FirstKey(7)), 2, true),
            (KeyDuringRxon, 0x1009, Ok(FirstKey(7)), 2, true),
            (KeyAfterPower, 0x1009, Ok(FirstKey(7)), 2, true),
            (KeySplitByAck, 0x1009, Ok(NoFirstKey(7)), 2, true),
            (
                KeyTimingRejected,
                0x1009,
                Err(Error::ReceiverSetup),
                2,
                true,
            ),
            (KeyRxonStale, 0x1009, Err(Error::ReceiverSetup), 2, true),
            (KeyPowerTimeout, 0x1009, Err(Error::ReceiverSetup), 2, true),
            (KeyShutdownTimeout, 0x1009, Err(Error::Quiesce), 2, true),
            (KeyNoTim, 0x1009, Ok(NoFreshBeacon), 0, true),
            (KeyBadTim, 0x1009, Ok(NoFreshBeacon), 0, true),
            (KeyEarly, 0x1009, Ok(FirstKey(7)), 2, true),
            (KeyWrongAp, 0x1009, Ok(NoFirstKey(7)), 2, true),
            (KeyBadCrc, 0x1009, Ok(NoFirstKey(7)), 2, true),
            (KeyMissing, 0x1009, Ok(NoFirstKey(7)), 2, true),
            (KeyBeforeAssoc, 0x1009, Ok(NoFirstKey(7)), 2, true),
            (KeyNoCompletion, 0x1009, Ok(AssocNoCompletion), 2, true),
            (Normal, 0x1009, Ok(Associated(7)), 2, true),
            (AssocEarly, 0x1009, Ok(Associated(7)), 2, true),
            (AssocDenied, 0x1009, Ok(AssocRefused(17)), 2, true),
            (AssocFailed, 0x1009, Ok(AssocTxFailed(0x83)), 2, true),
            (AssocMissing, 0x1009, Ok(AssocNoReply), 2, true),
            (AssocStale, 0x1009, Ok(AssocNoReply), 2, true),
            (AssocBadAid, 0x1009, Ok(AssocNoReply), 2, true),
            (AssocNoTx, 0x1009, Ok(AssocNoCompletion), 2, true),
            (AssocRfBlock, 0x1009, Err(Error::Blocked), 1, true),
            (AuthDenied, 0x1009, Ok(Response(13)), 1, true),
            (AuthNoReply, 0x1009, Ok(NoReply), 1, true),
            (AuthFailed, 0x1009, Ok(TxFailed(0x83)), 1, true),
            (ManagementIdle, 0x1009, Err(Error::Quiesce), 2, true),
        ]
        .into_iter()
        .chain(
            [
                (Normal, 0x1009, Ok(Response(0)), 1),
                (AuthEarly, 0x1009, Ok(Response(0)), 1),
                (AuthDenied, 0x1009, Ok(Response(13)), 1),
                (
                    AuthNoTx,
                    0x1009,
                    Ok(hw::scan::Authentication::NoCompletion),
                    1,
                ),
                (AuthNoReply, 0x1009, Ok(NoReply), 1),
                (AuthWrongPeer, 0x1009, Ok(NoReply), 1),
                (AuthFailed, 0x1009, Ok(TxFailed(0x83)), 1),
                (AuthNoBeacon, 0x1009, Ok(NoFreshBeacon), 0),
                (AuthRfBlock, 0x1009, Err(Error::Blocked), 0),
                (ManagementIdle, 0x1009, Err(Error::Quiesce), 1),
                (Normal, 0x1001, Ok(Restricted), 0),
                (Normal, 0x0009, Ok(Restricted), 0),
            ]
            .map(|(c, n, r, p)| (c, n, r, p, false)),
        ) {
            let mut flags = [0; 64];
            flags[4..=16].fill(1);
            flags[4] = nvm;
            let mut device = Device::new(case);
            device.runtime = true;
            device.listen = Some(hw::scan::Band::Ghz2);
            device.target = if case.wpa() {
                let key = core::array::from_fn(|i| i as u8);
                let material = deados_protection::wpa2::Material::new(&key, &[85; 32]).unwrap();
                hw::scan::Target::handshake(b"Test", material)
            } else if matches!(
                case,
                KeyArrives
                    | KeyDuringRxon
                    | KeyAfterPower
                    | KeySplitByAck
                    | KeyTimingRejected
                    | KeyRxonStale
                    | KeyPowerTimeout
                    | KeyShutdownTimeout
                    | KeyNoTim
                    | KeyBadTim
                    | KeyEarly
                    | KeyWrongAp
                    | KeyBadCrc
                    | KeyMissing
                    | KeyBeforeAssoc
                    | KeyNoCompletion
            ) {
                hw::scan::Target::first_key(b"Test")
            } else if assoc {
                hw::scan::Target::associate(b"Test")
            } else {
                hw::scan::Target::authenticate(b"Test")
            };
            device.regs[2] = ALIVE;
            device.regs[8] = 0x101;
            device.regs[9] = hw::RADIO_ALLOWED;
            let result = hw::calibration::replay(
                &mut device,
                &image,
                &records,
                results,
                [0x21, 0x37],
                Some((&hw::Channels::new(flags), [2, 1, 2, 3, 4, 5])),
            );
            assert_eq!(
                result.map(|_| device.target.as_ref().unwrap().authentication),
                expected,
                "{case:?}"
            );
            assert_eq!(device.auth_posts, posts);
            let commands = match case {
                KeyTimingRejected => Some(38),
                KeyRxonStale => Some(39),
                KeyPowerTimeout | KeyShutdownTimeout => Some(40),
                KeyNoTim | KeyBadTim | KeyNoCompletion => Some(37),
                _ if matches!(expected, Ok(FirstKey(_) | NoFirstKey(_))) => Some(40),
                _ => None,
            };
            if let Some(count) = commands {
                assert_eq!(device.submitted, count, "{case:?}");
            }
            assert_eq!(device.scd[4], 0);
            assert_eq!(device.read(0x1de0), 0);
            assert_eq!(device.read(0x1d60), 0);
            assert_eq!(device.read(CONFIG), 0);
            assert!(!device.mastering);
            assert_eq!(device.resets, 1);
        }
    }

    #[test]
    fn link_requires_acknowledged_rates_and_two_idle_channels() {
        use Case::*;
        use hw::scan::Band::*;
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let mut records = [[0u8; 4096]; 16];
        records[2][..16]
            .copy_from_slice(&[12, 0, 0, 0x80, 0x66, 0, 0, 128, 9, 0, 1, 1, 1, 2, 3, 4]);
        records[6][..20].copy_from_slice(&[
            16, 0, 0, 0, 0x66, 0, 0, 128, 16, 0, 1, 1, 5, 6, 7, 8, 9, 10, 11, 12,
        ]);
        let results = hw::calibration::Results {
            slots: (1 << 2) | (1 << 6),
            operations: (1 << 9) | (1 << 16),
        };
        let mut flags = [0; 64];
        flags[4..=16].fill(1);
        flags[0x22] = 1;
        flags[0x24] = 1;
        for (case, band, expected, commands) in [
            (Normal, Ghz2, Ok(1), 37),
            (Normal, Ghz5, Ok(1), 15),
            (MissingBasic, Ghz2, Ok(1), 31),
            (RetryRejected, Ghz2, Err(Error::ReceiverSetup), 36),
            (RetryStale, Ghz2, Err(Error::ReceiverSetup), 37),
            (MissingRing, Ghz2, Err(Error::CommandQueue), 37),
            (OverlapRing, Ghz2, Err(Error::CommandQueue), 37),
            (ManagementEnable, Ghz2, Err(Error::CommandQueue), 37),
            (ManagementIdle, Ghz2, Err(Error::Quiesce), 37),
            (ManagementStop, Ghz2, Err(Error::Quiesce), 37),
        ] {
            let mut device = Device::new(case);
            device.runtime = true;
            device.listen = Some(band);
            device.target = hw::scan::Target::link(b"Test");
            device.regs[2] = ALIVE;
            device.regs[8] = 0x101;
            device.regs[9] = hw::RADIO_ALLOWED;
            let result = hw::calibration::replay(
                &mut device,
                &image,
                &records,
                results,
                [0x21, 0x37],
                Some((&hw::Channels::new(flags), [2, 1, 2, 3, 4, 5])),
            );
            assert_eq!(result.map(|s| s.unwrap().count), expected, "{case:?}");
            assert_eq!(device.submitted, commands);
            let target = device.target.as_ref().unwrap();
            assert_eq!(
                expected.is_ok() && target.management_ready(),
                case == Normal
            );
            assert_eq!(
                target.basic_rate(),
                if case == MissingBasic {
                    0
                } else if band == Ghz2 {
                    2
                } else {
                    12
                }
            );
            let entered = matches!(
                case,
                Normal | ManagementEnable | ManagementIdle | ManagementStop
            );
            assert_eq!(device.regs[0x19d0 / 4] != 0, entered);
            if entered {
                assert_eq!(device.regs[0x460 / 4], 0);
            }
            assert_eq!(device.diag.stop.tx, case == ManagementIdle);
            assert_eq!(device.diag.stop.queue, case == ManagementStop);
            assert_eq!(device.scd[4], 0);
            assert_eq!(device.read(0x1de0), 0);
            assert_eq!(device.read(0x1d60), 0);
            assert_eq!(device.read(CONFIG), 0);
            assert!(!device.mastering);
            assert_eq!(device.resets, 1);
        }
    }

    #[test]
    fn runtime_needs_its_own_alive_and_each_calibration_ack() {
        use Case::*;
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let mut records = [[0u8; 4096]; 16];
        records[2][..16]
            .copy_from_slice(&[12, 0, 0, 0x80, 0x66, 0, 0, 128, 9, 0, 1, 1, 1, 2, 3, 4]);
        records[6][..20].copy_from_slice(&[
            16, 0, 0, 0, 0x66, 0, 0, 128, 16, 0, 1, 1, 5, 6, 7, 8, 9, 10, 11, 12,
        ]);
        let results = hw::calibration::Results {
            slots: (1 << 2) | (1 << 6),
            operations: (1 << 9) | (1 << 16),
        };
        for (case, outcome, submitted) in [
            (Normal, Ok(()), 4),
            (CoexTimeout, Err(Error::Coexistence), 1),
            (CrystalInvalid, Err(Error::Crystal), 2),
            (Invalid, Err(Error::Reply), 0),
            (WrongStage, Err(Error::Reply), 0),
            (NoMessage, Err(Error::StartupTimeout(1)), 0),
            (BadScheduler, Err(Error::CommandQueue), 0),
            (UnexpectedResult, Err(Error::CalibrationReply), 0),
            (CommandBlocked, Err(Error::Blocked), 0),
            (CommandStuck, Err(Error::Quiesce), 4),
            (NoAck, Err(Error::ReplayTimeout(2)), 3),
            (SecondTimeout, Err(Error::ReplayTimeout(3)), 4),
            (WrongSequence, Err(Error::ReplayReply(3)), 4),
            (Premature, Err(Error::ReplayReply(3)), 3),
            (Rejected, Err(Error::ReplayStatus(2, 7)), 3),
            (WrongQueue, Err(Error::ReplayReply(2)), 3),
            (Malformed, Err(Error::ReplayReply(2)), 3),
            (DuplicateAlive, Err(Error::ReplayReply(2)), 3),
        ] {
            let mut device = Device::new(case);
            device.runtime = true;
            device.regs[2] = ALIVE;
            device.regs[8] = 0x101;
            device.regs[9] = hw::RADIO_ALLOWED;
            assert_eq!(
                hw::calibration::replay(&mut device, &image, &records, results, [0x21, 0x37], None)
                    .map(|_| ()),
                outcome,
                "{case:?}"
            );
            assert_eq!(device.submitted, submitted);
            assert_eq!(device.scd[4], 0);
            assert_eq!(device.scd[0x11c / 4] & 8, 0);
            assert_eq!(device.read(0x1de0), 0);
            assert_eq!(device.read(CONFIG), 0);
            assert!(!device.mastering);
            assert_eq!(device.resets, 1);
        }
        // Each direct tune must have a fresh acknowledgment and a matching
        // power command. Run past the old 19-command cap and wrap the RX ring.
        use hw::scan::Band::*;
        let mut flags = [0; 64];
        flags[4..=17].fill(1); // channel 14 excluded
        flags[0x22] = 1;
        flags[0x24] = 1;
        flags[0x26] = 17; // radar
        for (case, band, expected, submissions) in [
            (Normal, Ghz2, Ok(13), 31),
            (Normal, Ghz5, Ok(2), 9),
            (PowerStale, Ghz2, Err(Error::ReceiverSetup), 9),
        ] {
            let mut device = Device::new(case);
            device.runtime = true;
            device.listen = Some(band);
            device.regs[2] = ALIVE;
            device.regs[8] = 0x101;
            device.regs[9] = hw::RADIO_ALLOWED;
            let result = hw::calibration::replay(
                &mut device,
                &image,
                &records,
                results,
                [0x21, 0x37],
                Some((&hw::Channels::new(flags), [2, 1, 2, 3, 4, 5])),
            );
            assert_eq!(
                result.map(|s| {
                    let found = s.unwrap();
                    assert_eq!(found.count, 0, "silence cannot create a network");
                    found.channels
                }),
                expected
            );
            assert_eq!(device.submitted, submissions);
            assert_eq!(device.diag.scan.complete, expected.is_ok());
            assert_eq!(device.diag.scan.results, expected.unwrap_or(1));
            assert_eq!(device.read(CONFIG), 0);
            assert_eq!(device.read(0x1de0), 0);
            assert!(!device.mastering);
        }
        let mut flags = [0; 64];
        // Valid channels with zero legacy power must still reach
        // antenna setup and the 6300 passive receiver commands.
        flags[4] = 0x61;
        flags[0x22] = 1;
        let plan = hw::Channels::new(flags);
        for (case, expected, submissions) in [
            (Normal, Ok(2), 9),
            (BeforeAntenna, Err(Error::ReceiverPending(0x98)), 3),
            (AntennaTimeout, Err(Error::ReceiverSetup), 5),
            (ReceiverRejected, Err(Error::ReceiverSetup), 6),
            (PowerStale, Err(Error::ReceiverSetup), 7),
            (PowerAssert, Err(Error::Interrupt(0x82000001)), 6),
            (ScanFirmwareError, Err(Error::Interrupt(0x82000001)), 8),
            (QuietWait, Ok(2), 9),
            (LateDma, Err(Error::Interrupt(0xa0000001)), 8),
            (ScanRfKill, Err(Error::Blocked), 8),
            (ThreeRequests, Ok(3), 10),
            (SecondScanDma, Err(Error::Interrupt(0xa0000001)), 9),
            (ScanDmaError, Err(Error::Interrupt(0xa0000001)), 8),
            (DmaBusLost, Err(Error::Interrupt(0xa0000001)), 8),
            (RejectRetry, Err(Error::CommandQueue), 0),
            (RejectL1, Err(Error::Clock), 0),
            (RejectExtension, Err(Error::CommandQueue), 0),
            (IgnoreRestore, Err(Error::Restore), 9),
            (HbusLost, Err(Error::Quiesce), 8),
            (HbusLate, Err(Error::Quiesce), 8),
            (HbusTransient, Ok(2), 9),
            (HbusAfterHold, Err(Error::ScanBusLost), 8),
            (DelayedStop, Ok(2), 9),
            (SchedulerStuck, Err(Error::Quiesce), 9),
            (FirstScanTimeout, Err(Error::ScanTimeout(6)), 7),
            (NoScanClock, Err(Error::Quiesce), 8),
            (Temperature, Ok(2), 8),
            (ActiveUntilHalt, Ok(2), 9),
            (AbortAndStuck, Err(Error::Quiesce), 8),
            (NoHalt, Err(Error::Quiesce), 9),
            (NoDrain, Err(Error::Quiesce), 9),
            (NoReset, Err(Error::Quiesce), 9),
            (ScanAbort, Err(Error::ScanReply(7)), 8),
            (ScanSilent, Err(Error::ScanTimeout(8)), 9),
            (SecondTimeout, Err(Error::ReplayTimeout(3)), 4),
            (CommandStuck, Err(Error::Quiesce), 9),
        ] {
            let mut device = Device::new(case);
            device.runtime = true;
            device.regs[2] = ALIVE;
            device.regs[8] = 0x101;
            device.regs[9] = hw::RADIO_ALLOWED;
            device.scd[0x244 / 4] = 0xfffff;
            let mut plan = plan;
            if matches!(case, ThreeRequests | SecondScanDma) {
                plan.legacy[5] = 1;
            }
            let results = if case.one_record() {
                hw::calibration::Results {
                    slots: 1 << 2,
                    operations: 1 << 9,
                }
            } else {
                results
            };
            let result = hw::calibration::replay(
                &mut device,
                &image,
                &records,
                results,
                [0x21, 0x37],
                Some((&plan, [2, 1, 2, 3, 4, 5])),
            );
            assert_eq!(result.map(|s| s.unwrap().channels), expected, "{case:?}");
            let diag = device.diag;
            let scan = diag.scan;
            let trace = diag.transport;
            if !matches!(
                case,
                HbusLost
                    | HbusLate
                    | SchedulerStuck
                    | NoScanClock
                    | AbortAndStuck
                    | NoHalt
                    | CommandStuck
            ) {
                assert_eq!(device.read(0x1e98) & 2, 0, "{case:?}");
                assert_eq!(device.pci_state, 0x200, "{case:?}");
                if case != IgnoreRestore {
                    assert_eq!(device.scd[0x244 / 4], 0xfffff);
                }
            }
            match case {
                BeforeAntenna | AntennaTimeout | ReceiverRejected | PowerStale => {
                    assert!(!scan.submitted)
                }
                PowerAssert => {
                    assert!(!scan.submitted);
                    assert_eq!(
                        diag.fault,
                        Some(Fault {
                            id: 5,
                            line: 1181,
                            command: 0x04050095
                        })
                    );
                }
                QuietWait => {
                    assert!(scan.complete && scan.ack);
                    assert_eq!(trace.samples, 1);
                    assert_eq!(trace.after, 9);
                }
                LateDma | ScanRfKill => {
                    assert!(scan.submitted && !scan.complete && !scan.ack);
                    assert_eq!(trace.samples, 0);
                    assert_eq!(trace.after, u32::MAX);
                    if case == LateDma {
                        assert_eq!(trace.dma.status, 0x07ff0000);
                    }
                }
                ThreeRequests => {
                    assert!(scan.complete && scan.ack);
                    assert_eq!((scan.index, scan.band, trace.completed_channels), (9, 5, 2));
                }
                SecondScanDma => {
                    assert!(!scan.complete && !scan.ack);
                    assert_eq!((scan.index, scan.band, trace.completed_channels), (8, 2, 1));
                }
                ScanDmaError | DmaBusLost => {
                    assert!(scan.submitted && !scan.ack && scan.results == 0);
                    assert_eq!(diag.cause, Some(Error::Interrupt(0xa0000001)));
                    assert!(diag.fault.is_none());
                    assert_eq!(trace.command_bytes, 780);
                    assert_eq!(trace.after, u32::MAX);
                    let d = trace.dma;
                    assert_eq!(d.fh_interrupt, 0x80010000);
                    let fields = (d.error, d.status, d.credit, d.buffer);
                    if case == ScanDmaError {
                        assert_eq!(fields, (0x80, 0x07ff0000, 23, 42));
                    } else {
                        assert_eq!(fields, (u32::MAX, u32::MAX, u32::MAX, u32::MAX));
                    }
                }
                ScanFirmwareError => {
                    assert!(scan.submitted && !scan.ack && scan.results == 0);
                    assert_eq!(
                        diag.fault,
                        Some(Fault {
                            id: 0x1234,
                            line: 45,
                            command: 0x04070080
                        })
                    );
                }
                HbusLost | HbusLate => {
                    assert_eq!(diag.cause, Some(Error::ScanBusLost));
                    assert_eq!(trace.fault, if case == HbusLost { 1 } else { 2 });
                    assert_eq!((trace.last_good_us, trace.recovery), (0, 0));
                    assert_eq!(trace.first_bad_us, if case == HbusLost { 10 } else { 30 });
                    assert_eq!(trace.samples, 4);
                    assert!(diag.stop.tx && diag.stop.rx && diag.stop.queue && diag.stop.scheduler);
                    assert_eq!((trace.after, trace.tx_status), (u32::MAX, u32::MAX));
                }
                HbusAfterHold => {
                    assert_eq!((trace.fault, trace.recovery), (1, 2));
                    assert!(!diag.stop.tx && !diag.stop.rx);
                }
                SchedulerStuck => {
                    assert!(diag.stop.queue && diag.stop.scheduler);
                    assert_eq!((trace.queue, trace.scheduler), (0x9f, 0x80));
                }
                NoScanClock => {
                    assert!(diag.stop.queue && diag.stop.scheduler);
                    assert_eq!(
                        (trace.after, trace.queue, trace.scheduler),
                        (u32::MAX, u32::MAX, u32::MAX)
                    );
                }
                FirstScanTimeout => {
                    assert!(scan.submitted && !scan.ack && scan.results == 0);
                    assert_eq!(diag.cause, Some(Error::ScanTimeout(6)));
                    assert_eq!((trace.before, trace.after), (6, 7));
                    assert_eq!((trace.closed_before, trace.closed_after), (8, 8));
                    assert_eq!((trace.queue, trace.scheduler), (0x90, 0));
                }
                Normal | ActiveUntilHalt | Temperature | DelayedStop | HbusTransient => {
                    assert!(scan.submitted && scan.ack && scan.started && scan.complete);
                    assert_eq!(
                        (scan.index, scan.band, scan.results, scan.channel),
                        (case.first_scan() + 1, 5, 1, 36)
                    );
                }
                AbortAndStuck => {
                    assert!(diag.stop.tx && !scan.complete);
                    assert_eq!(diag.cause, Some(Error::ScanReply(7)));
                    assert_eq!((scan.last, scan.status, scan.length), (0x84, 2, 16));
                }
                NoHalt => assert!(diag.stop.halt),
                NoDrain => assert!(diag.stop.drain),
                NoReset => assert!(diag.stop.reset),
                CommandStuck => assert!(diag.stop.tx && scan.complete && diag.cause.is_none()),
                ScanSilent => assert!(scan.submitted && !scan.ack && scan.last == 0),
                _ => (),
            }
            assert_eq!(device.submitted, submissions);
            assert!(!device.mastering);
            assert_eq!(device.read(0x03c), 0);
            assert_eq!(device.read(IF_CONFIG) & (1 << 19), 0);
            assert_eq!(device.read(0x100), 0);
            assert_eq!(device.read(0x240), 0);
            if matches!(case, HbusLost | HbusLate | NoScanClock) {
                // Inaccessible internal registers are left alone. PCI
                // revocation and software reset still have to run.
                assert!(diag.stop.tx && diag.stop.rx);
                assert_eq!(device.read(0x1de0), 0x80000008);
            } else {
                assert_eq!(device.read(CONFIG), 0);
                assert_eq!(device.read(0x1de0), 0);
            }
            assert_eq!(device.resets, 1);
        }
        // Corruption of the last retained record must prevent even the
        // first command from being issued or runtime from being started.
        records[6][11] = 0;
        let mut device = Device::new(Normal);
        assert_eq!(
            hw::calibration::replay(&mut device, &image, &records, results, [0x21, 0x37], None)
                .map(|_| ()),
            Err(Error::CalibrationReply)
        );
        assert_eq!(device.launches, 0);
        assert_eq!(device.submitted, 0);
    }

    #[test]
    fn hbus_timeout_cannot_confirm_dma_idle() {
        let mut d = Device::new(Case::HbusLost);
        d.submitted = 8;
        assert!(wait(&mut d, 0x1eb0, 1 << 23, 1, Error::Quiesce).is_err());
        assert!(wait(&mut d, RX_STATUS, RX_IDLE, 1, Error::Quiesce).is_err());
    }

    #[test]
    fn second_timeout_pattern_cannot_confirm_idle_or_a_queue_position() {
        let mut d = Device::new(Case::Normal);
        d.regs[0x1eb8 / 4] = 0xa5a5a5a2;
        assert_eq!(
            wait(&mut d, 0x1eb8, 1 << 23, 1, Error::Quiesce),
            Err(Error::HbusTimeout)
        );
        assert_eq!(
            wait(&mut d, 0x1eb8, RX_IDLE, 1, Error::Quiesce),
            Err(Error::HbusTimeout)
        );
        d.submitted = 0xa5a5a5a2;
        assert_eq!(
            hw::calibration::prph(&mut d, 0xa02c78),
            Err(Error::HbusTimeout)
        );
    }

    #[test]
    fn transient_bus_timeout_retries_the_read_without_reposting() {
        let mut d = Device::new(Case::HbusTransient);
        d.regs[9] = hw::RADIO_ALLOWED | hw::MAC_ACCESS | hw::INIT_DONE;
        d.submitted = 8;
        hw::calibration::sample_scan(&mut d, u32::MAX - 4).unwrap();
        let trace = d.diag.transport;
        assert_eq!((trace.samples, trace.fault, trace.recovery), (2, 1, 1));
        assert_eq!(trace.first_bad_us, 15);
        assert_eq!(trace.after, 8);
        assert_eq!(d.submitted, 8);
    }

    #[test]
    fn rejected_link_control_restores_timing_and_interface_without_starting() {
        let mut d = Device::new(Case::RejectGio);
        d.regs[8] = 0x101;
        d.regs[0] = 0x42;
        d.regs[0x100 / 4] = 0x00800022;
        d.regs[0x240 / 4] = 0x40000004;
        assert_eq!(
            hw::with_scan_link(&mut d, true, |_| panic!("unexpected launch")),
            Err::<(), _>(Error::Clock)
        );
        assert_eq!(d.read(IF_CONFIG), 0x42);
        assert_eq!(d.read(0x100), 0x00800022);
        assert_eq!(d.read(0x240), 0x40000004);
        assert!(!d.mastering);
    }

    #[test]
    fn scan_settings_restore_earlier_fields_even_when_later_checks_fail() {
        let mut d = Device::new(Case::Normal);
        d.regs[8] = 0x101;
        d.regs[0x100 / 4] = 0x00800022;
        d.regs[0x240 / 4] = 0x40000004;
        let result = hw::with_scan_link(&mut d, true, |dev| {
            assert_eq!(dev.read(0x100), 0x20800022);
            assert_eq!(dev.read(0x240), 0xffff0004);
            assert_eq!(dev.read(0x3c), 2);
            assert_eq!(dev.read(IF_CONFIG), 1 << 19);
            dev.regs[0x3c / 4] |= 0x10;
            dev.regs[0] |= 0x20;
            dev.regs[0x100 / 4] |= 1;
            dev.regs[0x240 / 4] |= 2;
            Err::<(), _>(Error::ScanBusLost)
        });
        assert_eq!(result, Err(Error::ScanBusLost));
        assert_eq!(d.read(0x100), 0x00800023);
        assert_eq!(d.read(0x240), 0x40000006);
        assert_eq!(d.read(0x3c), 0x10);
        assert_eq!(d.read(IF_CONFIG), 0x20);
        d.regs[0x240 / 4] = hw::HBUS_TIMEOUT;
        assert_eq!(
            hw::with_scan_link(&mut d, true, |_| Ok(())),
            Err(Error::HbusTimeout)
        );
        assert_eq!(d.read(0x100), 0x00800023);
    }

    #[test]
    fn standard_radio_uses_factory_fields_and_preserves_unrelated_bits() {
        let mut d = Device::new(Case::Normal);
        d.regs[0] = 0x00402c43;
        let mut settings = hw::lab::Settings::default();
        settings
            .apply(&mut d, hw::lab::Profile::standard(0x771c).unwrap())
            .unwrap();
        assert_eq!(d.regs[0], 0x0040d344);
        assert_eq!(d.apmg, 0x02000081);
        settings.restore_interface(&mut d).unwrap();
        assert_eq!(d.regs[0], 0x00402c43);
        assert!(matches!(
            hw::lab::Profile::standard(0x771f),
            Err(Error::Radio)
        ));
    }

    #[test]
    fn lab_profiles_reset_restore_and_wait_for_power_without_scanning() {
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let mut channels = hw::Channels::new([0; 64]);
        channels.legacy[4] = 1;
        for profile in 1..=4 {
            let device = || {
                let mut d = Device::new(Case::CalibrationBurst);
                d.lab = profile;
                d.regs[0] = 0x2c43;
                d.regs[8] = 0x101;
                d.regs[9] = hw::RADIO_ALLOWED;
                d
            };
            let mut init = device();
            hw::lab::reset(&mut init).unwrap();
            let results = hw::calibration::probe(&mut init, &image, [0x21, 0x37]).unwrap();
            assert_eq!(init.regs[0], 0x2c43);
            assert_eq!(init.apmg, 0x02000081);
            let mut records = [[0; PAGE]; POSTED];
            for (page, prefix) in records.iter_mut().zip(init.frames) {
                page[..40].copy_from_slice(&prefix);
            }
            let mut runtime = device();
            runtime.runtime = true;
            let result = hw::calibration::replay(
                &mut runtime,
                &image,
                &records,
                results,
                [0x21, 0x37],
                Some((&channels, [2, 1, 2, 3, 4, 5])),
            )
            .unwrap();
            assert!(result.is_none());
            assert_eq!(runtime.submitted, 8);
            assert!(!runtime.mastering && !runtime.diag.scan.submitted);
            assert_eq!(runtime.regs[0], 0x2c43);
            assert_eq!(runtime.apmg, 0x02000081);
        }
    }

    #[test]
    fn lab_rejects_bad_profile_and_unconfirmed_state() {
        assert!(hw::lab::Profile::from_test(5, 0x771c).is_err());
        assert!(hw::lab::Profile::from_test(2, 0x771f).is_err());
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        for (case, expected, starts) in [
            (Case::RejectPower, Error::Radio, 0),
            (Case::RestorePower, Error::Restore, 1),
        ] {
            let mut d = Device::new(case);
            d.lab = 3;
            assert_eq!(hw::lab::reset(&mut d), Err(Error::ProcessorRunning));
            d.regs[8] = 0x101;
            d.regs[9] = hw::RADIO_ALLOWED;
            d.regs[3] = 1;
            assert_eq!(hw::lab::reset(&mut d), Err(Error::Busy));
            assert_eq!(d.resets, 0);
            d.regs[3] = 0;
            assert_eq!(probe(&mut d, &image), Err(expected));
            assert!(!d.mastering);
            assert_eq!(d.launches, starts);
            assert_eq!(d.regs[0], 0);
        }
    }

    #[test]
    fn calibration_burst_survives_init_and_replays_before_receiver_setup() {
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let mut init = Device::new(Case::CalibrationBurst);
        init.regs[8] = 0x101;
        init.regs[9] = hw::RADIO_ALLOWED;
        let results = hw::calibration::probe(&mut init, &image, [0x21, 0x37]).unwrap();
        assert!(!init.mastering);
        assert_eq!(results.operations, (1 << 9) | (1 << 11) | (1 << 16));
        assert_eq!(results.slots, 0x70);

        let mut records = [[0; PAGE]; POSTED];
        for (page, prefix) in records.iter_mut().zip(init.frames) {
            page[..40].copy_from_slice(&prefix);
        }
        let mut runtime = Device::new(Case::CalibrationBurst);
        runtime.runtime = true;
        runtime.regs[8] = 0x101;
        runtime.regs[9] = hw::RADIO_ALLOWED;
        let mut channels = hw::Channels::new([0; 64]);
        channels.legacy[4] = 1;
        channels.legacy[0x22] = 1;
        let scan = hw::calibration::replay(
            &mut runtime,
            &image,
            &records,
            results,
            [0x21, 0x37],
            Some((&channels, [2, 1, 2, 3, 4, 5])),
        )
        .unwrap()
        .unwrap();
        assert_eq!(scan.channels, 2);
        assert_eq!(runtime.submitted, 10);
        assert!(!runtime.mastering);
        assert_eq!(runtime.read(CONFIG), 0);
    }

    #[test]
    fn calibration_only_submits_after_both_alive_checks_and_unwinds_on_failure() {
        use Case::*;
        for (case, outcome, submitted) in [
            (
                Normal,
                Ok(hw::calibration::Results {
                    slots: 16,
                    operations: 1 << 9,
                }),
                3,
            ),
            (Stale, Err(Error::StaleInterrupt), 0),
            (NoMessage, Err(Error::StartupTimeout(1)), 0),
            (NoSignal, Err(Error::StartupTimeout(0)), 0),
            (BadScheduler, Err(Error::CommandQueue), 0),
            (UnexpectedResult, Err(Error::CalibrationReply), 0),
            (CoexTimeout, Err(Error::Coexistence), 1),
            (CrystalInvalid, Err(Error::Crystal), 2),
            (FullBatch, Err(Error::CalibrationFull), 3),
            (NoResults, Err(Error::CalibrationEmpty), 3),
            (NoAck, Err(Error::CommandTimeout), 3),
            (NoCompletion, Err(Error::CalibrationTimeout), 3),
            (WrongSequence, Err(Error::CalibrationReply), 3),
            (CommandBlocked, Err(Error::Blocked), 0),
            (CommandStuck, Err(Error::Quiesce), 3),
        ] {
            let mut device = Device::new(case);
            device.regs[2] = ALIVE;
            device.regs[8] = 0x101;
            device.regs[9] = hw::RADIO_ALLOWED;
            let image = Image {
                runtime: [&[1; 4], &[2; 4]],
                init: [&[3; 4], &[4; 4]],
            };
            assert_eq!(
                hw::calibration::probe(&mut device, &image, [0x21, 0x37]),
                outcome,
                "{case:?}"
            );
            assert_eq!(device.submitted, submitted);
            assert_eq!(device.scd[4], 0);
            assert_eq!(device.scd[0x11c / 4] & 8, 0);
            assert_eq!(device.read(0x1de0), 0);
            assert_eq!(device.read(CONFIG), 0);
            assert!(!device.mastering);
            assert!(device.resets >= device.launches);
        }
    }

    fn run(case: Case, dma: bool) -> (Result<(), Error>, usize) {
        let mut device = Device::new(case);
        device.regs[2] = ALIVE; // Left by a previous boot. Must be acknowledged.
        device.regs[8] = 0x101;
        if case != Case::Blocked {
            device.regs[9] = hw::RADIO_ALLOWED;
        }
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[4; 4]],
        };
        let result = if dma {
            probe(&mut device, &image)
        } else {
            hw::start_isolated(&mut device, &image)
        };
        assert!(!device.mastering);
        assert!(device.resets >= device.launches);
        assert_eq!(device.read(CONFIG), 0);
        if case == Case::SingleFrameIgnored {
            assert_eq!(device.read(TAIL), 0);
            assert_eq!(device.resets, 1);
            assert_eq!(device.submitted, 0);
        }
        assert_eq!(device.read(IF_CONFIG), 0);
        assert_eq!(device.read(GP) & (hw::MAC_ACCESS | hw::INIT_DONE), 0);
        (result, device.launches)
    }

    #[test]
    fn startup_needs_both_irq_and_message_and_always_stops() {
        use Case::*;
        for (case, error, starts) in [
            (Normal, Ok(()), 1),
            (Stale, Err(Error::StaleInterrupt), 0),
            (Blocked, Err(Error::Blocked), 0),
            (BadBase, Err(Error::Queue), 0),
            (SingleFrameIgnored, Err(Error::Queue), 0),
            (MasterDenied, Err(Error::Queue), 0),
            (Transmitting, Err(Error::Busy), 0),
            (NoMessage, Err(Error::StartupTimeout(1)), 1),
            (NoSignal, Err(Error::StartupTimeout(0)), 1),
            (Invalid, Err(Error::Reply), 1),
            (Fatal, Err(Error::Interrupt(1 << 25 | 1)), 1),
            (Stuck, Err(Error::Quiesce), 1),
        ] {
            assert_eq!(run(case, true), (error, starts), "{case:?}");
        }
    }

    #[test]
    fn isolated_start_requires_a_new_interrupt_and_restores_reset() {
        assert_eq!(run(Case::Normal, false), (Ok(()), 1));
        assert_eq!(run(Case::Stale, false), (Err(Error::StaleInterrupt), 0));
        assert_eq!(
            run(Case::NoSignal, false),
            (Err(Error::StartupTimeout(0)), 1)
        );
        assert_eq!(run(Case::Blocked, false), (Err(Error::Blocked), 0));
    }
}
