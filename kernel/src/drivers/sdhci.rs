//! Native SD memory on one PCI SDHCI slot. BSP-only, no DMA, no writes.
//! Register offsets and bit fields follow SD Host Controller 3.00 section 2.
use super::{
    clock::{Clock, ticks},
    hal::MmioMapping,
    pci,
    serial::Serial,
};
use core::{cell::RefCell, fmt::Write};
use deados_kernel::{
    drivers::sd_protocol::{self as sd, Card, Slot},
    io::storage::{Block, Error, SECTOR},
};

type Result<T> = core::result::Result<T, &'static str>;
pub(crate) const BAR_BYTES: u64 = 256;
const STATE: u64 = 0x24;
const POWER: u64 = 0x29;
const CLOCK: u64 = 0x2c;
const RESET: u64 = 0x2f;
const STATUS: u64 = 0x30;
const ENABLE: u64 = 0x34;
const SIGNAL: u64 = 0x38;
const CHANGE: u32 = 0xc0;
const INSERTED: u32 = 1 << 16;
const COMPLETE: u32 = 1;
const TRANSFER: u32 = 2;
const READ_READY: u32 = 0x20;
const FAULT: u32 = 0x8000;
const CMD_TIMEOUT: u32 = 1 << 16;
const ERRORS: u32 = 0x007f_0000; // command and data error status
const EVENTS: u32 = COMPLETE | TRANSFER | READ_READY | ERRORS;
const R1: u16 = 0x1a;
const R1B: u16 = 0x1b;
const R2: u16 = 9;
const R3: u16 = 2;
const DATA: u16 = 1 << 5;
const OCR_33: u32 = 0x0030_0000;

pub(crate) fn matches(record: pci::Record, pci: pci::Function) -> bool {
    (
        record.class,
        record.subclass,
        record.interface,
        record.header,
    ) == (8, 5, 1, 0)
        && !record.capabilities.malformed
        && sd::supported(
            record.vendor,
            record.device_id,
            pci.read(0x2c),
            pci.read(0x40),
        )
}

struct Controller {
    regs: MmioMapping,
    pci: pci::Function,
    saved: u16,
    per_ms: u64,
    slow: u16,
    fast: u16,
    slot: Slot,
    last_poll: Option<u64>,
}

impl Controller {
    fn address<T>(&self, offset: u64) -> *mut T {
        self.regs
            .register_address(offset, size_of::<T>() as u64)
            .expect("SDHCI register") as *mut T
    }
    fn byte(&self, at: u64) -> u8 {
        unsafe { self.address::<u8>(at).read_volatile() }
    }
    fn word(&self, at: u64) -> u16 {
        unsafe { self.address::<u16>(at).read_volatile() }
    }
    fn read(&self, at: u64) -> u32 {
        unsafe { self.regs.read32(at).expect("SDHCI read") }
    }
    fn put_byte(&self, at: u64, value: u8) {
        unsafe { self.address::<u8>(at).write_volatile(value) }
    }
    fn put_word(&self, at: u64, value: u16) {
        unsafe { self.address::<u16>(at).write_volatile(value) }
    }
    fn write(&self, at: u64, value: u32) {
        unsafe { self.regs.write32(at, value).expect("SDHCI write") }
    }
    fn wait(&self, ms: u64, mut done: impl FnMut() -> bool) -> bool {
        let start = ticks();
        while !done() {
            if ticks().wrapping_sub(start) >= self.per_ms * ms {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }
    fn delay(&self, ms: u64) {
        self.wait(ms, || false);
    }
    fn reset(&self, mask: u8) -> Result<()> {
        self.put_byte(RESET, mask);
        if !self.wait(100, || self.byte(RESET) & mask == 0) {
            return Err("software reset");
        }
        Ok(())
    }
    fn off(&self) {
        self.put_word(CLOCK, 0);
        self.put_byte(POWER, 0);
    }
    fn stop(&self) {
        self.write(SIGNAL, 0);
        self.write(ENABLE, 0);
        self.off();
        self.pci.set_command(self.saved & !4);
    }
    fn set_clock(&self, divider: u16) -> Result<()> {
        self.put_word(CLOCK, 0);
        self.put_word(CLOCK, divider | 1);
        if !self.wait(20, || self.word(CLOCK) & 2 != 0) {
            return Err("internal clock");
        }
        self.put_word(CLOCK, divider | 5);
        Ok(())
    }
    fn connected(&self) -> bool {
        self.read(STATE) & INSERTED != 0 && self.read(STATUS) & CHANGE == 0
    }
    fn poll(&mut self, now: u64) -> u64 {
        if self.last_poll.is_none_or(|t| now.wrapping_sub(t) >= 20) {
            self.last_poll = Some(now);
            let edges = self.read(STATUS) & CHANGE;
            if edges != 0 {
                self.write(STATUS, edges);
            }
            let present = self.read(STATE) & INSERTED != 0;
            if edges != 0 || (!present && self.slot.connection != 0) {
                self.off();
            }
            self.slot.update(present, edges != 0);
        }
        self.slot.connection
    }
    fn event(&self, bit: u32) -> Result<()> {
        if !self.wait(250, || self.read(STATUS) & (bit | FAULT | CHANGE) != 0) {
            return Err("SD completion timeout");
        }
        let status = self.read(STATUS);
        if status & (FAULT | CHANGE | bit) != bit || !self.connected() {
            return Err("SD transfer failed");
        }
        self.write(STATUS, bit);
        Ok(())
    }
    fn command(&self, cmd: u16, arg: u32, flags: u16) -> Result<u32> {
        if !self.wait(100, || self.read(STATE) & 3 == 0) || !self.connected() {
            return Err("card absent or busy");
        }
        // Never acknowledge an insertion/removal edge during a transfer.
        self.write(STATUS, EVENTS);
        if flags & DATA != 0 {
            self.put_word(4, SECTOR as u16);
            self.put_word(6, 1);
        }
        self.write(8, arg);
        self.put_word(0x0c, if flags & DATA != 0 { 0x10 } else { 0 });
        self.put_word(0x0e, (cmd << 8) | flags);
        if let Err(reason) = self.event(COMPLETE) {
            let status = self.read(STATUS);
            // Pre-2.0 SDSC cards can time out on SEND_IF_COND.
            if cmd == 8 && status & 0xffff_0000 == CMD_TIMEOUT && self.connected() {
                self.reset(2)?;
                self.write(STATUS, CMD_TIMEOUT);
                return Ok(0);
            }
            let _ = writeln!(
                Serial::emergency(),
                "deados: SD CMD{cmd} status={status:#x} state={:#x}",
                self.read(STATE)
            );
            return Err(reason);
        }
        let response = self.read(0x10);
        // A completed CMD8 must echo VHS and the check pattern. Only a
        // clean command timeout above may select legacy addressing.
        if cmd == 8 && response & 0xfff != arg {
            return Err("interface voltage or echo");
        }
        if matches!(cmd, 7 | 16 | 17 | 55) && response & 0xfff9_8008 != 0 {
            return Err("SD card status");
        }
        if flags == R1B {
            self.event(TRANSFER)?;
        }
        Ok(response)
    }
    fn identify(&self) -> Result<Card> {
        self.off();
        self.delay(2);
        self.reset(6)?;
        self.put_byte(0x28, 0); // 1-bit, default speed, PIO
        self.put_byte(0x2e, 14);
        self.put_byte(POWER, 0x0e);
        self.put_byte(POWER, 0x0f);
        self.delay(5);
        if self.byte(POWER) & 1 == 0 {
            return Err("slot power");
        }
        self.set_clock(self.slow)?;
        self.delay(2); // at least 74 clocks before CMD0
        self.command(0, 0, 0)?;
        let hcs = if self.command(8, 0x1aa, R1)? == 0 {
            0
        } else {
            1 << 30
        };
        let start = ticks();
        let high = loop {
            if self.command(55, 0, R1)? & 32 == 0 {
                return Err("not SD memory");
            }
            let ocr = self.command(41, OCR_33 | hcs, R3)?;
            if ocr & (1 << 31) != 0 {
                if ocr & OCR_33 == 0 || (hcs == 0 && ocr & (1 << 30) != 0) {
                    return Err("SD operating conditions");
                }
                break ocr & (1 << 30) != 0;
            }
            if ticks().wrapping_sub(start) >= self.per_ms * 1100 {
                return Err("SD power up");
            }
            self.delay(10);
        };
        self.command(2, 0, R2)?;
        let r6 = self.command(3, 0, R1)?;
        let rca = r6 & 0xffff_0000;
        if rca == 0 || r6 & 0xe000 != 0 {
            return Err("SD relative address");
        }
        self.command(9, rca, R2)?;
        let csd = (0..4).fold(0u128, |v, i| {
            v | (u128::from(self.read(0x10 + 4 * i)) << (32 * i))
        });
        let card = Card::from_response(csd, high).ok_or("SD capacity")?;
        self.set_clock(self.fast)?;
        self.command(7, rca, R1B)?;
        if !high {
            self.command(16, 512, R1)?;
        }
        Ok(card)
    }
    fn sector(&self, address: u32, out: &mut [u8; SECTOR]) -> Result<()> {
        self.command(17, address, R1 | DATA)?;
        self.event(READ_READY)?;
        if self.read(STATE) & (1 << 11) == 0 {
            return Err("buffer not readable");
        }
        for word in out.chunks_exact_mut(4) {
            word.copy_from_slice(&self.read(0x20).to_le_bytes());
        }
        self.event(TRANSFER)
    }
}

// One owner and generation-checked disk loans, serialized on the BSP.
type Bus = &'static RefCell<Option<Controller>>;
static mut BUS: RefCell<Option<Controller>> = RefCell::new(None);
pub(crate) struct Host(Bus);

impl Host {
    /// SAFETY: invoked once on the BSP for the single admitted PCI function.
    pub(crate) unsafe fn start(
        record: pci::Record,
        pci: pci::Function,
        regs: MmioMapping,
    ) -> Result<Self> {
        let saved = pci.command();
        if saved & 2 == 0
            || record
                .capabilities
                .msi
                .is_some_and(|o| pci.read16(u16::from(o) + 2).is_none_or(|v| v & 1 != 0))
            || record
                .capabilities
                .msix
                .is_some_and(|o| pci.read16(u16::from(o) + 2).is_none_or(|v| v & 0x8000 != 0))
        {
            return Err("PCI command or interrupt mode");
        }
        let caps = unsafe { regs.read32(0x40) }.ok_or("capabilities")?;
        let version = (unsafe { regs.read32(0xfc) }.ok_or("version")? >> 16) as u8;
        if caps & (1 << 24) == 0 || unsafe { regs.read32(STATE) }.is_none_or(|s| s & 7 != 0) {
            return Err("slot busy or no 3.3V");
        }
        let hc = Controller {
            regs,
            pci,
            saved,
            per_ms: Clock::calibrate_tsc()? / 1000,
            slow: sd::clock(version, caps, 400).ok_or("identification clock")?,
            fast: sd::clock(version, caps, 25000).ok_or("transfer clock")?,
            slot: Slot::default(),
            last_poll: None,
        };
        pci.set_command((saved | 0x400) & !4);
        if pci.command() & 0x406 != 0x402 {
            pci.set_command(saved);
            return Err("PCI command");
        }
        if let Err(reason) = hc.reset(1) {
            hc.stop();
            return Err(reason);
        }
        hc.write(SIGNAL, 0);
        hc.write(ENABLE, EVENTS | CHANGE);
        // Sticky edge detection protects loans across a swap between polls.
        if hc.read(ENABLE) & CHANGE != CHANGE {
            hc.stop();
            return Err("card change detection");
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: SDHCI version={version} caps={caps:#x} read-only PIO"
        );
        let bus = unsafe { &*(&raw const BUS) };
        assert!(bus.borrow_mut().replace(hc).is_none());
        Ok(Self(bus))
    }
    pub(crate) fn connection(&self, now: Option<u64>) -> u64 {
        let mut bus = self.0.borrow_mut();
        let hc = bus.as_mut().unwrap();
        now.map_or(hc.slot.connection, |t| hc.poll(t))
    }
    pub(crate) fn open(&self, connection: u64) -> Result<Disk> {
        let mut bus = self.0.borrow_mut();
        let hc = bus.as_mut().ok_or("SDHCI stopped")?;
        if connection == 0 || connection != hc.slot.connection || !hc.connected() {
            return Err("SD card removed");
        }
        let card = hc.identify().inspect_err(|_| hc.off())?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: SD card sectors={} block_addressed={}",
            card.sectors,
            card.block_addressed
        );
        Ok(Disk {
            bus: self.0,
            connection,
            card,
        })
    }
    pub(crate) fn eject(&self, connection: u64) -> Result<()> {
        let mut bus = self.0.borrow_mut();
        let hc = bus.as_mut().ok_or("SDHCI stopped")?;
        if connection != hc.slot.connection || !hc.connected() {
            return Err("SD card removed");
        }
        hc.off();
        hc.slot.connection = 0;
        Ok(())
    }
    pub(crate) fn stop(self) {
        self.0.borrow_mut().take().unwrap().stop();
    }
}

pub(crate) struct Disk {
    bus: Bus,
    connection: u64,
    card: Card,
}
impl Disk {
    pub(crate) fn writable(&self) -> bool {
        false
    }
    pub(crate) fn stop(&mut self) -> core::result::Result<(), Error> {
        self.connection = 0;
        Ok(())
    }
}
impl Block for Disk {
    fn sectors(&self) -> u64 {
        self.card.sectors
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> core::result::Result<(), Error> {
        let address = self.card.address(sector).ok_or(Error::Range)?;
        let mut bus = self.bus.try_borrow_mut().map_err(|_| Error::Device)?;
        let hc = bus.as_mut().ok_or(Error::Absent)?;
        if self.connection == 0 || hc.slot.connection != self.connection || !hc.connected() {
            return Err(Error::Absent);
        }
        let mut data = [0; SECTOR];
        if let Err(reason) = hc.sector(address, &mut data) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: SD read failed sector={sector} {reason}"
            );
            hc.slot.connection = 0;
            hc.off();
            return Err(Error::Device);
        }
        *output = data;
        Ok(())
    }
    fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> core::result::Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn flush(&mut self) -> core::result::Result<(), Error> {
        Ok(())
    }
}
