//! Independent polled HD Audio playback and microphone streams. The BSP owns the controller,
//! including all codec transactions, until device shutdown.
mod capture;
mod playback;
mod sleep;
mod transport;
use super::{
    clock::{Clock, ticks},
    hal::{DmaBuffer, DmaPool, MmioMapping},
    pci::{self, Function},
    serial::Serial,
};
use core::{
    fmt::Write,
    mem::{offset_of, size_of},
    ptr::addr_of_mut,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::{
    drivers::hda_protocol::{self as wire, Profile},
    memory::PhysicalMemory,
};
type Result<T> = core::result::Result<T, &'static str>;
pub(crate) const BAR_BYTES: u64 = 16384;
const GCTL: u64 = 8;
const STATESTS: u64 = 0xe;
const INTCTL: u64 = 0x20;
const CORB: u64 = 0x40;
const RIRB: u64 = 0x50;
const STREAM_BYTES: u32 = wire::playback::RING_FRAMES * 4;

#[repr(C)]
struct Descriptor {
    address: u64,
    length: u32,
    flags: u32,
}

// Every structure starts on a 128-byte boundary. Keep command DMA and PCM
// disjoint even when the controller implements only 32-bit bus addresses.
#[repr(C, align(128))]
struct Buffers {
    commands: [u32; 256],
    responses: [u64; 256],
    descriptors: [Descriptor; 8],
    samples: [[i16; 2]; wire::playback::RING_FRAMES as usize],
    // Outside the descriptor list. Capture a complete packet before publishing.
    staging: [u8; deados_abi::AUDIO_FRAMES as usize * 4],
}
const _: () = {
    assert!(size_of::<Descriptor>() == 16);
    assert!(offset_of!(Descriptor, length) == 8 && offset_of!(Descriptor, flags) == 12);
    assert!(offset_of!(Buffers, responses) == 1024);
    assert!(offset_of!(Buffers, descriptors) == 3072);
    assert!(offset_of!(Buffers, samples) == 3200);
    assert!(STREAM_BYTES % 256 == 0);
};

struct Registers(MmioMapping);
impl Registers {
    fn address<T>(&self, at: u64) -> *mut T {
        self.0
            .register_address(at, size_of::<T>() as u64)
            .expect("HDA register") as *mut T
    }
    // Access each field at its native width. Adjacent W1C status registers
    // must not be written when changing a stream or ring control register.
    fn byte(&self, at: u64) -> u8 {
        unsafe { self.address::<u8>(at).read_volatile() }
    }
    fn word(&self, at: u64) -> u16 {
        unsafe { self.address::<u16>(at).read_volatile() }
    }
    fn read(&self, at: u64) -> u32 {
        unsafe { self.0.read32(at).expect("HDA read") }
    }
    fn set_byte(&self, at: u64, v: u8) {
        unsafe { self.address::<u8>(at).write_volatile(v) }
    }
    fn set_word(&self, at: u64, v: u16) {
        unsafe { self.address::<u16>(at).write_volatile(v) }
    }
    fn write(&self, at: u64, v: u32) {
        unsafe { self.0.write32(at, v).expect("HDA write") }
    }
    fn streams_idle(&self, caps: u16) -> bool {
        let count = (caps >> 12) + ((caps >> 8) & 15) + ((caps >> 3) & 31);
        count <= 30 && (0..count).all(|n| self.byte(0x80 + 32 * u64::from(n)) & 2 == 0)
    }
    fn base(&self, at: u64, bus: u64) {
        self.write(at + 4, (bus >> 32) as u32);
        self.write(at, bus as u32);
    }
}

pub(crate) fn profile(record: pci::Record, pci: Function) -> Option<Profile> {
    if record.vendor != 0x8086
        || (
            record.class,
            record.subclass,
            record.interface,
            record.header,
        ) != (4, 3, 0, 0)
        || record.capabilities.malformed
    {
        return None;
    }
    wire::profile(record.device_id, pci.read(0x2c))
}

pub(crate) struct Controller {
    pci: Function,
    saved: u16,
    caps: u16,
    regs: Registers,
    dma: DmaBuffer<Buffers>,
    stream: u64,
    hz: u64,
    pointer: u8,
    outputs: Option<wire::codec::Outputs>,
    last_sense: u64,
    end: Option<u64>,
    pcm: Option<playback::Stream>,
    input: Option<capture::Input>,
    level: u8,
    muted: bool,
}

impl Controller {
    pub(crate) fn output_level(&mut self, command: u64, value: u64) -> Option<u64> {
        let Some(outputs) = self.outputs else {
            return Some(0);
        };
        match (command, value) {
            (0, 0) => {}
            (1, 0) => self.muted = !self.muted,
            (2, 0..=100) => {
                self.level = value as u8;
                self.muted = false;
            }
            (3, 0) if !self.claimed() && !self.muted && self.level != 0 => {
                self.play(wire::TEST_MS, wire::test_sample).ok()?;
            }
            _ => return None,
        }
        if self.end.is_some() && (self.muted || self.level == 0) {
            self.halt().ok()?;
        }
        Some(
            u64::from(self.level)
                + 1
                + (u64::from(self.muted) << 8)
                + (u64::from(outputs.active.headphone) << 9)
                + (u64::from(self.claimed()) << 10)
                + (u64::from(self.recording()) << 11),
        )
    }

    pub(crate) fn start(
        profile: Profile,
        record: pci::Record,
        pci: Function,
        mapping: MmioMapping,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Self> {
        let saved = pci.command();
        if saved & 2 == 0 {
            return Err("BAR disabled");
        }
        for (offset, mask) in [
            (record.capabilities.msi, 1),
            (record.capabilities.msix, 1 << 15),
        ] {
            if offset.is_some_and(|o| pci.read16(u16::from(o) + 2).is_none_or(|v| v & mask != 0)) {
                return Err("message interrupt already enabled");
            }
        }
        let regs = Registers(mapping);
        let caps = regs.word(0);
        let stream = wire::output_offset(caps).ok_or("no output descriptor")?;
        if caps == u16::MAX || regs.byte(3) != 1 {
            return Err("controller version");
        }
        if !regs.streams_idle(caps)
            || regs.byte(CORB + 12) & 2 != 0
            || regs.byte(RIRB + 12) & 2 != 0
        {
            return Err("controller busy");
        }
        let hz = Clock::calibrate_tsc()?;
        let dma = pool.allocate(memory, 32)?;
        let mut owner = Self {
            pci,
            saved,
            caps,
            regs,
            dma,
            stream,
            hz,
            pointer: 0,
            outputs: None,
            last_sense: 0,
            end: None,
            pcm: None,
            input: None,
            level: 100,
            muted: false,
        };
        if let Err(e) = owner.initialize(profile, pool, memory) {
            owner.stop()?;
            return Err(e);
        }
        Ok(owner)
    }

    fn wait(&self, ms: u64, mut ready: impl FnMut() -> bool) -> bool {
        let start = ticks();
        let limit = (self.hz / 1000).saturating_mul(ms);
        while !ready() {
            if ticks().wrapping_sub(start) >= limit {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }
    fn delay(&self, ms: u64) {
        self.wait(ms, || false);
    }
    fn initialize_link(&mut self, profile: Profile) -> Result<(wire::codec::Outputs, u16)> {
        let r = &self.regs;
        self.pci.set_command((self.saved | 0x400) & !4);
        if self.pci.command() & 0x406 != 0x402 {
            return Err("PCI command");
        }
        if r.word(0) != self.caps || r.byte(3) != 1 {
            return Err("controller changed");
        }
        r.write(INTCTL, 0);
        r.write(GCTL, 0);
        if !self.wait(100, || r.read(GCTL) & 1 == 0) {
            return Err("link reset");
        }
        self.delay(1);
        r.write(GCTL, 1);
        if !self.wait(100, || r.read(GCTL) & 1 != 0) {
            return Err("link wake");
        }
        self.delay(2);
        let present = r.word(STATESTS) & 0x7fff;
        r.set_word(STATESTS, present);
        if present == 0 {
            return Err("no codec");
        }
        for at in [CORB, RIRB] {
            if r.byte(at + 14) & 0x40 == 0 {
                return Err("256-entry ring unavailable");
            }
            r.set_byte(at + 14, 2);
            if r.byte(at + 14) & 3 != 2 {
                return Err("ring size");
            }
        }
        r.base(CORB, self.dma.bus_address());
        r.base(
            RIRB,
            self.dma.bus_address() + offset_of!(Buffers, responses) as u64,
        );
        r.set_word(CORB + 8, 0);
        r.set_word(CORB + 10, 0x8000);
        // Some controllers clear the reset bit themselves.
        r.set_word(CORB + 10, 0);
        r.set_word(RIRB + 8, 0x8000);
        if !self.wait(10, || r.word(CORB + 10) == 0 && r.word(RIRB + 8) & 255 == 0) {
            return Err("ring reset");
        }
        self.pointer = 0;
        r.set_word(RIRB + 10, 1);
        r.set_byte(RIRB + 13, 5);
        r.set_byte(CORB + 13, 1);
        self.pci.set_command(self.pci.command() | 4);
        if self.pci.command() & 4 == 0 {
            return Err("DMA disabled");
        }
        fence(Ordering::SeqCst);
        // Request status after every response, but leave the controller and
        // global interrupt gates disabled. The polling owner acknowledges it.
        r.set_byte(RIRB + 12, 3);
        r.set_byte(CORB + 12, 2);
        let outputs = wire::codec::configure(self, profile, present)?;
        let route = outputs.active;
        let _ = writeln!(
            Serial::emergency(),
            "deados: HDA {profile:?} codecs={present:#x} DAC={:#x} pin={:#x} 48000 Hz stereo S16",
            route.dac,
            route.pin
        );
        Ok((outputs, present))
    }

    fn initialize(
        &mut self,
        profile: Profile,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<()> {
        let (outputs, present) = self.initialize_link(profile)?;
        if self.stream > 0x80 {
            match wire::capture::discover(self, profile, present) {
                Ok(route) => {
                    if let Ok(dma) = pool.allocate(memory, 32) {
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: HDA input ADC={:#x} pin={:#x}",
                            route.adc,
                            route.pin
                        );
                        self.input = Some(capture::Input::new(route, dma));
                    }
                }
                Err(reason) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: HDA input unavailable {reason}"
                    );
                }
            }
        }
        self.outputs = Some(outputs);
        let bus = self.dma.bus_address() + offset_of!(Buffers, samples) as u64;
        // The stream is still stopped and neither command engine uses the BDL.
        unsafe {
            let entries = addr_of_mut!((*self.dma.as_ptr()).descriptors).cast::<Descriptor>();
            for i in 0..2 {
                entries.add(i).write(Descriptor {
                    address: bus + (i as u64) * u64::from(STREAM_BYTES / 2),
                    length: STREAM_BYTES / 2,
                    flags: 0,
                });
            }
        }
        self.prepare_output(outputs)
    }

    fn prepare_output(&mut self, outputs: wire::codec::Outputs) -> Result<()> {
        if !outputs.switchable() && self.input.is_none() {
            self.stop_rings()?;
        }
        self.reset_stream()
    }

    fn stop_rings(&self) -> Result<()> {
        let r = &self.regs;
        r.set_byte(CORB + 12, 0);
        if !self.wait(20, || r.byte(CORB + 12) & 2 == 0) {
            return Err("CORB stop");
        }
        r.set_byte(RIRB + 12, 0);
        if !self.wait(20, || r.byte(RIRB + 12) & 2 == 0) {
            return Err("RIRB stop");
        }
        Ok(())
    }

    pub(crate) fn halt(&mut self) -> Result<()> {
        self.regs.set_byte(self.stream, 0);
        if !self.wait(20, || self.regs.byte(self.stream) & 2 == 0) {
            return Err("stream stop");
        }
        self.end = None;
        fence(Ordering::SeqCst);
        Ok(())
    }

    fn reset_stream(&mut self) -> Result<()> {
        self.halt()?;
        self.configure_stream(
            self.stream,
            wire::TAG,
            self.dma.bus_address() + offset_of!(Buffers, descriptors) as u64,
        )
    }

    fn configure_stream(&self, s: u64, tag: u8, bdl: u64) -> Result<()> {
        let r = &self.regs;
        r.set_byte(s, 1);
        if !self.wait(20, || r.byte(s) & 1 != 0) {
            return Err("stream reset");
        }
        r.set_byte(s, 0);
        if !self.wait(20, || r.byte(s) & 1 == 0) {
            return Err("stream wake");
        }
        r.set_byte(s + 3, 0x1c);
        r.set_byte(s + 2, tag << 4);
        r.write(s + 8, STREAM_BYTES);
        r.set_word(s + 12, 1);
        r.set_word(s + 18, wire::FORMAT);
        r.base(s + 24, bdl);
        Ok(())
    }

    pub(crate) fn tone(&mut self, frequency: u32, ms: u32) -> Result<()> {
        if ms == 0 {
            return self.halt();
        }
        if !(37..wire::RATE / 2).contains(&frequency) {
            return Err("frequency");
        }
        self.play(ms, |i| wire::sample(i, frequency, ms))
    }

    fn play(&mut self, ms: u32, sample: impl Fn(u32) -> [i16; 2]) -> Result<()> {
        if self.outputs.is_none() || self.claimed() {
            return Err("output unavailable");
        }
        if self.muted || self.level == 0 {
            return self.halt();
        }
        self.reset_stream()?;
        // RUN is clear and reset has completed. Publish both periods before
        // allowing the controller to read any of the interleaved frames.
        unsafe {
            let samples = addr_of_mut!((*self.dma.as_ptr()).samples).cast::<[i16; 2]>();
            for i in 0..wire::playback::RING_FRAMES {
                let frame = sample(i).map(|s| (i32::from(s) * i32::from(self.level) / 100) as i16);
                samples.add(i as usize).write(frame);
            }
        }
        self.run()?;
        self.end = Some(ticks().wrapping_add((self.hz / 1000).saturating_mul(u64::from(ms))));
        Ok(())
    }
    fn run(&mut self) -> Result<()> {
        fence(Ordering::SeqCst);
        self.regs.set_byte(self.stream, 2);
        if !self.wait(10, || self.regs.byte(self.stream) & 2 != 0) {
            self.halt()?;
            return Err("stream start");
        }
        Ok(())
    }
    pub(crate) fn service(&mut self, now_ms: u64) {
        let Some(mut outputs) = self.outputs else {
            return;
        };
        self.service_input(now_ms);
        if outputs.switchable() && now_ms.wrapping_sub(self.last_sense) >= 100 {
            self.last_sense = now_ms;
            match outputs.poll(self) {
                Ok(false) => {}
                Ok(true) => {
                    self.outputs = Some(outputs);
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: HDA output DAC={:#x} pin={:#x}",
                        outputs.active.dac,
                        outputs.active.pin
                    );
                }
                Err(reason) => {
                    // The pin state or command ring can no longer be trusted.
                    // Stop DMA and invalidate the endpoint until controller reset.
                    self.invalidate_input();
                    self.outputs = None;
                    let halted = self.halt();
                    let rings = self.stop_rings();
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: HDA jack failure {reason} stream={halted:?} rings={rings:?}"
                    );
                    return;
                }
            }
        }
        if self.pcm.is_some() {
            self.service_pcm();
            return;
        }
        if let Some(end) = self.end {
            let status = self.regs.byte(self.stream + 3);
            if (ticks().wrapping_sub(end) as i64) >= 0 || status & 0x18 != 0 {
                if self.halt().is_err() || status & 0x18 != 0 {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: HDA stream fault status={status:#x}"
                    );
                }
            }
        }
    }

    pub(crate) fn stop(mut self) -> Result<()> {
        self.invalidate_input();
        let halted = self.halt();
        let rings = self.stop_rings();
        self.regs.write(INTCTL, 0);
        self.regs.write(GCTL, 0);
        let reset = self.wait(100, || self.regs.read(GCTL) & 1 == 0);
        self.pci.set_command(self.saved & !4);
        if self.pci.command() & 4 != 0 || !reset {
            return Err("controller shutdown");
        }
        halted.and(rings)
    }

    pub(crate) fn verify(&mut self) -> Result<()> {
        for hz in [440, 880] {
            self.tone(hz, 300)?;
            self.delay(240);
            let position = self.regs.read(self.stream + 4);
            let status = self.regs.byte(self.stream + 3);
            self.halt()?;
            let _ = writeln!(
                Serial::emergency(),
                "deados: HDA {hz} Hz position={position} status={status:#x}"
            );
            if position == 0 || position >= STREAM_BYTES || status & 0x18 != 0 {
                return Err("PCM progress");
            }
            self.delay(80);
        }
        Ok(())
    }
}
