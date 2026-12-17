//! Intel 6000 series CSR and shadow OTP protocol for the 6300.
//! See DESIGN-REFERENCES.txt for interface declarations and licensing.
//! The caller owns an idle PCI function with bus mastering disabled.
#[path = "iwl6300/calibration.rs"]
pub mod calibration;
#[path = "iwl6300/lab.rs"]
pub mod lab;
#[path = "iwl6300/rx.rs"]
pub mod rx;
#[path = "iwl6300/scan.rs"]
pub mod scan;

use deados_protection::digest::{Digest, SHA256};

const IF_CONFIG: u32 = 0x000;
const RESET: u32 = 0x020;
const NEVO_RESET: u32 = 1;
const MAC_ACCESS: u32 = 1 << 3;
const GOING_TO_SLEEP: u32 = 1 << 4;
const GP: u32 = 0x024;
const HW_REV: u32 = 0x028;
const EEPROM: u32 = 0x02c;
const EEPROM_GP: u32 = 0x030;
const OTP_GP: u32 = 0x034;

const NIC_READY: u32 = 1 << 22;
const EEPROM_SEM: u32 = 1 << 21;
const CLOCK_READY: u32 = 1;
const INIT_DONE: u32 = 1 << 2;
const RADIO_ALLOWED: u32 = 1 << 27;
const OTP_SELECTED: u32 = 1 << 16;
const OTP_RELATIVE: u32 = 1 << 17;
const ECC_CORRECTED: u32 = 1 << 20;
const ECC_FATAL: u32 = 1 << 21;
pub const WORDS: usize = 1024;

pub trait Registers {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
    fn delay_us(&self, us: u32);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Removed,
    HbusTimeout,
    ScanBusLost,
    Revision,
    Busy,
    NicReady,
    Clock,
    Signature,
    Semaphore,
    Timeout,
    Ecc,
    Identity,
    Layout,
    Mac,
    Radio,
    Restore,
    ProcessorRunning,
    Blocked,
    Interrupt(u32),
    StartupTimeout(u32),
    StaleInterrupt,
    Queue,
    Reply,
    CommandQueue,
    CommandTimeout,
    CalibrationReply,
    CalibrationTimeout,
    CalibrationEmpty,
    CalibrationFull,
    Coexistence,
    Crystal,
    ReceiverConfig,
    ReceiverPending(u8),
    ReceiverSetup,
    ReplayReply(u8),
    ReplayStatus(u8, u32),
    ReplayTimeout(u8),
    ScanReply(u8),
    ScanTimeout(u8),
    Quiesce,
    Verify,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Board {
    pub mac: [u8; 6],
    pub version: u16,
    pub calibration: u8,
    pub crystal: Option<[u8; 2]>,
    pub radio: u16,
    pub channels: Channels,
}

/// The first five 20 MHz tables from the Intel 6000 regulatory block.
/// Channel numbers overlap across bands. Keep the band even when a board
/// has no valid entries in one table. See if_iwnreg.h and its license in
/// licenses/iwl6300/INTERFACES.txt.
const TABLES: [(usize, &[u8]); 5] = [
    (4, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]),
    (
        0x13,
        &[183, 184, 185, 187, 188, 189, 192, 196, 7, 8, 11, 12, 16],
    ),
    (0x21, &[34, 36, 38, 40, 42, 44, 46, 48, 52, 56, 60, 64]),
    (
        0x2e,
        &[100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140],
    ),
    (0x3a, &[145, 149, 153, 157, 161, 165]),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    pub number: u8,
    pub band_5g: bool,
    pub passive_only: bool,
    pub radar: bool,
    pub max_dbm: i8,
    pub enhanced_half_dbm: u8,
}

/// Only NVM restrictions are represented here. No entry grants permission
/// to transmit. A passive receiver must also obey local regulatory limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channels {
    legacy: [u16; 0x40],
    enhanced: [u8; 0x40],
    // Minimum of applicable 20 MHz 2.4 GHz chain A records per channel.
    // The discovery summary uses a maximum across chains, unsuitable for TX.
    chain_a: [Option<i8>; 11],
}

impl Channels {
    fn new(legacy: [u16; 0x40]) -> Self {
        Self {
            legacy,
            enhanced: [0; 0x40],
            chain_a: [None; 11],
        }
    }

    // Intel 6000 enhanced power records supplement the legacy channel
    // table. Both links and the indirect size are in 16-bit words.
    // Accept only whole records inside this board's regulatory section.
    fn read_enhanced(&mut self, words: &[u16; WORDS], reg: usize, cal: usize) {
        let start = usize::from(words[0x6a]);
        let size = usize::from(words[0x6b]);
        // An absent optional table leaves the legacy limit in effect.
        // Never silently fall back to it when advertised bounds are invalid.
        if start == 0 && size == 0 {
            return;
        }
        self.chain_a.fill(Some(0));
        let region = reg + self.legacy.len()..cal;
        if !region.contains(&size) || !region.contains(&start) {
            return;
        }
        let count = usize::from(words[size]);
        if count % 4 != 0 || count > cal - start || (start..start + count).contains(&size) {
            return;
        }
        if count == 0 {
            return;
        }
        self.chain_a.fill(None);
        for entry in words[start..start + count].chunks_exact(4) {
            let [flags, channel] = entry[0].to_le_bytes();
            // Valid 20 MHz station record. Never add channels or change
            // passive-only or radar flags based on a power record.
            if flags & (1 | 8 | 16) != 1 {
                continue;
            }
            let [a, b] = entry[1].to_le_bytes();
            let [c, _delta] = entry[2].to_le_bytes();
            if flags & 2 == 0 {
                for (i, cap) in self.chain_a.iter_mut().enumerate() {
                    if channel == 0 || usize::from(channel) == i + 1 {
                        *cap = Some(cap.unwrap_or(i8::MAX).min(a as i8));
                    }
                }
            }
            let [_mimo2, mimo3] = entry[3].to_le_bytes();
            // This board has all three chains. Power fields are signed
            // half-dBm. Zero marks no positive limit in our summary.
            let limit = [a, b, c, mimo3]
                .into_iter()
                .map(|v| v as i8)
                .fold(0, i8::max) as u8;
            for (band, &(offset, numbers)) in TABLES.iter().enumerate() {
                if (band != 0) != (flags & 2 != 0) {
                    continue;
                }
                for (i, &number) in numbers.iter().enumerate() {
                    if channel == 0 || channel == number {
                        let value = &mut self.enhanced[offset + i];
                        *value = (*value).max(limit);
                    }
                }
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Channel> + '_ {
        TABLES
            .iter()
            .enumerate()
            .flat_map(move |(band, &(offset, numbers))| {
                numbers
                    .iter()
                    .enumerate()
                    .filter_map(move |(index, &number)| {
                        // iwn_eeprom_chan has a flags byte and a signed dBm limit.
                        let [flags, power] = self.legacy[offset + index].to_le_bytes();
                        (flags & 1 != 0).then_some(Channel {
                            number,
                            band_5g: band != 0,
                            passive_only: flags & 8 == 0,
                            radar: flags & 16 != 0,
                            max_dbm: power as i8,
                            enhanced_half_dbm: self.enhanced[offset + index],
                        })
                    })
            })
    }

    // A conservative lab ceiling in half-dBm. Never infer permission
    // from the passive profile or a different chain's power limit.
    fn auth_limit(&self, number: u8) -> Option<u8> {
        let cap = self.chain_a.get(usize::from(number.checked_sub(1)?))?;
        let home = self.iter().find(|c| !c.band_5g && c.number == number)?;
        if home.passive_only || home.radar || home.max_dbm <= 0 {
            return None;
        }
        let limit = cap.unwrap_or(2).min(2);
        (limit > 0).then_some(limit as u8)
    }

    pub fn counts(&self) -> (u8, u8) {
        let mut counts = (0, 0);
        for channel in self.iter() {
            if channel.band_5g {
                counts.1 += 1;
            } else {
                counts.0 += 1;
            }
        }
        counts
    }
}

pub fn decode(words: &[u16; WORDS]) -> Result<Board, Error> {
    if words[7..11] != [0x8086, 0x4238, 0x8086, 0x1111] {
        return Err(Error::Identity);
    }
    let mut mac = [0; 6];
    for (out, word) in mac.chunks_exact_mut(2).zip(&words[0x15..0x18]) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    if mac == [0; 6] || mac[0] & 1 != 0 {
        return Err(Error::Mac);
    }
    let version = words[0x44];
    let radio = words[0x48];
    if radio & 0xff00 != 0x7700 {
        return Err(Error::Radio);
    }
    // Both indirect links and band offsets are word addresses. Count
    // valid 20 MHz records only. Validity does not authorize transmission.
    let reg = usize::from(words[0x66]);
    let cal = usize::from(words[0x67]);
    if version != 0x43a || reg < 0x68 || reg + 0x40 > cal || cal >= WORDS {
        return Err(Error::Layout);
    }
    let calibration = words[cal] as u8;
    // Intel 5000/6000 crystal trim is a pair of words relative to
    // the calibration link. The PHY command uses their low octets.
    // Keep the board inventory if only the trim tail falls outside
    // the shadow. Calibration still requires both factory words.
    let crystal = words
        .get(cal + 0x128..=cal + 0x129)
        .map(|w| [w[0] as u8, w[1] as u8]);
    let mut channels = Channels::new(core::array::from_fn(|i| words[reg + i]));
    channels.read_enhanced(words, reg, cal);
    if matches!(calibration, 0 | 255) || channels.iter().next().is_none() {
        return Err(Error::Layout);
    }
    Ok(Board {
        mac,
        version,
        calibration,
        crystal,
        radio,
        channels,
    })
}

// Intel iwl-prph.h HBUS_TIMEOUT. It includes both FH idle bits.
// Check before masking any control register or using a read-modify-write.
const HBUS_TIMEOUT: u32 = 0xa5a5a5a1;
// The 8460p also returned this pattern across unrelated FH and PRPH
// registers on a DMA fault. Reject it as an unusable read. The name in
// newer Intel headers does not establish which 6300 unit timed out.
const WMAL_TIMEOUT: u32 = 0xa5a5a5a2;

fn read(io: &mut impl Registers, offset: u32) -> Result<u32, Error> {
    match io.read(offset) {
        u32::MAX => Err(Error::Removed),
        HBUS_TIMEOUT | WMAL_TIMEOUT => Err(Error::HbusTimeout),
        value => Ok(value),
    }
}

fn wait(
    io: &mut impl Registers,
    offset: u32,
    mask: u32,
    polls: u32,
    error: Error,
) -> Result<u32, Error> {
    for _ in 0..polls {
        let v = read(io, offset)?;
        if v & mask == mask {
            return Ok(v);
        }
        io.delay_us(5);
    }
    Err(error)
}

fn restore(io: &mut impl Registers, offset: u32, mask: u32, old: u32) -> Result<(), Error> {
    let now = read(io, offset)?;
    if (now ^ old) & mask != 0 {
        io.write(offset, (now & !mask) | (old & mask));
        if (read(io, offset)? ^ old) & mask != 0 {
            return Err(Error::Restore);
        }
    }
    Ok(())
}

pub fn radio_allowed(io: &mut impl Registers) -> Result<bool, Error> {
    Ok(read(io, GP)? & RADIO_ALLOWED != 0)
}

/// Require three allowed readings over 20 ms before a deferred start.
/// Boot can wait up to 500 ms for the switch to settle. A manual retry
/// returns immediately if the switch is still blocking the radio.
pub fn resume_ready(io: &mut impl Registers, boot: bool) -> Result<bool, Error> {
    let polls = if boot { 51 } else { 3 };
    let mut consecutive = 0;
    for i in 0..polls {
        if i != 0 {
            io.delay_us(10_000);
        }
        if radio_allowed(io)? {
            consecutive += 1;
            if consecutive == 3 {
                return Ok(true);
            }
        } else if boot {
            consecutive = 0;
        } else {
            return Ok(false);
        }
    }
    Ok(false)
}

// A previous owner may still be releasing the clock or EEPROM.
// Wait at most 10 ms without writing any register. Never clear another
// owner's bits or retry a partially executed transaction.
fn idle_state(io: &mut impl Registers) -> Result<(u32, u32), Error> {
    for _ in 0..2000 {
        let config = read(io, IF_CONFIG)?;
        let gp = read(io, GP)?;
        if config & EEPROM_SEM == 0 && gp & (INIT_DONE | MAC_ACCESS) == 0 {
            return Ok((config, gp));
        }
        io.delay_us(5);
    }
    Err(Error::Busy)
}

/// Read the factory shadow only. Never program OTP, change its addressing
/// mode, reset the controller or enable an interrupt or DMA channel.
pub fn read_shadow(io: &mut impl Registers, words: &mut [u16; WORDS]) -> Result<(), Error> {
    if read(io, HW_REV)? & 0xfff0 != 0x70 {
        return Err(Error::Revision);
    }
    let (config, gp) = idle_state(io)?;
    io.write(IF_CONFIG, config | NIC_READY);
    let result = (|| {
        wait(io, IF_CONFIG, NIC_READY, 100, Error::NicReady)?;
        let now = read(io, GP)?;
        io.write(GP, now | INIT_DONE);
        wait(io, GP, CLOCK_READY, 5000, Error::Clock)?;
        let otp = read(io, OTP_GP)?;
        if read(io, EEPROM_GP)? & 7 != 1
            || otp & (OTP_SELECTED | OTP_RELATIVE) != OTP_SELECTED | OTP_RELATIVE
        {
            return Err(Error::Signature);
        }
        let current = read(io, IF_CONFIG)?;
        io.write(IF_CONFIG, current | EEPROM_SEM);
        wait(io, IF_CONFIG, EEPROM_SEM, 2000, Error::Semaphore)?;
        let mut budget = 20000;
        for (index, word) in words.iter_mut().enumerate() {
            io.write(EEPROM, (index as u32) << 2);
            let data = loop {
                let v = read(io, EEPROM)?;
                if v & 1 != 0 {
                    break v;
                }
                if budget == 0 {
                    return Err(Error::Timeout);
                }
                budget -= 1;
                io.delay_us(5);
            };
            let status = read(io, OTP_GP)?;
            if status & ECC_FATAL != 0 {
                return Err(Error::Ecc);
            }
            if status & ECC_CORRECTED != 0 {
                // Correctable error is W1C. Do not clear an uncorrectable one.
                io.write(OTP_GP, status & !ECC_FATAL);
            }
            *word = (data >> 16) as u16;
        }
        Ok(())
    })();
    let sem = restore(io, IF_CONFIG, EEPROM_SEM, config);
    let clock = restore(io, GP, INIT_DONE, gp);
    let nic = restore(io, IF_CONFIG, NIC_READY, config);
    sem.and(clock).and(nic).and(result)
}

fn approved_6000_firmware(payload: &[u8]) -> bool {
    const EXPECTED: [u8; 32] = [
        0x5b, 0xab, 0xe5, 0x9e, 0xda, 0x10, 0x22, 0xa4, 0x5b, 0x2a, 0xe0, 0x46, 0x0e, 0x13, 0x30,
        0x2e, 0xff, 0x0b, 0x35, 0x75, 0xb7, 0x76, 0xe8, 0x6f, 0xa6, 0x8e, 0x50, 0xdf, 0xce, 0x62,
        0xf9, 0x4f,
    ];
    let mut hash = Digest::new(SHA256);
    hash.update(payload);
    hash.finish() == EXPECTED
}

/// Legacy v2 file header, restricted to Intel's 6000 API 4 build 25532.
/// Keep the two stages separate because they occupy the same target SRAM.
pub struct Image<'a> {
    runtime: [&'a [u8]; 2],
    init: [&'a [u8]; 2],
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let header = [0x09dd0401u32, 25532, 0x238d0, 0x14000, 0x236e4, 0x14000, 0];
        let (prefix, mut data) = bytes.split_at_checked(28)?;
        for (field, expected) in prefix.chunks_exact(4).zip(header) {
            if field != expected.to_le_bytes() {
                return None;
            }
        }
        let mut section = |n: u32| data.split_off(..n as usize);
        let runtime = [section(header[2])?, section(header[3])?];
        let init = [section(header[4])?, section(header[5])?];
        if !data.is_empty() || !approved_6000_firmware(bytes) {
            return None;
        }
        Some(Self { runtime, init })
    }
}

const MEM_RADDR: u32 = 0x40c;
const MEM_WADDR: u32 = 0x410;
const MEM_WDATA: u32 = 0x418;
const MEM_RDATA: u32 = 0x41c;

fn halted(io: &mut impl Registers) -> Result<(), Error> {
    if read(io, RESET)? & NEVO_RESET == 0 {
        return Err(Error::ProcessorRunning);
    }
    Ok(())
}

fn transfer(io: &mut impl Registers, address: u32, section: &[u8]) -> Result<(), Error> {
    // Limit posted write bursts and verify each block through the independent
    // read cursor. All-ones can be legitimate payload data in this window.
    for (i, block) in section.chunks(256).enumerate() {
        halted(io)?;
        let base = address + i as u32 * 256;
        io.write(MEM_WADDR, base);
        for b in block.chunks_exact(4) {
            io.write(MEM_WDATA, u32::from_le_bytes(b.try_into().unwrap()));
        }
        io.write(MEM_RADDR, base);
        for b in block.chunks_exact(4) {
            let word = io.read(MEM_RDATA);
            if matches!(word, HBUS_TIMEOUT | WMAL_TIMEOUT) {
                return Err(Error::HbusTimeout);
            }
            if word.to_le_bytes() != b {
                return Err(Error::Verify);
            }
        }
    }
    halted(io)
}

/// Exercise the firmware loading path without releasing processor reset.
pub fn stage(io: &mut impl Registers, image: &Image<'_>) -> Result<(), Error> {
    with_firmware(io, image, Stage::Runtime, |_| Ok(()))?;
    with_firmware(io, image, Stage::Init, |_| Ok(()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Init,
    Runtime,
}

// Intel CSR_GIO_CHICKEN_BITS and CSR_DBG_HPET_MEM_REG. The 6000
// startup workarounds in iwn_apm_init precede INIT_DONE. Restrict them
// to the scan transaction and restore only the fields we changed.
fn with_scan_link<R: Registers, T>(
    io: &mut R,
    scanning: bool,
    run: impl FnOnce(&mut R) -> Result<T, Error>,
) -> Result<T, Error> {
    if !scanning {
        return run(io);
    }
    const GIO_CHICKEN: u32 = 0x100;
    const GIO: u32 = 0x03c;
    const HPET: u32 = 0x240;
    const HAP_WAKE_L1A: u32 = 1 << 19;
    const L0S_DISABLED: u32 = 1 << 1;
    // CSR_GIO is separate from the two GIO timing workarounds. The
    // adapter controls its own link here. Never change root-port ASPM.
    const FIELDS: [(u32, u32); 4] = [
        (GIO_CHICKEN, (1 << 29) | (1 << 23)),
        (HPET, 0xffff0000),
        (IF_CONFIG, HAP_WAKE_L1A),
        (GIO, L0S_DISABLED),
    ];
    if read(io, HW_REV)? & 0xfff0 != 0x70 {
        return Err(Error::Revision);
    }
    idle_state(io)?;
    halted(io)?;
    let mut saved = [0; FIELDS.len()];
    let mut touched = 0;
    let result = (|| {
        for (i, (reg, mask)) in FIELDS.into_iter().enumerate() {
            let old = read(io, reg)?;
            saved[i] = old;
            touched = i + 1;
            if old & mask != mask {
                io.write(reg, old | mask);
                if read(io, reg)? & mask != mask {
                    return Err(Error::Clock);
                }
            }
        }
        run(io)
    })();
    // A failed readback must not skip the preceding fields.
    let mut cleanup = Ok(());
    for i in (0..touched).rev() {
        let (reg, mask) = FIELDS[i];
        cleanup = cleanup.and(restore(io, reg, mask, saved[i]));
    }
    cleanup.and(result)
}

// Both stages use the same SRAM range. Transfer just the selected image
// with reset asserted and keep MAC access through the bounded transaction.
fn with_firmware<R: Registers, T>(
    io: &mut R,
    image: &Image<'_>,
    stage: Stage,
    run: impl FnOnce(&mut R) -> Result<T, Error>,
) -> Result<T, Error> {
    let firmware = Firmware::start(io, image, stage)?;
    let result = run(io);
    firmware.release(io).and(result)
}

// An associated station keeps MAC access and the device clock until
// the last DMA channel is idle. No references into a service stack escape.
struct Firmware {
    config: u32,
    gp: u32,
}

impl Firmware {
    fn start(io: &mut impl Registers, image: &Image<'_>, stage: Stage) -> Result<Self, Error> {
        if read(io, HW_REV)? & 0xfff0 != 0x70 {
            return Err(Error::Revision);
        }
        let (config, gp) = idle_state(io)?;
        halted(io)?;
        io.write(IF_CONFIG, config | NIC_READY);
        let result = (|| {
            wait(io, IF_CONFIG, NIC_READY, 100, Error::NicReady)?;
            let now = read(io, GP)?;
            io.write(GP, now | INIT_DONE | MAC_ACCESS);
            for _ in 0..5000 {
                if read(io, GP)? & (CLOCK_READY | GOING_TO_SLEEP) == CLOCK_READY {
                    let [text, data] = match stage {
                        Stage::Init => image.init,
                        Stage::Runtime => image.runtime,
                    };
                    transfer(io, 0, text)?;
                    transfer(io, 0x800000, data)?;
                    return Ok(());
                }
                io.delay_us(5);
            }
            Err(Error::Clock)
        })();
        let saved = Self { config, gp };
        match result {
            Ok(()) => Ok(saved),
            Err(error) => saved.release(io).and(Err(error)),
        }
    }

    fn release(self, io: &mut impl Registers) -> Result<(), Error> {
        let access = restore(io, GP, MAC_ACCESS, self.gp);
        let clock = restore(io, GP, INIT_DONE, self.gp);
        let nic = restore(io, IF_CONFIG, NIC_READY, self.config);
        access.and(clock).and(nic)
    }
}

const INT: u32 = 8;
const INT_MASK: u32 = 12;
const ALIVE: u32 = 1;
const FATAL: u32 = (1 << 29) | (1 << 25) | (1 << 6);
const SOFTWARE_RESET: u32 = 1 << 7;

fn check_status(io: &mut impl Registers) -> Result<u32, Error> {
    let status = read(io, INT)?;
    if status & FATAL != 0 {
        return Err(Error::Interrupt(status));
    }
    if !radio_allowed(io)? {
        return Err(Error::Blocked);
    }
    Ok(status)
}

fn prepare_start(io: &mut impl Registers) -> Result<(), Error> {
    halted(io)?;
    if read(io, INT_MASK)? != 0 {
        return Err(Error::Busy);
    }
    check_status(io)?;
    io.write(INT, ALIVE);
    if check_status(io)? & ALIVE != 0 {
        return Err(Error::StaleInterrupt);
    }
    Ok(())
}

fn reset_processor(io: &mut impl Registers) -> Result<(), Error> {
    io.write(RESET, SOFTWARE_RESET);
    io.delay_us(20);
    wait(io, RESET, NEVO_RESET, 2000, Error::Quiesce)?;
    let pending = read(io, INT)?;
    io.write(INT, pending & (ALIVE | FATAL));
    Ok(())
}

/// Lab mode with PCI bus mastering off. This observes the processor's
/// ALIVE interrupt, not the firmware's in-memory ALIVE response.
pub fn start_isolated(io: &mut impl Registers, image: &Image<'_>) -> Result<(), Error> {
    isolated(io, image, Stage::Init, |_| Ok(()))
}

/// Hardware lab check. No command descriptors, FIFO enable or DMA.
pub fn check_scheduler(
    io: &mut impl Registers,
    image: &Image<'_>,
    stage: Stage,
) -> Result<u32, Error> {
    isolated(io, image, stage, calibration::check_empty)
}

fn isolated<R: Registers, T>(
    io: &mut R,
    image: &Image<'_>,
    stage: Stage,
    after: impl FnOnce(&mut R) -> Result<T, Error>,
) -> Result<T, Error> {
    with_firmware(io, image, stage, |io| {
        prepare_start(io)?;
        io.write(RESET, 0);
        let poll = (|| {
            let mut last = 0;
            for _ in 0..5000 {
                last = check_status(io)?;
                if last & ALIVE != 0 {
                    return after(io);
                }
                io.delay_us(50);
            }
            Err(Error::StartupTimeout(last))
        })();
        reset_processor(io).and(poll)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    fn nvm() -> [u16; WORDS] {
        let mut words = [0; WORDS];
        words[7..11].copy_from_slice(&[0x8086, 0x4238, 0x8086, 0x1111]);
        words[0x15..0x18].copy_from_slice(&[0x0102, 0x0302, 0x0504]);
        words[0x44] = 0x43a;
        words[0x48] = 0x771c;
        words[0x66] = 0xa4;
        words[0x67] = 0x184;
        words[0x184] = 6;
        words[0x184 + 0x128] = 0xff21;
        words[0x184 + 0x129] = 0x8037;
        words[0xa8..0xb5].fill(0x61);
        words[0xc5..0xd1].fill(0xe1);
        words[0xd2..0xdd].fill(0x31);
        words[0xde] = 1;
        words
    }

    #[derive(Default)]
    struct Mock {
        config: u32,
        gp: u32,
        index: usize,
        fault: Option<Error>,
        busy_reads: u32,
        data: u32,
        written: usize,
        bases: [u32; 4],
        count: usize,
    }

    impl Registers for Mock {
        fn read(&mut self, offset: u32) -> u32 {
            match (offset, self.fault) {
                (HW_REV, Some(Error::Removed)) => u32::MAX,
                (HW_REV, Some(Error::Revision)) => 0xb4,
                (HW_REV, _) => 0x74,
                (GP, Some(Error::Clock)) => self.gp,
                (GP, _) => self.gp | CLOCK_READY,
                (IF_CONFIG, _) if self.busy_reads > 0 => {
                    self.busy_reads -= 1;
                    self.config | EEPROM_SEM
                }
                (IF_CONFIG, _) => self.config,
                (EEPROM_GP, Some(Error::Signature)) => 2,
                (EEPROM_GP, _) => 1,
                (OTP_GP, Some(Error::Ecc)) if self.index == 17 => ECC_FATAL,
                (OTP_GP, _) => OTP_SELECTED | OTP_RELATIVE,
                (EEPROM, Some(Error::Timeout)) if self.index == 30 => 0,
                (EEPROM, _) => (u32::from(nvm()[self.index]) << 16) | 1,
                (RESET, Some(Error::ProcessorRunning)) => 0,
                (RESET, _) => NEVO_RESET,
                (MEM_RDATA, Some(Error::Verify)) => !self.data,
                (MEM_RDATA, _) => self.data,
                _ => panic!("unexpected register"),
            }
        }
        fn write(&mut self, offset: u32, v: u32) {
            match offset {
                GP => self.gp = v & !CLOCK_READY,
                IF_CONFIG => {
                    self.config = match self.fault {
                        Some(Error::NicReady) => v & !NIC_READY,
                        Some(Error::Semaphore) => v & !EEPROM_SEM,
                        _ => v,
                    }
                }
                EEPROM => {
                    assert_ne!(self.config & EEPROM_SEM, 0);
                    assert_eq!(v & 3, 0);
                    self.index = v as usize / 4;
                }
                MEM_WADDR => {
                    assert_ne!(self.gp & MAC_ACCESS, 0);
                    self.bases[self.count] = v;
                    self.count += 1;
                }
                MEM_RADDR => assert_eq!(self.bases[self.count - 1], v),
                MEM_WDATA => {
                    self.written += 1;
                    self.data = v;
                }
                _ => panic!("unexpected write"),
            }
        }
        fn delay_us(&self, _: u32) {}
    }

    #[test]
    fn bus_timeout_is_never_valid_firmware_or_control_data() {
        let mut io = Mock {
            gp: MAC_ACCESS,
            ..Default::default()
        };
        assert_eq!(
            transfer(&mut io, 0, &HBUS_TIMEOUT.to_le_bytes()),
            Err(Error::HbusTimeout)
        );
        assert_eq!(read(&mut io, MEM_RDATA), Err(Error::HbusTimeout));
        io.data = u32::MAX;
        assert_eq!(read(&mut io, MEM_RDATA), Err(Error::Removed));
        assert_eq!(transfer(&mut io, 0, &u32::MAX.to_le_bytes()), Ok(()));
    }

    #[test]
    fn reads_relative_otp_and_preserves_ownership() {
        let mut words = [0; WORDS];
        let mut m = Mock {
            config: NIC_READY,
            gp: RADIO_ALLOWED,
            ..Mock::default()
        };
        read_shadow(&mut m, &mut words).unwrap();
        assert_eq!(words, nvm());
        assert_eq!(m.config, NIC_READY);
        assert!(radio_allowed(&mut m).unwrap());
        m.gp = 0;
        assert!(!radio_allowed(&mut m).unwrap());
        let board = decode(&words).unwrap();
        assert_eq!(board.crystal, Some([0x21, 0x37]));
        assert_eq!(board.mac, [2, 1, 2, 3, 4, 5]);
        assert_eq!((board.channels.counts(), board.calibration), ((13, 24), 6));
    }

    #[test]
    fn channels_keep_band_and_restrictions_and_skip_invalid_records() {
        let mut words = nvm();
        let reg = usize::from(words[0x66]);
        words[reg..reg + 0x40].fill(0xff10);
        assert_eq!(decode(&words), Err(Error::Layout));
        // Ignore the gaps between tables, including all-ones count words.
        words[reg + 0x12] = 0xffff;
        words[reg + 4 + 6] = 0x0f09;
        words[reg + 0x13 + 8] = 0xfe01;
        words[reg + 0x21 + 8] = 0x0f31;
        words[reg + 0x2e + 10] = 0x0f31;
        words[reg + 0x3a + 5] = 0x0fe1;
        let board = decode(&words).unwrap();
        assert_eq!(board.channels.counts(), (1, 4));
        assert!(
            board
                .channels
                .iter()
                .map(|c| c.max_dbm)
                .eq([15, -2, 15, 15, 15])
        );
        let channels = board
            .channels
            .iter()
            .map(|c| (c.number, c.band_5g, c.passive_only, c.radar));
        assert!(channels.eq([
            (7, false, false, false),
            (7, true, true, false),
            (52, true, true, true),
            (140, true, true, true),
            (165, true, true, false)
        ]));
    }

    #[test]
    fn enhanced_power_matches_band_channel_and_three_chains_only() {
        let mut words = nvm();
        words[0x6a] = 0xf8;
        words[0x6b] = 0xf7;
        let entries = [
            [0x0081, 0x1514, 0xff13, 0x147f], // 2 GHz common, ignore MIMO2
            [0x0105, 0x0080, 0x7f17, 0x1b00], // channel 1, MIMO3 wins
            [0x0003, 0x1213, 0x0010, 0x1110], // 5 GHz common
            [0x0100, 0x7f7f, 0x007f, 0x7f00], // invalid
            [0x0109, 0x7f7f, 0x007f, 0x7f00], // 40 MHz
            [0x0111, 0x7f7f, 0x007f, 0x7f00], // AP
            [0x0101, 0xfeff, 0x0080, 0xff7f], // signed, no positive value
            [0x0e01, 0x7f7f, 0x007f, 0x7f00], // invalid legacy channel
        ];
        words[0xf7] = entries.len() as u16 * 4;
        words[0xf8..0xf8 + entries.len() * 4].copy_from_slice(entries.as_flattened());
        let channels = decode(&words).unwrap().channels;
        assert_eq!(channels.counts(), (13, 24));
        for c in channels.iter() {
            let expected = if c.band_5g {
                19
            } else if c.number == 1 {
                27
            } else {
                21
            };
            assert_eq!(c.enhanced_half_dbm, expected);
        }
    }

    #[test]
    fn authentication_respects_legacy_and_chain_a_limits() {
        let mut words = nvm();
        words[0xa8..0xb5].fill(0x1009);
        let channels = decode(&words).unwrap().channels;
        assert_eq!(channels.auth_limit(1), Some(2));
        for n in [0, 12, 13, 14, 36, 255] {
            assert_eq!(channels.auth_limit(n), None);
        }
        words[0x6a] = 0xf8;
        words[0x6b] = 0xf7;
        words[0xf7] = 12;
        // Higher B/C or MIMO limits cannot override a chain A restriction.
        words[0xf8..0x104].copy_from_slice(&[
            0x0081, 0x1401, 0x0014, 0x1414, 0x0105, 0x14ff, 0x0014, 0x1414, 0x0201, 0x1414, 0x0014,
            0x1414,
        ]);
        words[0xaa] = 0x1019;
        let channels = decode(&words).unwrap().channels;
        assert_eq!(channels.auth_limit(1), None);
        assert_eq!(channels.auth_limit(2), Some(1));
        assert_eq!(channels.auth_limit(3), None);
    }

    #[test]
    fn bad_power_links_never_read_calibration_or_change_channel_validity() {
        for (start, size, count) in [
            (0xf8, 0xf7, 3),
            (0xf8, 0xf7, 144),
            (0xf8, 0xf7, 0xffff),
            (0xf8, 0xf9, 4),
            (0xf8, 0xffff, 4),
            (0xffff, 0xf7, 4),
            (0xa8, 0xf7, 4),
            (0xf8, 0x184, 4),
        ] {
            let mut words = nvm();
            words[0x6a] = start;
            words[0x6b] = size;
            words[0xf7] = count;
            words[0xf8..0xfc].copy_from_slice(&[1, 4, 32, 0]);
            words[0xa8] = 0x1009;
            let channels = decode(&words).unwrap().channels;
            assert_eq!(channels.auth_limit(1), None);
            assert_eq!(channels.counts(), (13, 24));
            assert!(channels.iter().all(|c| c.enhanced_half_dbm == 0));
        }
    }

    #[test]
    fn refuses_bad_identity_mac_chains_and_indirect_links() {
        for (i, v, error) in [
            (10, 0x1112, Error::Identity),
            (0x15, 1, Error::Mac),
            (0x48, 0x331c, Error::Radio),
            (0x66, u16::MAX, Error::Layout),
            (0x67, 1024, Error::Layout),
            (0x67, 0xa4, Error::Layout),
        ] {
            let mut words = nvm();
            words[i] = v;
            assert_eq!(decode(&words), Err(error));
        }
    }

    #[test]
    fn deferred_start_requires_stable_rf_permission_and_never_writes_the_switch() {
        struct Switch {
            samples: u64,
            reads: u32,
            removed: bool,
        }
        impl Registers for Switch {
            fn read(&mut self, offset: u32) -> u32 {
                assert_eq!(offset, GP);
                self.reads += 1;
                if self.removed {
                    return u32::MAX;
                }
                let allowed = self.samples & 1 != 0;
                self.samples >>= 1;
                if allowed { RADIO_ALLOWED } else { 0 }
            }
            fn write(&mut self, _: u32, _: u32) {
                panic!("RF check must be read-only")
            }
            fn delay_us(&self, us: u32) {
                assert_eq!(us, 10_000);
            }
        }
        for (samples, boot, pass, reads) in [
            (0, true, false, 51),
            (0b1110110, true, true, 7),
            (7 << 48, true, true, 51),
            (3 << 49, true, false, 51),
            (0, false, false, 1),
            (0b101, false, false, 2),
            (7, false, true, 3),
        ] {
            let mut s = Switch {
                samples,
                reads: 0,
                removed: false,
            };
            assert_eq!(resume_ready(&mut s, boot), Ok(pass));
            assert_eq!(s.reads, reads);
        }
        let mut s = Switch {
            samples: 0,
            reads: 0,
            removed: true,
        };
        assert_eq!(resume_ready(&mut s, true), Err(Error::Removed));
        assert_eq!(s.reads, 1);
    }

    #[test]
    fn short_trim_area_does_not_hide_a_valid_board() {
        let mut words = nvm();
        let cal = WORDS - 0x129;
        words[0x67] = cal as u16;
        words[cal] = 6;
        let board = decode(&words).unwrap();
        assert_eq!(board.crystal, None);
        assert_eq!(board.calibration, 6);
        assert_eq!(board.channels.counts(), (13, 24));
    }

    #[test]
    fn transient_owner_can_release_before_the_first_write() {
        let mut m = Mock {
            busy_reads: 3,
            ..Mock::default()
        };
        let mut words = [0; WORDS];
        read_shadow(&mut m, &mut words).unwrap();
        assert_eq!(words, nvm());
        assert_eq!((m.config, m.gp), (0, 0));
    }

    #[test]
    fn shadow_errors_unwind_and_never_steal_a_lock() {
        for fault in [
            Error::Removed,
            Error::Revision,
            Error::NicReady,
            Error::Clock,
            Error::Signature,
            Error::Semaphore,
            Error::Timeout,
            Error::Ecc,
        ] {
            let mut m = Mock {
                fault: Some(fault),
                ..Mock::default()
            };
            assert_eq!(read_shadow(&mut m, &mut [0; WORDS]), Err(fault));
            assert_eq!((m.config, m.gp), (0, 0));
        }
        let mut m = Mock {
            config: EEPROM_SEM,
            ..Mock::default()
        };
        assert_eq!(read_shadow(&mut m, &mut [0; WORDS]), Err(Error::Busy));
        assert_eq!(m.config, EEPROM_SEM);
    }

    #[test]
    fn transfer_requires_reset_and_full_readback() {
        let image = Image {
            runtime: [&[1; 4], &[2; 4]],
            init: [&[3; 4], &[255; 4]],
        };
        let mut m = Mock::default();
        stage(&mut m, &image).unwrap();
        assert_eq!(m.bases, [0, 0x800000, 0, 0x800000]);
        assert_eq!((m.written, m.data, m.config, m.gp), (4, u32::MAX, 0, 0));
        for (fault, n) in [
            (Error::Verify, 1),
            (Error::ProcessorRunning, 0),
            (Error::Clock, 0),
        ] {
            let mut m = Mock {
                fault: Some(fault),
                ..Mock::default()
            };
            assert_eq!(stage(&mut m, &image), Err(fault));
            assert_eq!((m.written, m.config, m.gp), (n, 0, 0));
        }
    }

    #[test]
    fn rejects_truncated_wrong_and_spoofed_images() {
        let mut bytes = std::vec![0;454609];
        assert!(Image::parse(&bytes).is_none());
        for (out, field) in bytes.chunks_exact_mut(4).zip([
            0x09dd0401u32,
            25532,
            0x238d0,
            0x14000,
            0x236e4,
            0x14000,
            0,
        ]) {
            out.copy_from_slice(&field.to_le_bytes());
        }
        for len in [0, 27, 28, 454607, 454608, 454609] {
            assert!(Image::parse(&bytes[..len]).is_none());
        }
    }
}
