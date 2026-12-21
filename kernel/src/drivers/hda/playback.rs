//! Process-owned, polling PCM stream. The BSP serializes all operations.
use super::{
    Controller, Result, Serial, ticks,
    wire::playback::{Queue, RING_FRAMES},
};
use core::{
    fmt::Write,
    ptr::{self, addr_of_mut},
    sync::atomic::{Ordering, fence},
};
use deados_abi as abi;

pub(super) struct Stream {
    owner: u32,
    started: bool,
    failed: bool,
    checked: u64,
    moved: u64,
    queue: Queue,
}
impl Controller {
    pub(crate) fn can_register_event(&self, pid: u32) -> bool {
        self.outputs.is_some()
            && self
                .pcm
                .as_ref()
                .is_some_and(|s| s.owner == pid && !s.started && !s.failed)
    }

    pub(crate) fn period_ready(&self, pid: u32, capacity: u32) -> bool {
        // One 10 ms render period at the device rate of 48 kHz.
        self.outputs.is_some()
            && self.pcm.as_ref().is_some_and(|s| {
                s.owner == pid && s.started && !s.failed && s.queue.padding() <= capacity - 480
            })
    }

    pub(crate) fn claimed(&self) -> bool {
        self.pcm.is_some()
    }

    pub(crate) fn release_owner(&mut self, pid: u32) {
        self.release_input(pid);
        if self.pcm.as_ref().is_some_and(|s| s.owner == pid) {
            self.pcm = None;
            if self.halt().is_err() {
                let _ = writeln!(Serial::emergency(), "deados: PCM stop failed");
            }
        }
    }

    fn progress(&mut self, s: &mut Stream) -> Result<()> {
        if !s.started || s.queue.padding() == 0 {
            return Ok(());
        }
        let now = ticks();
        // Each stream register read is a bus transaction. A client polling
        // its padding sees the cursor at most one millisecond old.
        if now.wrapping_sub(s.checked) < self.hz / 1000 {
            return Ok(());
        }
        let pos = self.regs.read(self.stream + 4);
        if self.regs.byte(self.stream + 3) & 0x18 != 0 || now.wrapping_sub(s.checked) >= self.hz {
            return Err("PCM stalled or missed revolution");
        }
        s.checked = now;
        let done = s.queue.advance(pos).ok_or("PCM position")?;
        if done.first != 0 || done.second != 0 {
            s.moved = now;
        } else if now.wrapping_sub(s.moved) >= self.hz / 2 {
            return Err("PCM cursor stalled");
        }
        if s.queue.padding() == 0 {
            self.halt()?;
        } else {
            // Retire only complete frames already sent on the link. Leave
            // silence behind the cursor in case the producer falls behind.
            unsafe {
                let base = addr_of_mut!((*self.dma.as_ptr()).samples).cast::<[i16; 2]>();
                base.add(done.start).write_bytes(0, done.first);
                base.write_bytes(0, done.second);
            }
            fence(Ordering::SeqCst);
        }
        Ok(())
    }

    fn check(&mut self, s: &mut Stream) -> Result<()> {
        if s.failed {
            return Err("PCM invalidated");
        }
        if let Err(e) = self.progress(s) {
            let _ = self.halt();
            s.failed = true;
            let _ = writeln!(Serial::emergency(), "deados: {e}");
            return Err(e);
        }
        Ok(())
    }

    pub(super) fn service_pcm(&mut self) {
        if let Some(mut s) = self.pcm.take() {
            let _ = self.check(&mut s);
            self.pcm = Some(s);
        }
    }

    pub(crate) fn render(
        &mut self,
        pid: u32,
        op: u64,
        count: u64,
        capture: impl FnOnce(&mut [u8]) -> Result<()>,
    ) -> Result<u32> {
        if self.outputs.is_none() && op != abi::AUDIO_CLOSE {
            return Err("output unavailable");
        }
        if op == abi::AUDIO_PRESENT {
            return Ok(0);
        }
        if op == abi::AUDIO_OPEN && !self.claimed() {
            self.reset_stream()?;
            self.pcm = Some(Stream {
                owner: pid,
                started: false,
                failed: false,
                checked: 0,
                moved: 0,
                queue: Queue::default(),
            });
            return Ok(0);
        }
        if self.pcm.as_ref().is_none_or(|s| s.owner != pid) {
            return Err("PCM owner");
        }
        if op == abi::AUDIO_CLOSE {
            self.pcm = None;
            self.halt()?;
            return Ok(0);
        }
        let mut s = self.pcm.take().unwrap();
        let result = self
            .command(&mut s, op, count, capture)
            .map(|_| s.queue.padding());
        self.pcm = Some(s);
        result
    }

    pub(crate) fn suspend_output(&mut self) -> Result<Option<u32>> {
        let Some(pid) = self
            .pcm
            .as_ref()
            .filter(|s| s.started && !s.failed)
            .map(|s| s.owner)
        else {
            self.halt()?;
            return Ok(None);
        };
        self.render(pid, abi::AUDIO_STOP, 0, |_| Err("no samples"))?;
        Ok(Some(pid))
    }

    pub(crate) fn resume_output(&mut self, pid: u32) -> Result<()> {
        self.render(pid, abi::AUDIO_START, 0, |_| Err("no samples"))
            .map(|_| ())
    }

    fn pause(&mut self, s: &mut Stream) -> Result<()> {
        self.halt()?;
        self.progress(s)?;
        if s.queue.padding() != 0 {
            // RUN can restart at position zero on the virtual controller.
            // Reset explicitly so both hardware and software start there.
            self.reset_stream()?;
            let pending = s.queue.rebase();
            // The stream is stopped. The unplayed tail is at most AUDIO_FRAMES,
            // so even a split tail fits in the disjoint staging allocation.
            unsafe {
                let mem = self.dma.as_ptr();
                let base = addr_of_mut!((*mem).samples).cast::<[i16; 2]>();
                let tmp = addr_of_mut!((*mem).staging).cast::<[i16; 2]>();
                ptr::copy_nonoverlapping(base.add(pending.start), tmp, pending.first);
                ptr::copy_nonoverlapping(base, tmp.add(pending.first), pending.second);
                let n = pending.first + pending.second;
                ptr::copy_nonoverlapping(tmp, base, n);
                base.add(n).write_bytes(0, RING_FRAMES as usize - n);
            }
        }
        s.started = false;
        Ok(())
    }

    fn command(
        &mut self,
        s: &mut Stream,
        op: u64,
        count: u64,
        capture: impl FnOnce(&mut [u8]) -> Result<()>,
    ) -> Result<()> {
        if s.failed {
            return Err("PCM invalidated");
        }
        if op == abi::AUDIO_WRITE {
            if count == 0 || count > u64::from(abi::AUDIO_FRAMES - s.queue.padding()) {
                return Err("PCM packet size");
            }
            // The staging area is pinned, CPU-only, and disjoint from all
            // descriptor ranges. No process address is retained or given to DMA.
            let dst = unsafe {
                core::slice::from_raw_parts_mut(
                    addr_of_mut!((*self.dma.as_ptr()).staging).cast(),
                    count as usize * 4,
                )
            };
            capture(dst)?;
            // Attenuate private interleaved S16 samples before DMA publication.
            // Never modify an active descriptor or the caller's reservation.
            if self.muted || self.level == 0 {
                dst.fill(0);
            } else if self.level < 100 {
                for sample in dst.chunks_exact_mut(2) {
                    let input = i16::from_le_bytes([sample[0], sample[1]]);
                    let output = i32::from(input) * i32::from(self.level) / 100;
                    sample.copy_from_slice(&(output as i16).to_le_bytes());
                }
            }
        }
        if op == abi::AUDIO_STOP && s.started {
            let result = self.pause(s);
            s.failed = result.is_err();
            return result;
        }
        self.check(s)?;
        let empty = s.queue.padding() == 0;
        match op {
            abi::AUDIO_START if !s.started => s.started = true,
            abi::AUDIO_STOP => {
                s.started = false;
                return Ok(());
            }
            abi::AUDIO_RESET if !s.started => {
                s.queue = Queue::default();
                return Ok(());
            }
            abi::AUDIO_PADDING => return Ok(()),
            abi::AUDIO_WRITE => {
                if empty {
                    self.reset_stream()?;
                    s.queue = Queue::default();
                }
                let span = s.queue.push(count as u32).ok_or("PCM space")?;
                // While running, the tail is at most half a revolution ahead.
                // Reset and silence the entire buffer before each fresh start.
                unsafe {
                    let mem = self.dma.as_ptr();
                    let base = addr_of_mut!((*mem).samples).cast::<[i16; 2]>();
                    let src = addr_of_mut!((*mem).staging).cast::<[i16; 2]>();
                    if empty {
                        base.write_bytes(0, RING_FRAMES as usize);
                    }
                    ptr::copy_nonoverlapping(src, base.add(span.start), span.first);
                    ptr::copy_nonoverlapping(src.add(span.first), base, span.second);
                }
                fence(Ordering::SeqCst);
                if !empty || !s.started {
                    return Ok(());
                }
            }
            _ => return Err("PCM state"),
        }
        if s.queue.padding() != 0 {
            s.checked = ticks();
            s.moved = s.checked;
            if let Err(e) = self.run() {
                s.failed = true;
                return Err(e);
            }
        }
        Ok(())
    }
}
