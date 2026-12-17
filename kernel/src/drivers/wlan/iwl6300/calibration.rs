//! Intel DVM calibration and command queue. The optional passive scan
//! starts only after runtime calibration. Only explicit client tests can
//! publish Q0 management, EAPOL or encrypted station frames.
use super::{
    Error, Image, MEM_RADDR, MEM_RDATA, MEM_WADDR, MEM_WDATA, Registers, check_status, read, rx,
    wait,
};
use core::{
    mem::{offset_of, size_of},
    sync::atomic::{Ordering, fence},
};

pub(super) const QUEUE: u32 = 4;
const FIFO: u32 = 7;
const SCD: u32 = 0xa02c00;
const FACT: u32 = SCD + 0x10;
const STATUS: u32 = SCD + 0x10c + 4 * QUEUE;
const POINTER: u32 = SCD + 0x68 + 4 * QUEUE;
const CHAIN_EXT: u32 = SCD + 0x244;
const TX_CHICKEN: u32 = 0x1e98;
const SCD_AUTO_RETRY: u32 = 1 << 1;
const CHANNEL: u32 = 0x1d00 + 32 * FIFO;
const TX_STATUS: u32 = 0x1eb0;
const TX_ERROR: u32 = 0x1eb8;
const RING: u32 = 0x19d0 + 4 * QUEUE;
const TAIL: u32 = 0x460;
// Separate, unchained Q0 mapped to the BSS voice/management FIFO.
// Never point a traffic queue at the Q4 command ring.
const MGMT_FIFO: u32 = 3;
const MGMT_CHANNEL: u32 = 0x1d00 + 32 * MGMT_FIFO;
const MGMT_RING: u32 = 0x19d0;
const MGMT_STATUS: u32 = SCD + 0x10c;
const MGMT_POINTER: u32 = SCD + 0x68;

#[repr(C, align(4096))]
pub struct ManagementRing {
    pub entries: [[u8; TFD_BYTES]; 256],
    pub command: [[u8; 256]; 8],
    // One protected data command at a time, independent of the TFD index.
    pub data: [u8; 2048],
}
const _: () = {
    assert!(offset_of!(ManagementRing, command) == 32768);
    assert!(offset_of!(ManagementRing, data) == 32768 + 2048);
    assert!(size_of::<ManagementRing>() == 9 * 4096);
};
const COEX: u8 = 0x5a;
const MEDIUM: u8 = 0x5b;
// Both stages start with coexistence and crystal trim on queue 4.
const FIRST: u8 = 2;
const PHY: u8 = 0xb0;
const CFG: u8 = 0x65;
const RESULT: u8 = 0x66;
const COMPLETE: u8 = 0x67;
const COMMAND_BYTES: usize = 4 + 2 * (2 * 20 + 4) + 4;
const TFD_BYTES: usize = 128;
const WINDOW: u32 = 64 | (64 << 16);

/// A single command backed by a full zero-initialized hardware ring.
/// Q4 runs in FIFO mode, which does not use a block-ack byte count table.
#[repr(C, align(4096))]
pub struct Memory {
    pub ring: [[u8; TFD_BYTES]; 256],
    pub command: [u8; 4096],
}
const _: () = {
    assert!(COMMAND_BYTES == 96);
    assert!(offset_of!(Memory, command) == 32768);
    assert!(size_of::<Memory>() == 9 * 4096);
};

pub trait Transport: rx::Transport {
    fn command_base(&self) -> u64;
    /// Exclusive pinned zeroed ring, or zero when no lab allocation exists.
    fn management_base(&self) -> u64 {
        0
    }
    /// Populate a Q0 entry. The caller publishes it only
    /// after a release fence and a final radio check.
    fn stage_management(
        &mut self,
        _slot: u8,
        _descriptor: [u8; 128],
        _command: &[u8],
    ) -> Result<(), Error> {
        Err(Error::CommandQueue)
    }
    fn copy_packet(&mut self, slot: usize, out: &mut [u8; 4096]);
    /// The shared command page can be overwritten only after the previous
    /// command has been acknowledged or the entire transport stopped.
    fn post_command(
        &mut self,
        index: u8,
        descriptor: [u8; TFD_BYTES],
        header: [u8; 4],
        data: &[u8],
    );
}

fn descriptor(base: u64, length: usize, scan: bool) -> Result<[u8; TFD_BYTES], Error> {
    if !(4..=4092).contains(&length)
        || base == 0
        || base % 4096 != 0
        || base > (1u64 << 36) - size_of::<Memory>() as u64
    {
        return Err(Error::CommandQueue);
    }
    let body = base + offset_of!(Memory, command) as u64;
    let mut tfd = [0; TFD_BYTES];
    // Match Intel's first transfer size for the long DVM scan. The
    // complete command is still a single pinned, page-aligned allocation.
    // The second TB continues immediately after the first, without padding.
    const FIRST_TB: usize = 20;
    let first = if scan { FIRST_TB } else { length };
    if scan && length <= FIRST_TB {
        return Err(Error::CommandQueue);
    }
    tfd[3] = if scan { 2 } else { 1 };
    for (entry, (address, bytes)) in tfd[4..16]
        .chunks_exact_mut(6)
        .zip([(body, first), (body + first as u64, length - first)])
    {
        if bytes == 0 {
            break;
        }
        entry[..4].copy_from_slice(&(address as u32).to_le_bytes());
        let hi = ((bytes as u16) << 4) | ((address >> 32) as u16);
        entry[4..].copy_from_slice(&hi.to_le_bytes());
    }
    Ok(tfd)
}

fn config(all: bool) -> [u8; COMMAND_BYTES] {
    let mut bytes = [0; COMMAND_BYTES];
    bytes[..4].copy_from_slice(&[CFG, 0, FIRST, QUEUE as u8]);
    // iwl_calib_cfg_cmd.ucd_calib_cfg.once: enable, start and send
    // results for IWL_CALIB_INIT_CFG_ALL. Leave periodic and driver
    // requests zero. Ask for the completion notification at offset 40.
    // Lab profile 4 requests all one-shot operations as in
    // iwn5000_query_calibration. Retain the documented completion flag.
    let mask: u32 = if all { u32::MAX } else { 0x5f };
    for offset in [4, 8, 12] {
        bytes[offset..offset + 4].copy_from_slice(&mask.to_le_bytes());
    }
    bytes[44..48].copy_from_slice(&1u32.to_le_bytes());
    bytes
}

pub(super) fn prph(io: &mut impl Registers, reg: u32) -> Result<u32, Error> {
    io.write(0x448, (3 << 24) | (reg & 0xfffff));
    read(io, 0x450)
}
pub(super) fn set(io: &mut impl Registers, reg: u32, value: u32) {
    io.write(0x444, (3 << 24) | (reg & 0xfffff));
    io.write(0x44c, value);
}

fn activate(io: &mut impl Registers, active: bool) -> Result<(), Error> {
    // Change the selected fields only. Other bits, e.g. bit 7 on the
    // 6300, are hardware state and need not read back as zero.
    let bits = if active { 0x18 | FIFO } else { 0x10 };
    set(io, STATUS, 0x017f0000 | bits);
    if prph(io, STATUS)? & 0x1f != bits {
        return Err(Error::CommandQueue);
    }
    Ok(())
}

fn context(io: &mut impl Registers) -> Result<u32, Error> {
    // Use the firmware-published scheduler base, only within the tested
    // board's 80 KiB data SRAM. Never accept a firmware-supplied MMIO target.
    let base = prph(io, SCD)?;
    if base & 3 != 0
        || !(0x800000..=0x814000 - 0x808).contains(&base)
        || prph(io, FACT)? != 0
        || prph(io, STATUS)? & 8 != 0
        || prph(io, SCD + 0xe8)? & (1 << QUEUE) != 0
        || prph(io, SCD + 0x248)? & (1 << QUEUE) != 0
        || prph(io, POINTER)? != 0
        || read(io, CHANNEL)? != 0
    {
        return Err(Error::CommandQueue);
    }
    let addr = base + 0x600 + 8 * QUEUE;
    io.write(MEM_WADDR, addr);
    io.write(MEM_WDATA, 0);
    io.write(MEM_WDATA, WINDOW);
    io.write(MEM_RADDR, addr);
    if read(io, MEM_RDATA)? != 0 || read(io, MEM_RDATA)? != WINDOW {
        return Err(Error::CommandQueue);
    }
    Ok(base)
}

/// Exercise only the empty scheduler with PCI mastering and the command
/// FIFO disabled. The caller must reset the controller before returning.
pub(super) fn check_empty(io: &mut impl Registers) -> Result<u32, Error> {
    let base = context(io)?;
    activate(io, true)?;
    activate(io, false)?;
    Ok(base)
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Results {
    pub slots: u16,
    pub operations: u32,
}

#[derive(Default)]
struct Notifications {
    acknowledged: bool,
    done: bool,
    results: Results,
}

impl Notifications {
    fn accept(&mut self, slot: usize, packet: &[u8; 40]) -> Result<bool, Error> {
        let len = u16::from_le_bytes([packet[0], packet[1]]) & 0x3fff;
        let seq = u16::from_le_bytes([packet[6], packet[7]]);
        if !(4..=4092).contains(&len) || packet[5] != 0 || slot >= 16 {
            return Err(Error::CalibrationReply);
        }
        match packet[4] {
            CFG if seq == ((QUEUE as u16) << 8 | u16::from(FIRST)) && !self.acknowledged => {
                self.acknowledged = true;
            }
            RESULT if seq & 0x8000 != 0 && !self.done => {
                // op, first_group, groups_num, data_valid. Only retain
                // references to complete board-specific reports. The
                // opaque body stays in its original pinned receive buffer.
                let op = packet[8];
                if len <= 8
                    || !matches!(op, 8 | 9 | 11 | 15 | 16 | 17)
                    || packet[10] == 0
                    || packet[11] != 1
                    || u16::from(packet[9]) + u16::from(packet[10]) > 256
                {
                    return Err(Error::CalibrationReply);
                }
                self.results.operations |= 1 << op;
                self.results.slots |= 1 << slot;
            }
            COMPLETE if seq & 0x8000 != 0 && !self.done && self.results.slots != 0 => {
                self.done = true;
            }
            // No other solicited reply is outstanding.
            MEDIUM if wifi_active(packet) => (),
            COEX | PHY | MEDIUM | CFG | RESULT | COMPLETE | 1 | 2 => {
                return Err(Error::CalibrationReply);
            }
            _ if seq & 0x8000 != 0 => (),
            _ => return Err(Error::CalibrationReply),
        }
        Ok(self.done && self.acknowledged)
    }
}

fn collect(io: &mut impl Transport, batch: &mut rx::Batch) -> Result<Results, Error> {
    let mut pending = Notifications::default();
    for _ in 0..20000 {
        check_status(io)?;
        while let Some((index, packet)) = batch.next(io)? {
            if pending.accept(index, &packet)? {
                check_status(io)?;
                return Ok(pending.results);
            }
            // INIT buffers are single-use. Once all are closed, more
            // polling cannot produce a missing notification.
            if index == 15 {
                return Err(Error::CalibrationFull);
            }
        }
        io.delay_us(100);
    }
    if !pending.acknowledged {
        Err(Error::CommandTimeout)
    } else if pending.results.slots == 0 {
        Err(Error::CalibrationEmpty)
    } else {
        Err(Error::CalibrationTimeout)
    }
}

// A read pointer is evidence of scheduler progress, never a firmware ACK.
// All-ones means unavailable. Only sample fixed control registers.
#[derive(Clone, Copy, Default)]
pub struct QueueTrace {
    management: bool,
    pub before: u32,
    pub after: u32,
    pub closed_before: u32,
    pub closed_after: u32,
    pub gp: u32,
    pub mailbox: u32,
    pub tx_error: u32,
    pub tx_status: u32,
    pub queue: u32,
    pub scheduler: u32,
    pub samples: u32,
    pub last_good_us: u32,
    pub last_pointer: u32,
    pub first_bad_us: u32,
    pub first_gp: u32,
    pub first_interrupt: u32,
    pub fault: u32,
    pub recovery: u32,
    pub command_bytes: u32,
    pub completed_channels: u32,
    pub posted_us: u32,
    pub dma: DmaSnapshot,
}

// Only for a failed scan. A failed register read is reported as unavailable,
// never decoded as credit, a DMA error bit, or evidence of an idle engine.
#[derive(Clone, Copy, Default)]
pub struct DmaSnapshot {
    pub elapsed: u32,
    pub fh_interrupt: u32,
    pub error: u32,
    pub status: u32,
    pub credit: u32,
    pub buffer: u32,
}

fn capture_dma(io: &mut impl Transport) {
    let elapsed = io
        .micros()
        .wrapping_sub(io.diagnostics().transport.posted_us);
    // CSR_FH_INT_STATUS is outside the peripheral window. Do not clear
    // pending interrupts, write PRPH selectors or read through a lost MAC.
    let mut snap = DmaSnapshot {
        elapsed,
        fh_interrupt: read(io, 0x010).unwrap_or(u32::MAX),
        error: u32::MAX,
        status: u32::MAX,
        credit: u32::MAX,
        buffer: u32::MAX,
    };
    if snap.fh_interrupt != u32::MAX && read(io, super::GP).is_ok_and(mac_ready) {
        for (reg, dest) in [
            (TX_ERROR, &mut snap.error),
            (TX_STATUS, &mut snap.status),
            (CHANNEL + 4, &mut snap.credit),
            (CHANNEL + 8, &mut snap.buffer),
        ] {
            let Ok(value) = read(io, reg) else { break };
            *dest = value;
        }
    }
    io.diagnostics().transport.dma = snap;
}

fn mac_ready(gp: u32) -> bool {
    let required = super::CLOCK_READY | super::MAC_ACCESS | super::INIT_DONE;
    gp & (required | super::GOING_TO_SLEEP) == required
}

pub(super) fn wait_access(io: &mut impl Registers) -> Result<(), Error> {
    for _ in 0..2000 {
        if mac_ready(read(io, super::GP)?) {
            return Ok(());
        }
        io.delay_us(5);
    }
    Err(Error::Clock)
}

pub(super) fn before_scan(io: &mut impl Transport) -> Result<(), Error> {
    wait_access(io)?;
    read(io, TX_STATUS)?;
    let before = prph(io, POINTER)?;
    let closed_before = io.closed() & 0xfff;
    io.diagnostics().transport = QueueTrace {
        before,
        after: u32::MAX,
        tx_status: u32::MAX,
        tx_error: u32::MAX,
        gp: u32::MAX,
        mailbox: u32::MAX,
        last_pointer: before,
        closed_before,
        ..Default::default()
    };
    Ok(())
}

// A working CSR clock indication alone did not guarantee usable HBUS
// access on the 8460p. Sample a direct FH register before indirect PRPH.
// Retry reads only. Never ring the command doorbell a second time.
pub(super) fn sample_scan(io: &mut impl Transport, start: u32) -> Result<(), Error> {
    for attempt in 0..=3 {
        let gp = read(io, super::GP)?;
        let interrupt = check_status(io)?;
        let mailbox = read(io, 0x54)?;
        let mut source = 3;
        let mut status = u32::MAX;
        let mut pointer = u32::MAX;
        let mut errors = u32::MAX;
        let result = (|| {
            if !mac_ready(gp) {
                return Err(Error::Clock);
            }
            source = 1;
            status = read(io, TX_STATUS)?;
            source = 4;
            errors = read(io, TX_ERROR)?;
            source = 2;
            pointer = prph(io, POINTER)?;
            Ok(())
        })();
        let elapsed = io.micros().wrapping_sub(start);
        let closed = io.closed() & 0xfff;
        let t = &mut io.diagnostics().transport;
        t.samples += 1;
        t.gp = gp;
        t.mailbox = mailbox;
        t.closed_after = closed;
        t.after = pointer;
        t.tx_error = errors;
        t.tx_status = status;
        match result {
            Ok(()) => {
                if t.fault == 0 {
                    t.last_good_us = elapsed;
                    t.last_pointer = pointer;
                } else {
                    t.recovery = 1;
                }
                return Ok(());
            }
            Err(error @ (Error::HbusTimeout | Error::Clock)) => {
                if t.fault == 0 {
                    t.first_bad_us = elapsed;
                    t.first_gp = gp;
                    t.first_interrupt = interrupt;
                    t.fault = source;
                }
                t.recovery = 0;
                if attempt == 3 {
                    // Distinguish the failed scan from any later failure
                    // to verify register restoration or DMA shutdown.
                    // A control register timeout can precede the fatal
                    // interrupt. Preserve it if the CSR now reports one.
                    check_status(io)?;
                    return Err(if error == Error::HbusTimeout {
                        Error::ScanBusLost
                    } else {
                        error
                    });
                }
                io.delay_us(50);
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

// Set up the idle scheduler before activating the command FIFO.
// FH retry accounting is a peripheral setting. A command is posted once.
#[derive(Default)]
struct ScanSettings {
    retry: Option<u32>,
    extension: Option<u32>,
}

impl ScanSettings {
    fn apply(&mut self, io: &mut impl Registers) -> Result<(), Error> {
        wait_access(io)?;
        let retry = read(io, TX_CHICKEN)?;
        if retry & SCD_AUTO_RETRY == 0 {
            self.retry = Some(retry);
            io.write(TX_CHICKEN, retry | SCD_AUTO_RETRY);
            if read(io, TX_CHICKEN)? & SCD_AUTO_RETRY == 0 {
                return Err(Error::CommandQueue);
            }
        }
        let extension = prph(io, CHAIN_EXT)?;
        if extension != 0 {
            self.extension = Some(extension);
            set(io, CHAIN_EXT, 0);
            if prph(io, CHAIN_EXT)? != 0 {
                return Err(Error::CommandQueue);
            }
        }
        Ok(())
    }

    fn restore(&self, io: &mut impl Registers) -> Result<(), Error> {
        let retry = self.retry.map_or(Ok(()), |old| {
            super::restore(io, TX_CHICKEN, SCD_AUTO_RETRY, old)
        });
        if let Some(old) = self.extension {
            set(io, CHAIN_EXT, old);
            if prph(io, CHAIN_EXT)? != old {
                return Err(Error::Restore);
            }
        }
        retry
    }
}

/// Exercise the empty management queue only after the station and rate
/// tables have been acknowledged. No descriptor or nonzero tail is posted.
pub(super) fn management_queue(io: &mut impl Transport) -> Result<(), Error> {
    let ring = io.management_base();
    let command = io.command_base();
    let rx = io.bus_address();
    let size = size_of::<ManagementRing>() as u64;
    if ring == 0
        || ring % 4096 != 0
        || ring > (1u64 << 36) - size
        || ring < command + size_of::<Memory>() as u64 && command < ring + size
        || ring < rx + size_of::<rx::RxMemory>() as u64 && rx < ring + size
    {
        return Err(Error::CommandQueue);
    }
    check_status(io)?;
    wait_access(io)?;
    let base = prph(io, SCD)?;
    if base & 3 != 0
        || !(0x800000..=0x814000 - 0x808).contains(&base)
        || prph(io, FACT)? != 1 << FIFO
        || prph(io, MGMT_STATUS)? & 8 != 0
        || prph(io, SCD + 0xe8)? & 1 != 0
        || prph(io, SCD + 0x248)? & 1 != 0
        || prph(io, MGMT_POINTER)? != 0
        || read(io, MGMT_CHANNEL)? != 0
    {
        return Err(Error::CommandQueue);
    }
    // Register the teardown obligation before the first write. Even a
    // failed enable readback must stop both channels before memory reuse.
    io.diagnostics().transport.management = true;
    let addr = base + 0x600;
    io.write(MEM_WADDR, addr);
    io.write(MEM_WDATA, 0);
    io.write(MEM_WDATA, WINDOW);
    io.write(MEM_RADDR, addr);
    if read(io, MEM_RDATA)? != 0 || read(io, MEM_RDATA)? != WINDOW {
        return Err(Error::CommandQueue);
    }
    fence(Ordering::Release);
    io.write(MGMT_RING, (ring >> 8) as u32);
    if read(io, MGMT_RING)? != (ring >> 8) as u32 {
        return Err(Error::CommandQueue);
    }
    io.write(TAIL, 0);
    set(io, MGMT_STATUS, 0x017f0000 | 0x18 | MGMT_FIFO);
    if prph(io, MGMT_STATUS)? & 31 != 0x18 | MGMT_FIFO {
        return Err(Error::CommandQueue);
    }
    io.write(MGMT_CHANNEL, 0x80000008);
    let enabled = (1 << FIFO) | (1 << MGMT_FIFO);
    set(io, FACT, enabled);
    if prph(io, FACT)? != enabled
        || read(io, MGMT_CHANNEL)? & 0xc0000008 != 0x80000008
        || prph(io, MGMT_POINTER)? != 0
    {
        return Err(Error::CommandQueue);
    }
    check_status(io).map(|_| ())
}

// One dedicated descriptor and command buffer per exchange. The second
// slot remains untouched until both authentication events are confirmed.
pub(super) fn submit_management(
    io: &mut impl Transport,
    rate: u32,
    frame: &[u8],
) -> Result<(), Error> {
    let slot = match frame {
        [0xb0, 0, ..] if frame.len() == 30 => 0u8,
        [0, 0, ..]
            if (56..=100).contains(&frame.len())
                && io.target().is_some_and(|t| {
                    t.associate && t.authentication == super::scan::Authentication::Response(0)
                }) =>
        {
            1
        }
        _ => return Err(Error::CommandQueue),
    };
    let base = io.management_base();
    if !io.diagnostics().transport.management
        || base == 0
        || base % 4096 != 0
        || base > (1u64 << 36) - size_of::<ManagementRing>() as u64
        || !io.target().is_some_and(|t| t.management_ready())
    {
        return Err(Error::CommandQueue);
    }
    stage_frame(io, base, slot, rate, frame)?;
    io.write(TAIL, u32::from(slot) + 1);
    Ok(())
}

// Only the association owner can enable these single-use Q0 slots.
// No caller-supplied frame bytes enter the lab ABI.
pub(super) fn submit_key(
    io: &mut impl Transport,
    batch: &rx::Batch,
    slot: u8,
    frame: &[u8],
) -> Result<usize, Error> {
    let base = io.management_base();
    if !(2..=5).contains(&slot)
        || !matches!(frame.len(), 131 | 153)
        || frame[..2] != [8, 1]
        || frame[24..32] != [170, 170, 3, 0, 0, 0, 136, 142]
        || !io.diagnostics().transport.management
        || base == 0
        || base % 4096 != 0
        || base > (1u64 << 36) - size_of::<ManagementRing>() as u64
        || !io.target().is_some_and(|t| {
            t.key_tx
                && t.management_ready()
                && t.first
                    .as_ref()
                    .is_some_and(|ap| ap.bssid == frame[4..10] && ap.bssid == frame[16..22])
        })
    {
        return Err(Error::CommandQueue);
    }
    stage_frame(io, base, slot, 0, frame)?;
    // RX descriptors already closed cannot acknowledge this TX. Keep
    // them visible to the normal validation loop, including stale replies.
    let pending = batch.pending(io)?;
    io.write(TAIL, u32::from(slot) + 1);
    Ok(pending)
}

// Only the retained peer can supply a sealed data frame. Slots advance
// modulo 256 while the single command area is reused after completion.
pub(super) fn submit_data(
    io: &mut impl Transport,
    batch: &rx::Batch,
    slot: u8,
    frame: &[u8],
) -> Result<usize, Error> {
    let base = io.management_base();
    if !(49..=1548).contains(&frame.len())
        || frame[..2] != [8, 0x41]
        || !io.diagnostics().transport.management
        || base == 0
        || base % 4096 != 0
        || base > (1u64 << 36) - size_of::<ManagementRing>() as u64
    {
        return Err(Error::CommandQueue);
    }
    stage_frame(io, base, slot, 0, frame)?;
    // No earlier TX is outstanding. Account for RX notifications that
    // closed during staging before accepting a completion for this slot.
    let pending = batch.pending(io)?;
    io.write(TAIL, u32::from(slot.wrapping_add(1)));
    Ok(pending)
}

fn stage_frame(
    io: &mut impl Transport,
    base: u64,
    slot: u8,
    rate: u32,
    frame: &[u8],
) -> Result<(), Error> {
    let protected = frame.starts_with(&[8, 0x41]);
    let body = if protected {
        base + offset_of!(ManagementRing, data) as u64
    } else {
        base + offset_of!(ManagementRing, command) as u64 + u64::from(slot) * 256
    };
    let mut buf = [0; 60 + 1548];
    let cmd = &mut buf[..60 + frame.len()];
    cmd[0] = 0x1c;
    cmd[2] = slot;
    cmd[4..6].copy_from_slice(&(frame.len() as u16).to_le_bytes());
    // Request ACK and hardware sequence number. Fix the selected basic
    // rate and chain A. The destination AP is station zero.
    // Non-QoS data uses station zero's acknowledged retry table.
    let flags = if protected || slot >= 2 {
        0x2018u32
    } else {
        0x2008
    };
    cmd[8..12].copy_from_slice(&flags.to_le_bytes());
    cmd[16..20].copy_from_slice(&rate.to_le_bytes());
    cmd[44..48].fill(0xff);
    let scratch = body + 12;
    cmd[48..52].copy_from_slice(&(scratch as u32).to_le_bytes());
    cmd[52] = (scratch >> 32) as u8;
    cmd[53..56].copy_from_slice(&[1, 1, 8]);
    cmd[56] = match slot {
        _ if protected => 0,
        0 => 2,
        1 => 3,
        _ => 0,
    };
    cmd[60..].copy_from_slice(frame);
    // Keep the scratch writeback inside TB0. TB1 finishes the command
    // and MAC header on a word boundary. TB2 carries the frame body.
    let mut tfd = [0; 128];
    tfd[3] = 3;
    for (field, (offset, len)) in
        tfd[4..22]
            .chunks_exact_mut(6)
            .zip([(0, 20u16), (20, 64), (84, frame.len() as u16 - 24)])
    {
        let addr = body + offset;
        field[..4].copy_from_slice(&(addr as u32).to_le_bytes());
        field[4..].copy_from_slice(&((len << 4) | ((addr >> 32) as u16)).to_le_bytes());
    }
    wait_access(io)?;
    if prph(io, MGMT_POINTER)? != u32::from(slot)
        || read(io, MGMT_RING)? != (base >> 8) as u32
        || prph(io, MGMT_STATUS)? & 31 != (0x18 | MGMT_FIFO)
    {
        return Err(Error::CommandQueue);
    }
    io.stage_management(slot, tfd, cmd)?;
    fence(Ordering::Release);
    check_status(io)?;
    Ok(())
}

fn stop(
    io: &mut impl Transport,
    stage: super::Stage,
    settings: &ScanSettings,
) -> Result<(), Error> {
    // At runtime the firmware may still be scheduling receive work.
    // Hold its processor in reset before removing the scheduler feed,
    // as in iwn_hw_stop. Keep the final full reset after DMA revocation.
    let management = io.diagnostics().transport.management;
    let mut management_stopped = !management;
    let mut halt = false;
    if stage == super::Stage::Runtime {
        io.write(super::RESET, super::NEVO_RESET);
        halt = wait(io, super::RESET, super::NEVO_RESET, 2000, Error::Quiesce).is_err();
    }
    // The processor hold can precede usable peripheral-register access.
    // Wait for both readbacks. Never turn a persistent mismatch into success.
    let mut queue = u32::MAX;
    let mut scheduler = u32::MAX;
    // A held processor may restore bus access. Require fresh reads
    // before touching the scheduler, even if the CSR still looks ready.
    let mut access = wait_access(io);
    if access.is_ok() {
        for attempt in 0..=3 {
            access = read(io, TX_STATUS).and_then(|_| prph(io, FACT)).map(|_| ());
            if access != Err(Error::HbusTimeout) || attempt == 3 {
                break;
            }
            io.delay_us(50);
            access = wait_access(io);
            if access.is_err() {
                break;
            }
        }
    }
    let idle = if access.is_ok() {
        set(io, FACT, 0);
        io.write(CHANNEL, 0);
        let mut idle = 1 << (16 + FIFO);
        if management {
            io.write(MGMT_CHANNEL, 0);
            idle |= 1 << (16 + MGMT_FIFO);
        }
        wait(io, TX_STATUS, idle, 2000, Error::Quiesce)
    } else {
        Err(Error::Quiesce)
    };
    if access.is_ok() && wait_access(io).is_ok() {
        set(io, STATUS, 0x017f0000 | 0x10);
        if management {
            set(io, MGMT_STATUS, 0x017f0000 | 0x10);
        }
        for _ in 0..2000 {
            if !read(io, super::GP).is_ok_and(mac_ready) {
                break;
            }
            queue = prph(io, STATUS).unwrap_or(u32::MAX);
            scheduler = prph(io, FACT).unwrap_or(u32::MAX);
            if management {
                management_stopped = prph(io, MGMT_STATUS).is_ok_and(|v| v & 31 == 0x10);
            }
            if management_stopped && queue & 0x1f == 0x10 && scheduler == 0 {
                break;
            }
            if queue == u32::MAX || scheduler == u32::MAX {
                break;
            }
            io.delay_us(5);
        }
    }
    let t = &mut io.diagnostics().transport;
    if t.fault != 0
        && t.recovery == 0
        && !halt
        && idle.is_ok()
        && queue & 0x1f == 0x10
        && scheduler == 0
    {
        t.recovery = 2;
    }
    t.queue = queue;
    t.scheduler = scheduler;
    let status = &mut io.diagnostics().stop;
    status.halt = halt;
    status.tx = idle.is_err();
    status.queue = !management_stopped || queue & 0x1f != 0x10;
    status.scheduler = scheduler != 0;
    if status.halt || status.tx || status.queue || status.scheduler {
        return Err(Error::Quiesce);
    }
    settings.restore(io)
}

// Wi-Fi ownership can be reported separately from the coexistence
// command reply. It never satisfies a command or calibration wait.
fn wifi_active(packet: &[u8]) -> bool {
    let len = u16::from_le_bytes([packet[0], packet[1]]) & 0x3fff;
    packet[4] == MEDIUM
        && packet[5] == 0
        && packet[7] & 0x80 != 0
        && len == 12
        && packet[8] & 7 == 1
}

// A temperature notification (DVM 0x62) may already be queued between
// two commands. Its opaque payload is neither a reply nor a scan result.
pub(super) fn background(packet: &[u8]) -> bool {
    if packet.len() < 8 {
        return false;
    }
    let len = u16::from_le_bytes([packet[0], packet[1]]) & 0x3fff;
    packet[4] == 0x62 && packet[5] == 0 && packet[7] & 0x80 != 0 && (4..=4092).contains(&len)
        || (packet.len() >= 16 && wifi_active(packet))
}

fn pending_reply(io: &mut impl Transport, batch: &mut rx::Batch) -> Result<bool, Error> {
    while let Some((_, packet)) = batch.next(io)? {
        if !background(&packet) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn with_queue<R: Transport, T>(
    io: &mut R,
    batch: &mut rx::Batch,
    crystal: [u8; 2],
    stage: super::Stage,
    scanning: bool,
    handoff: Option<&mut Option<(super::scan::Peer, ScanSettings)>>,
    run: impl FnOnce(&mut R, &mut rx::Batch) -> Result<T, Error>,
) -> Result<T, Error> {
    let base = io.command_base();
    descriptor(base, COMMAND_BYTES, false)?;
    check_status(io)?;
    context(io)?;
    if pending_reply(io, batch)? {
        return Err(Error::CalibrationReply);
    }
    io.write(RING, (base >> 8) as u32);
    if read(io, RING)? != (base >> 8) as u32 {
        return Err(Error::CommandQueue);
    }
    io.write(TAIL, QUEUE << 8);
    let mut settings = ScanSettings::default();
    let result = (|| {
        if scanning {
            settings.apply(io)?;
        }
        activate(io, true)?;
        io.write(CHANNEL, 0x80000008);
        set(io, FACT, 1 << FIFO);
        if prph(io, FACT)? != 1 << FIFO || read(io, CHANNEL)? & 0xc0000008 != 0x80000008 {
            return Err(Error::CommandQueue);
        }
        check_status(io)?;
        // The 6300 has no WiMAX radio. Explicitly disable arbitration,
        // then load this board's oscillator trim after each firmware reset.
        // See the OpenBSD iwn post-ALIVE sequence in DESIGN-REFERENCES.txt.
        let trim = [15, 0, 1, 1, crystal[0], crystal[1], 0, 0];
        for (index, id, body) in [(0, COEX, &[0u8; 4 + 16 * 4][..]), (1, PHY, &trim[..])] {
            if pending_reply(io, batch)? {
                return Err(Error::CalibrationReply);
            }
            submit(io, index, id, body)?;
            match reply(io, batch, index, id) {
                Err(
                    Error::ReplayTimeout(_) | Error::ReplayReply(_) | Error::ReplayStatus(_, _),
                ) => {
                    return Err(if id == COEX {
                        Error::Coexistence
                    } else {
                        Error::Crystal
                    });
                }
                result => result?,
            }
        }
        run(io, batch)
    })();
    if io.diagnostics().scan.submitted
        && matches!(&result,
            Err(Error::Interrupt(bits)) if bits & (1 << 29) != 0
        )
    {
        capture_dma(io);
    }
    batch.record(io, &result);
    if io.diagnostics().scan.submitted {
        let closed = io.closed() & 0xfff;
        io.diagnostics().transport.closed_after = closed;
    }
    if result.is_ok()
        && stage == super::Stage::Runtime
        && !scanning
        && let Some(handoff) = handoff
        && let Some(peer) = io.target().and_then(|target| target.peer.take())
    {
        *handoff = Some((peer, settings));
        return result;
    }
    stop(io, stage, &settings).and(result)
}

// Always post in ascending sequence order, with at most one outstanding
// command. No slot is recycled within a stage.
pub(super) fn submit(io: &mut impl Transport, index: u8, id: u8, data: &[u8]) -> Result<(), Error> {
    // At most 13 tuning pairs per pass. No descriptor is reused, even
    // with all eleven replay records. Keep the original cap on other paths.
    let limit = if io.listen_band().is_some() {
        // An explicit station test can retune once and add two stations.
        let extra = match io.target() {
            Some(t) if t.wait_key => 9, // link, timing, associated RXON and TX limit
            Some(t) if t.link_requested() => 6, // also two link quality tables
            Some(t) if t.station_requested() => 4,
            _ => 0,
        };
        2 + 11 + 1 + 2 * 13 + extra
    } else {
        2 + 11 + 3 + 3
    };
    if index >= limit || data.len() > 4088 {
        return Err(Error::CommandQueue);
    }
    let tfd = descriptor(io.command_base(), data.len() + 4, id == super::scan::SCAN)?;
    io.post_command(index, tfd, [id, 0, index, QUEUE as u8], data);
    fence(Ordering::Release);
    check_status(io)?;
    io.write(TAIL, (QUEUE << 8) | (u32::from(index) + 1));
    Ok(())
}

fn request(
    io: &mut impl Transport,
    batch: &mut rx::Batch,
    crystal: [u8; 2],
) -> Result<Results, Error> {
    with_queue(
        io,
        batch,
        crystal,
        super::Stage::Init,
        false,
        None,
        |io, batch| {
            if pending_reply(io, batch)? {
                return Err(Error::CalibrationReply);
            }
            let all = matches!(io.profile(), super::lab::Profile::Calibration(_));
            submit(io, FIRST, CFG, &config(all)[4..])?;
            collect(io, batch)
        },
    )
}

fn reply(io: &mut impl Transport, batch: &mut rx::Batch, index: u8, id: u8) -> Result<(), Error> {
    for _ in 0..2000 {
        check_status(io)?;
        while let Some((_, packet)) = batch.next(io)? {
            let len = u16::from_le_bytes([packet[0], packet[1]]) & 0x3fff;
            if !(4..=4092).contains(&len)
                || packet[5] != 0
                || (packet[4] == MEDIUM && !wifi_active(&packet))
                || matches!(packet[4], 1 | 2 | CFG | RESULT | COMPLETE)
            {
                return Err(Error::ReplayReply(index));
            }
            if !matches!(packet[4], COEX | PHY) && packet[7] & 0x80 != 0 {
                continue;
            }
            if packet[4] != id
                || packet[6] != index
                || packet[7] != QUEUE as u8
                || !matches!(len, 4 | 8)
            {
                return Err(Error::ReplayReply(index));
            }
            // Treat a nonzero generic status as unconfirmed. Its precise
            // meaning is firmware-specific. Never advance on an unknown code.
            if len == 8 {
                let status = u32::from_le_bytes(packet[8..12].try_into().unwrap());
                if status != 0 {
                    return Err(Error::ReplayStatus(index, status));
                }
            }
            check_status(io)?;
            return Ok(());
        }
        io.delay_us(100);
    }
    Err(Error::ReplayTimeout(index))
}

pub type Records = [[u8; 4096]; 16];

/// Revalidate every retained INIT packet before starting the runtime.
/// Exclude the FH length/flags and notification header. The PHY calibration
/// header and the opaque result bytes are preserved exactly, in arrival order.
fn payloads<'a>(records: &'a Records, results: Results) -> Result<[&'a [u8]; 16], Error> {
    let mut pending = Notifications::default();
    let mut payloads = [&[][..]; 16];
    // Sixteen slots minus ALIVE, two setup replies, CFG and COMPLETE.
    if results.slots == 0 || results.slots.count_ones() > 11 {
        return Err(Error::CalibrationReply);
    }
    for (out, slot) in (0..records.len())
        .filter(|slot| results.slots & (1 << slot) != 0)
        .enumerate()
    {
        let frame = &records[slot];
        if frame[4] != RESULT {
            return Err(Error::CalibrationReply);
        }
        pending.accept(slot, frame[..40].try_into().unwrap())?;
        let length = usize::from(u16::from_le_bytes([frame[0], frame[1]]) & 0x3fff);
        payloads[out] = &frame[8..4 + length];
    }
    if pending.results != results {
        return Err(Error::CalibrationReply);
    }
    Ok(payloads)
}

/// The caller retains the quiesced INIT batch while a separate RX ring
/// receives runtime replies. Only a full set of ACKs qualifies.
pub fn replay(
    io: &mut impl Transport,
    image: &Image<'_>,
    records: &Records,
    results: Results,
    crystal: [u8; 2],
    scan: Option<(&super::Channels, [u8; 6])>,
) -> Result<Option<super::scan::Networks>, Error> {
    replay_inner(io, image, records, results, crystal, scan, None)
}

/// Only the kernel network owner supplies Ethernet traffic. One packet
/// may be outstanding. A completion retires it even on a failed ACK.
pub trait Endpoint {
    fn receive(&mut self, ethernet: &[u8]);
    fn next_frame(&mut self) -> Option<&[u8]>;
    fn completed(&mut self, success: bool);
}

/// The caller must exclusively retain all pinned allocations and stop
/// this link before resetting the controller or reusing its rings.
#[must_use]
pub struct Link {
    running: rx::Running,
    peer: super::scan::Peer,
    settings: ScanSettings,
}

impl Link {
    pub fn status(&self) -> (u16, u8, u32, u32, u32) {
        (
            self.peer.aid,
            self.peer.channel(),
            self.peer.beacons,
            self.peer.accepted,
            self.peer.dropped,
        )
    }

    /// The stopped desktop services at most one RX window per scheduler
    /// turn. Never wait here for traffic or for a device interrupt.
    pub fn poll(&mut self, io: &mut impl Transport) -> Result<(), Error> {
        self.service(io, None)
    }

    pub fn service(
        &mut self,
        io: &mut impl Transport,
        mut endpoint: Option<&mut dyn Endpoint>,
    ) -> Result<(), Error> {
        let result = self.drain(io, &mut endpoint);
        self.running.batch.record(io, &result);
        result
    }

    fn drain(
        &mut self,
        io: &mut impl Transport,
        endpoint: &mut Option<&mut dyn Endpoint>,
    ) -> Result<(), Error> {
        check_status(io)?;
        let now = io.micros();
        if self.peer.expired(now) {
            return Err(Error::Radio);
        }
        let mut packet = [0; 4096];
        for _ in 0..16 {
            let Some(len) = self.running.batch.receive_packet(io, &mut packet)? else {
                break;
            };
            self.peer.receive(&packet[..4 + len], now, endpoint)?;
        }
        if let Some(net) = endpoint {
            self.peer.transmit(io, &self.running.batch, *net)?;
        }
        Ok(())
    }

    pub fn stop(self, io: &mut impl Transport) -> Result<(), Error> {
        // Always drain RX and revoke PCI DMA, even on a Q0/Q4 failure.
        let queues = stop(io, super::Stage::Runtime, &self.settings);
        self.running.stop(io).and(queues)
    }
}

pub fn replay_with_link(
    io: &mut impl Transport,
    image: &Image<'_>,
    records: &Records,
    results: Results,
    crystal: [u8; 2],
    scan: Option<(&super::Channels, [u8; 6])>,
    link: &mut Option<Link>,
) -> Result<Option<super::scan::Networks>, Error> {
    if link.is_some() {
        return Err(Error::Busy);
    }
    replay_inner(io, image, records, results, crystal, scan, Some(link))
}

fn replay_inner(
    io: &mut impl Transport,
    image: &Image<'_>,
    records: &Records,
    results: Results,
    crystal: [u8; 2],
    scan: Option<(&super::Channels, [u8; 6])>,
    link: Option<&mut Option<Link>>,
) -> Result<Option<super::scan::Networks>, Error> {
    let payloads = payloads(records, results)?;
    // Direct tuning uses the same link settings as the receiver-only test.
    let listen = io.listen_band();
    let scanning = scan.is_some() && !io.setup_only() && listen.is_none();
    super::with_scan_link(io, scanning, |io| {
        let mut running = rx::Running::start(io, image, super::Stage::Runtime, scanning)?;
        let mut held = None;
        let result = with_queue(
            io,
            &mut running.batch,
            crystal,
            super::Stage::Runtime,
            scanning,
            link.as_ref().map(|_| &mut held),
            |io, batch| {
                for (index, data) in payloads.iter().take_while(|d| !d.is_empty()).enumerate() {
                    let index = FIRST + index as u8;
                    // A reply already present before publication cannot match.
                    if pending_reply(io, batch)? {
                        return Err(Error::ReplayReply(index));
                    }
                    check_status(io)?;
                    submit(io, index, PHY, data)?;
                    reply(io, batch, index, PHY)?;
                }
                if let Some(band) = listen {
                    let (channels, mac) = scan.ok_or(Error::ReceiverConfig)?;
                    return super::scan::listen(
                        io,
                        batch,
                        channels,
                        mac,
                        FIRST + results.slots.count_ones() as u8,
                        band,
                    )
                    .map(Some);
                }
                if io.setup_only() {
                    let (channels, mac) = scan.ok_or(Error::ReceiverConfig)?;
                    super::scan::configure(
                        io,
                        batch,
                        channels,
                        mac,
                        FIRST + results.slots.count_ones() as u8,
                    )?;
                    return Ok(None);
                }
                scan.map(|(channels, mac)| {
                    super::scan::discover(
                        io,
                        batch,
                        channels,
                        mac,
                        FIRST + results.slots.count_ones() as u8,
                    )
                })
                .transpose()
            },
        );
        running.batch.record(io, &result);
        if let (Some(destination), Some((peer, settings))) = (link, held) {
            *destination = Some(Link {
                running,
                peer,
                settings,
            });
            return result;
        }
        running.stop(io).and(result)
    })
}

/// Return the slots holding device results only after both DMA engines
/// have stopped. Runtime firmware replay is a separate operation.
pub fn probe(
    io: &mut impl Transport,
    image: &Image<'_>,
    crystal: [u8; 2],
) -> Result<Results, Error> {
    rx::with_alive(io, image, super::Stage::Init, false, |io, batch| {
        request(io, batch, crystal)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unsolicited_telemetry_can_cross_a_command_boundary() {
        let mut frame = [8, 0, 0, 0, 0x62, 0, 0, 128, 0, 0, 0, 0];
        assert!(background(&frame));
        for (i, v) in [(0, 3), (4, 0xb0), (4, 0x80), (5, 1), (7, 4)] {
            let mut bad = frame;
            bad[i] = v;
            assert!(!background(&bad));
        }
        frame[4] = MEDIUM;
        frame[0] = 12;
        assert!(!background(&frame));
        assert!(!background(&frame[..7]));
    }

    #[test]
    fn one_buffer_tfd_encodes_the_full_36_bit_address_and_no_unrequested_commands() {
        for base in [0, 1, 1 << 36, (1 << 36) - 4096, u64::MAX] {
            assert_eq!(
                descriptor(base, COMMAND_BYTES, false),
                Err(Error::CommandQueue)
            );
        }
        let d = descriptor(0xa_1234_0000, COMMAND_BYTES, false).unwrap();
        assert_eq!(&d[..10], &[0, 0, 0, 1, 0, 128, 0x34, 0x12, 0x0a, 6]);
        assert!(d[10..].iter().all(|v| *v == 0));
        let mut expected = [0; 96];
        expected[0] = 0x65;
        expected[2] = 2;
        expected[3] = 4;
        for i in [4, 8, 12] {
            expected[i] = 95;
        }
        expected[44] = 1;
        assert_eq!(config(false), expected);
        expected[4..16].fill(0xff);
        assert_eq!(config(true), expected);
    }

    #[test]
    fn scan_tfd_covers_each_command_byte_once_within_the_pinned_page() {
        let base = (1u64 << 36) - size_of::<Memory>() as u64;
        for len in [0, 4, 20, 4093, usize::MAX] {
            assert_eq!(descriptor(base, len, true), Err(Error::CommandQueue));
        }
        for len in [780, 924, 1056, 1272, 4092] {
            let d = descriptor(base, len, true).unwrap();
            assert_eq!(d[3], 2);
            let mut cursor = base + 32768;
            for (tb, expected) in d[4..16].chunks_exact(6).zip([20, len - 20]) {
                let hi = u16::from_le_bytes(tb[4..].try_into().unwrap());
                let addr = u64::from(u32::from_le_bytes(tb[..4].try_into().unwrap()))
                    | (u64::from(hi & 15) << 32);
                assert_eq!(addr, cursor);
                assert_eq!(usize::from(hi >> 4), expected);
                cursor += expected as u64;
            }
            assert_eq!(cursor, base + 32768 + len as u64);
            assert!(d[16..].iter().all(|&b| b == 0));
        }
    }

    fn packet(id: u8) -> [u8; 40] {
        let mut p = [0; 40];
        p[0] = 4;
        p[4] = id;
        if id == CFG {
            p[6] = 2;
        }
        p[7] = if id == CFG { 4 } else { 128 };
        if id == RESULT {
            p[0] = 12;
            p[8..12].copy_from_slice(&[11, 0, 1, 1]);
        }
        p
    }

    #[test]
    fn records_require_valid_group_headers_and_nonempty_bodies() {
        for (index, value) in [
            (0, 8),
            (1, 0x10),
            (5, 1),
            (7, 4),
            (8, 255),
            (10, 0),
            (11, 0),
            (11, 2),
        ] {
            let mut p = packet(RESULT);
            p[index] = value;
            assert_eq!(
                Notifications::default().accept(0, &p),
                Err(Error::CalibrationReply)
            );
        }
        let mut p = packet(RESULT);
        p[9] = 255;
        p[10] = 2;
        assert_eq!(
            Notifications::default().accept(1, &p),
            Err(Error::CalibrationReply)
        );
        assert_eq!(
            Notifications::default().accept(16, &packet(RESULT)),
            Err(Error::CalibrationReply)
        );
    }

    #[test]
    fn medium_change_is_never_an_acknowledgement() {
        let mut n = Notifications::default();
        let mut medium = packet(MEDIUM);
        medium[0] = 12;
        medium[8] = 9;
        assert_eq!(n.accept(3, &medium), Ok(false));
        assert!(!n.acknowledged && !n.done);
        for (i, v) in [(0, 4), (5, 1), (7, 4), (8, 0), (8, 2)] {
            let mut bad = medium;
            bad[i] = v;
            assert_eq!(n.accept(3, &bad), Err(Error::CalibrationReply));
        }
    }

    #[test]
    fn require_reply_records_and_completion_including_late_command_ack() {
        let mut n = Notifications::default();
        assert_eq!(n.accept(0, &packet(COMPLETE)), Err(Error::CalibrationReply));
        assert_eq!(n.accept(1, &packet(RESULT)), Ok(false));
        let mut second = packet(RESULT);
        second[8] = 16;
        assert_eq!(n.accept(2, &second), Ok(false));
        assert_eq!(n.accept(3, &packet(COMPLETE)), Ok(false));
        assert_eq!(n.accept(4, &packet(CFG)), Ok(true));
        assert_eq!(
            n.results,
            Results {
                slots: 6,
                operations: (1 << 11) | (1 << 16)
            }
        );
        for kind in [CFG, RESULT, COMPLETE] {
            assert_eq!(n.accept(5, &packet(kind)), Err(Error::CalibrationReply));
        }
    }
}
