//! Dedicated input descriptor zero. Only Start binds the ADC and runs DMA.
//! Software packets stay outside the BDL and are never mapped into a process.
use super::*;
use deados_abi::{self as abi, CAPTURE_FRAMES as FRAMES, CapturePacket};
use wire::capture::{self, Cursor, PACKETS};

const SD: u64 = 0x80;
const MAX: usize = abi::AUDIO_FRAMES as usize / FRAMES;
#[repr(C, align(128))]
pub(super) struct Memory {
    descriptors: [Descriptor; 8],
    samples: [[[i16; 2]; FRAMES]; PACKETS],
    packets: [CapturePacket; MAX],
}
const _: () = {
    assert!(offset_of!(Memory, samples) == 128);
    assert!(offset_of!(Memory, packets) == 128 + STREAM_BYTES as usize);
};

pub(super) struct Input {
    pub(super) route: capture::Input,
    dma: DmaBuffer<Memory>,
    owner: Option<u32>,
    running: bool,
    failed: bool,
    cursor: Cursor,
    origin: u64,
    checked: u64,
    moved: u64,
    fifo: u16,
    capacity: usize,
    head: usize,
    ready: usize,
    gap: bool,
}

impl Input {
    pub(super) fn new(route: capture::Input, dma: DmaBuffer<Memory>) -> Self {
        Self {
            route,
            dma,
            owner: None,
            running: false,
            failed: false,
            cursor: Cursor::default(),
            origin: 0,
            checked: 0,
            moved: 0,
            fifo: 0,
            capacity: 0,
            head: 0,
            ready: 0,
            gap: false,
        }
    }

    fn discard(&mut self) {
        self.head = 0;
        self.ready = 0;
        self.origin = 0;
        self.gap = false;
        // SAFETY: the owner has stopped DMA and the whole run is pinned.
        unsafe {
            self.dma.as_ptr().write_bytes(0, 1);
        }
        fence(Ordering::SeqCst);
    }

    fn begin(&mut self, device: &mut Controller, now: u64) -> Result<()> {
        device.configure_stream(SD, capture::TAG, self.dma.bus_address())?;
        let base = self.dma.bus_address() + offset_of!(Memory, samples) as u64;
        // SAFETY: descriptor zero is stopped and reset. Each entry addresses
        // exactly one second of contiguous stereo frames inside samples.
        unsafe {
            let mem = self.dma.as_ptr();
            addr_of_mut!((*mem).samples).write_bytes(0, 1);
            for i in 0..2 {
                (*mem).descriptors[i] = Descriptor {
                    address: base + i as u64 * u64::from(STREAM_BYTES / 2),
                    length: STREAM_BYTES / 2,
                    flags: 0,
                };
            }
        }
        self.cursor = Cursor::default();
        self.fifo = device.regs.word(SD + 16);
        // From here on even a partial routing failure needs teardown.
        self.running = true;
        self.route.enable(device)?;
        self.checked = now;
        self.moved = now;
        fence(Ordering::SeqCst);
        device.regs.set_byte(SD, 2);
        if !device.wait(10, || device.regs.byte(SD) & 2 != 0) {
            return Err("input start");
        }
        Ok(())
    }

    fn halt(&mut self, device: &mut Controller) -> Result<()> {
        if !self.running {
            return Ok(());
        }
        device.regs.set_byte(SD, 0);
        let stopped = device.wait(20, || device.regs.byte(SD) & 2 == 0);
        fence(Ordering::SeqCst);
        let disabled = self.route.disable(device);
        if !stopped {
            // RUN would not clear. Revoke bus mastering for the controller
            // rather than leave an unowned microphone writing to memory.
            device.pci.set_command(device.pci.command() & !4);
            device.outputs = None;
            return Err("input stop");
        }
        self.running = false;
        self.origin += self.cursor.received / 4;
        disabled
    }

    fn poll(&mut self, device: &Controller, now: u64) -> Result<()> {
        if !self.running || now == self.checked {
            return Ok(());
        }
        if now.wrapping_sub(self.checked) >= 1000 || device.regs.byte(SD + 3) & 0x18 != 0 {
            return Err("input overrun or DMA fault");
        }
        self.checked = now;
        let old = self.cursor.received;
        let count = self.cursor.advance(device.regs.read(SD + 4), self.fifo)?;
        if old != self.cursor.received {
            self.moved = now;
        } else if now.wrapping_sub(self.moved) >= 500 {
            return Err("input stalled");
        }
        fence(Ordering::Acquire);
        for _ in 0..count {
            if self.ready == self.capacity {
                self.pop();
                self.gap = true;
            }
            let index = (self.head + self.ready) % MAX;
            let source = ((self.cursor.copied / FRAMES as u64) % PACKETS as u64) as usize;
            let age = self.cursor.received / 4 - self.cursor.copied;
            // SAFETY: the FIFO margin leaves this complete packet behind the
            // device cursor. This single BSP producer also owns the CPU queue.
            unsafe {
                let mem = self.dma.as_ptr();
                let packet = &mut (*mem).packets[index];
                packet.position = self.origin + self.cursor.copied;
                packet.qpc =
                    (now * 10_000).saturating_sub(age * 10_000_000 / u64::from(wire::RATE));
                packet.flags = 0;
                packet.samples = addr_of_mut!((*mem).samples[source]).read_volatile();
            }
            self.cursor.copied += FRAMES as u64;
            self.ready += 1;
        }
        Ok(())
    }

    fn pop(&mut self) {
        self.head = (self.head + 1) % MAX;
        self.ready -= 1;
    }

    fn fail(&mut self, device: &mut Controller, reason: &str) {
        let stopped = self.halt(device);
        self.failed = true;
        let _ = writeln!(
            Serial::emergency(),
            "deados: HDA input fault {reason} stop={stopped:?}"
        );
    }
}

impl Controller {
    pub(crate) fn recording(&self) -> bool {
        self.input.as_ref().is_some_and(|s| s.running)
    }

    pub(crate) fn suspend_input(&mut self, now: u64) -> Result<Option<u32>> {
        let Some(pid) = self
            .input
            .as_ref()
            .filter(|s| s.running)
            .and_then(|s| s.owner)
        else {
            return Ok(None);
        };
        self.capture(pid, abi::AUDIO_STOP, 0, now, |_| Err("no packet"))?;
        // Never deliver pre-sleep packets as fresh samples. Keep the
        // owner's monotonic position and report the gap on the next read.
        let s = self.input.as_mut().unwrap();
        s.head = 0;
        s.ready = 0;
        s.gap = true;
        Ok(Some(pid))
    }

    pub(crate) fn resume_input(&mut self, pid: u32, now: u64) -> Result<()> {
        self.capture(pid, abi::AUDIO_START, 0, now, |_| Err("no packet"))
            .map(|_| ())
    }

    pub(crate) fn input_position(&self, owner: u32) -> Option<u64> {
        let s = self.input.as_ref()?;
        if s.owner != Some(owner) || s.failed {
            return None;
        }
        Some(s.origin + if s.running { s.cursor.received / 4 } else { 0 })
    }

    pub(crate) fn input_registration(&self, owner: u32) -> bool {
        self.input
            .as_ref()
            .is_some_and(|s| s.owner == Some(owner) && !s.running && !s.failed)
    }
    pub(crate) fn input_ready(&self, owner: u32) -> bool {
        self.input
            .as_ref()
            .is_some_and(|s| s.owner == Some(owner) && (s.failed || s.running && s.ready != 0))
    }
    pub(super) fn service_input(&mut self, now: u64) {
        if let Some(mut s) = self.input.take() {
            if !s.failed
                && let Err(e) = s.poll(self, now)
            {
                s.fail(self, e);
            }
            self.input = Some(s);
        }
    }
    pub(super) fn invalidate_input(&mut self) {
        if let Some(mut s) = self.input.take() {
            let _ = s.halt(self);
            if !s.running {
                s.discard();
            }
            s.failed = true;
            self.input = Some(s);
        }
    }
    pub(super) fn release_input(&mut self, owner: u32) {
        if self.input.as_ref().is_some_and(|s| s.owner == Some(owner)) {
            let _ = self.capture(owner, abi::AUDIO_CLOSE, 0, 0, |_| Err("no packet"));
        }
    }

    pub(crate) fn capture(
        &mut self,
        owner: u32,
        op: u64,
        size: u64,
        now: u64,
        deliver: impl FnOnce(&CapturePacket) -> Result<()>,
    ) -> Result<u32> {
        let mut s = self.input.take().ok_or("no microphone")?;
        let result = (|| {
            if op == abi::AUDIO_CLOSE && s.owner == Some(owner) {
                let result = s.halt(self);
                if result.is_err() {
                    s.failed = true;
                }
                if !s.running {
                    s.discard();
                }
                s.owner = None;
                return result.map(|_| 0);
            }
            if s.failed {
                return Err("capture invalidated");
            }
            if op == abi::AUDIO_PRESENT {
                return Ok(0);
            }
            if op == abi::AUDIO_OPEN && s.owner.is_none() && (4800..=48_000).contains(&size) {
                s.capacity = size as usize / FRAMES;
                s.owner = Some(owner);
                return Ok(0);
            }
            if s.owner != Some(owner) {
                return Err("input owner");
            }
            match op {
                abi::AUDIO_START if !s.running => {
                    if let Err(e) = s.begin(self, now) {
                        s.fail(self, e);
                        return Err(e);
                    }
                }
                abi::AUDIO_STOP if s.running => {
                    if let Err(e) = s.poll(self, now).and_then(|_| s.halt(self)) {
                        s.fail(self, e);
                        return Err(e);
                    }
                }
                abi::AUDIO_RESET if !s.running => s.discard(),
                abi::AUDIO_PADDING => {}
                abi::AUDIO_READ if size == size_of::<CapturePacket>() as u64 => {
                    if s.ready == 0 {
                        return Ok(0);
                    }
                    // SAFETY: only the serialized BSP accesses this CPU-only
                    // slot. Commit removal only after successful copy-out.
                    let packet = unsafe { &mut (*s.dma.as_ptr()).packets[s.head] };
                    packet.flags = u32::from(s.gap);
                    deliver(packet)?;
                    s.gap = false;
                    s.pop();
                    return Ok(FRAMES as u32);
                }
                _ => return Err("input state"),
            }
            Ok(if s.ready == 0 { 0 } else { FRAMES as u32 })
        })();
        self.input = Some(s);
        result
    }
}
