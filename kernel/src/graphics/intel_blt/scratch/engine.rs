//! Boot-exclusive Gen6 BCS. One synchronous, kernel-generated copy at a
//! time. The primary plane is never a destination before the offscreen
//! probe passes. A failed submission permanently retires the queue.
use super::{
    BYTES, Blit, END, Format, LEAD, Layout, Linear, MI_MODE, PAGE, PAGES, Probe, RasterOp, Rect,
    copy, entry,
};

pub mod rcs;

const WAKE: u32 = 0xa18c;
const ACK: u32 = 0x130090;
const THREAD: u32 = 0x13805c;
const FIFO: u32 = 0x120008;
const DROP: u32 = 0x120000;
const FAULT: u32 = 0x4294;
const TAIL: u32 = 0x22030;
const HEAD: u32 = 0x22034;
const BASE: u32 = 0x22038;
const CTL: u32 = 0x2203c;
const HWS: u32 = 0x24080;
const INSTPM: u32 = 0x220c0;
const FLUSH: u32 = 0x101008;
const GTT: u32 = 0x200000;
const STOP: u32 = 1 << 8;
const IDLE: u32 = 1 << 9;
const BEGIN: u32 = LEAD as u32 * 4;
// Each additional eight-slot gap provides six upload pages and two
// untouched guards. One page of ring space holds all commands and padding.
const EXTRA: usize = 64;
const CHUNK: usize = 6;
pub const MAX_WORDS: usize = 24 + EXTRA * 6;
const _: () = assert!(LEAD + MAX_WORDS + 32 <= 1024);
const FRONT_BYTES: u32 = 5504 * 768;
const UPLOAD_PAGES: usize = (1366usize * 768 * 4).div_ceil(4096);
const COUNT: usize = PAGES + UPLOAD_PAGES;
pub const DMA_BYTES: usize = COUNT * 4096;
pub const RING_OFFSET: usize = LEAD * 4;
pub const FENCE_OFFSET: usize = 3 * 4096;

// The OS owns this GGTT namespace only on an explicit takeover boot.
// Stay above the entire 256 MiB aperture and below 384 MiB: the Intel
// frame backend owns every translation from there to the 512 MiB limit.
// The normal, read-only survey cannot authorize a takeover.
const FIRST: u32 = (256 << 20) / PAGE;
const LIMIT: u32 = crate::graphics::intel_frame::backend::GTT_FIRST;
const _: () = assert!(LIMIT * PAGE == 384 << 20 && LIMIT * PAGE < super::LIMIT);
fn pte(index: u32) -> u32 {
    GTT + index * 4
}

pub trait Bus {
    fn read(&self, reg: u32) -> u32;
    fn write(&mut self, reg: u32, value: u32);
    fn ticks(&self) -> u64;
    fn initialize(&mut self, plan: &Probe) -> bool;
    fn span(&mut self, _scanned: u32, _invalid: u32, _aligned: usize) {}
    fn windows(&mut self, _primary: usize, _extras: usize, _pages: usize, _split: bool) {}
    fn stage(&mut self, offset: usize, pixels: &[u32], width: usize, rect: Rect);
    fn publish(&mut self, words: &[u32]);
    fn cookie(&self) -> u64;
    fn verify(&self, plan: &Probe) -> bool;
}

type Result<T> = core::result::Result<T, &'static str>;

pub struct Engine<B> {
    bus: B,
    timeout: u64,
    physical: u64,
    stolen: u32,
    base: u32,
    // DMA pages [0, mapped) normally share one guarded region.
    // In split mode the status and pixel pairs have their own regions.
    split: Option<[u32; 2]>,
    mapped: usize,
    chunk: usize,
    extra: [u32; EXTRA],
    extras: usize,
    serial: u64,
    active: bool,
    started: bool,
    render: Option<rcs::Lease>,
}

fn wait(bus: &impl Bus, timeout: u64, mut ready: impl FnMut() -> bool) -> bool {
    let start = bus.ticks();
    for _ in 0..1_000_000 {
        if ready() {
            return true;
        }
        if bus.ticks().wrapping_sub(start) >= timeout {
            break;
        }
        core::hint::spin_loop();
    }
    false
}

impl<B: Bus> Engine<B> {
    /// Differences count submissions only across a successful present.
    pub fn sequence(&self) -> u64 {
        self.serial
    }

    /// Bus ownership includes the complete GTT alias, disabled BCS and
    /// boot-pinned DMA_BYTES. Keep that run pinned even on failure.
    pub fn start(bus: B, physical: u64, stolen: u32, hz: u64) -> Result<Self> {
        if hz < 1000
            || physical == 0
            || physical % 4096 != 0
            || physical > (1u64 << 32) - DMA_BYTES as u64
            || stolen == 0
            || stolen % 4096 != 0
            || stolen > u32::MAX - (32 << 20)
            || (physical < u64::from(stolen) + (32 << 20)
                && u64::from(stolen) < physical + DMA_BYTES as u64)
        {
            return Err("BCS memory unavailable");
        }
        let mut engine = Self {
            bus,
            physical,
            stolen,
            timeout: hz / 20,
            base: 0,
            mapped: 0,
            split: None,
            chunk: CHUNK,
            extra: [0; EXTRA],
            extras: 0,
            serial: 0x4445414400000001,
            active: false,
            started: false,
            render: None,
        };
        engine.awake(|e| e.probe())?;
        engine.active = true;
        Ok(engine)
    }

    fn awake<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.bus.read(ACK) & 1 != 0 || self.bus.read(WAKE) != 0 {
            return Err("BCS wake busy");
        }
        self.bus.write(WAKE, 1);
        let result = if wait(&self.bus, self.timeout, || {
            let ack = self.bus.read(ACK);
            ack != u32::MAX && ack & 1 != 0 && self.bus.read(THREAD) & 7 == 0
        }) {
            work(self)
        } else {
            Err("BCS wake timeout")
        };
        self.bus.write(WAKE, 0);
        if !wait(&self.bus, self.timeout, || self.bus.read(ACK) & 1 == 0) {
            return Err("BCS wake release failed");
        }
        result
    }

    fn gt(&mut self, reg: u32, value: u32) -> Result<()> {
        // SNB GT FIFO has 20 entries reserved for internal traffic.
        if !wait(&self.bus, self.timeout, || {
            let free = self.bus.read(FIFO);
            free != u32::MAX && free & 127 > 20
        }) {
            return Err("BCS FIFO timeout");
        }
        self.bus.write(reg, value);
        if self.bus.read(DROP) & 0x7f != 0 {
            return Err("BCS FIFO error");
        }
        Ok(())
    }

    fn eligible(&self) -> bool {
        self.bus.read(0x203c) & 1 == 0 && self.copy_idle()
    }

    fn copy_idle(&self) -> bool {
        self.bus.read(0x1203c) & 1 == 0
            && self.bus.read(CTL) == 0
            && self.bus.read(FAULT) & 1 == 0
            && self.bus.read(DROP) & 0x7f == 0
            && self.bus.read(MI_MODE) & (IDLE | STOP | 0x8002) == IDLE
            && self.bus.read(HEAD) & 0x1ffffc == self.bus.read(TAIL)
    }

    fn flush(&mut self) -> Result<()> {
        self.bus.write(FLUSH, 1);
        if self.bus.read(FLUSH) == u32::MAX {
            return Err("BCS GGTT flush failed");
        }
        self.gt(INSTPM, 0x0020_0020)?;
        if !wait(&self.bus, self.timeout, || self.bus.read(INSTPM) & 32 == 0) {
            return Err("BCS sync timeout");
        }
        Ok(())
    }

    fn mapping(&self, i: usize) -> u32 {
        // Command, status and scratch pages use UC. The read-only upload
        // surface uses SNB LLC snooping for coherent CPU writes.
        let address = self.physical + (i * 4096) as u64;
        if i < PAGES {
            entry(address).unwrap()
        } else {
            address as u32 | 5
        }
    }

    fn slot(&self, i: usize) -> u32 {
        if i >= self.mapped {
            let j = i - self.mapped;
            self.extra[j / self.chunk] + (j % self.chunk) as u32
        } else if let Some(pairs) = self.split
            && i >= 2
        {
            pairs[i / 2 - 1] + (i % 2) as u32
        } else {
            self.base / PAGE + i as u32
        }
    }

    fn pages(&self) -> usize {
        self.mapped + self.extras * self.chunk
    }

    fn primary_regions(&self) -> usize {
        if self.split.is_some() { 3 } else { 1 }
    }

    fn guards(&self, n: usize) -> [u32; 2] {
        let (first, count) = if n >= self.primary_regions() {
            (self.extra[n - self.primary_regions()], self.chunk)
        } else if self.split.is_some() {
            (self.slot(n * 2), 2)
        } else {
            (self.base / PAGE, self.mapped)
        };
        [first - 1, first + count as u32].map(|i| self.bus.read(pte(i)))
    }

    fn probe(&mut self) -> Result<()> {
        if !self.eligible()
            || self.bus.read(HWS) != 0
            || self.bus.read(BASE) != 0
            || self.bus.read(HEAD) != 0
            || self.bus.read(TAIL) != 0
        {
            return Err("BCS already configured");
        }
        // A whole desktop is an optimization, not a prerequisite for
        // submitting the six-page probe. Keep the longest aligned gap,
        // with one non-present guard before and after the mapping.
        let mut best = 0;
        let mut run = 0;
        let mut invalid = 0;
        let mut scanned = 0;
        let mut guard = 0;
        // One candidate per independent run. Reserve an extra entry
        // because the longest run may also appear in this list.
        let mut gaps = [0; EXTRA + 1];
        let mut found = 0;
        // A four-slot run can hold two pages with both guards. Start
        // each pair at an even page so the status register bit 12 is clear.
        let mut pairs = [0; EXTRA + 3];
        let mut pair_count = 0;
        for i in FIRST..LIMIT {
            let v = self.bus.read(pte(i));
            if v == u32::MAX {
                return Err("BCS GGTT unavailable");
            }
            scanned += 1;
            if v & 1 == 0 {
                invalid += 1;
            }
            if v & 1 != 0 || (run == 0 && i % 2 == 0) {
                run = 0;
                continue;
            }
            run += 1;
            if run == 4 && pair_count < pairs.len() {
                pairs[pair_count] = i - 2;
                pair_count += 1;
            }
            if run == CHUNK + 2 && found < gaps.len() {
                gaps[found] = i - CHUNK as u32;
                found += 1;
            }
            if run > best {
                best = run;
                guard = i + 1 - run as u32;
                if best == COUNT + 2 {
                    break;
                }
            }
        }
        self.bus.span(scanned, invalid, best);
        if best < PAGES + 2 {
            if pair_count < 3 {
                return Err("BCS no private GGTT span");
            }
            // Ring/batch, HWS/completion and source/target are the only
            // adjacent pairs used by the probe. No valid PTE is displaced.
            self.base = pairs[0] * PAGE;
            self.split = Some([pairs[1], pairs[2]]);
            self.mapped = PAGES;
            self.chunk = 2;
            self.extras = pair_count - 3;
            self.extra[..self.extras].copy_from_slice(&pairs[3..pair_count]);
        } else {
            // With fewer than two spare pages, reuse both probe operands.
            self.mapped = if best < PAGES + 4 { PAGES } else { best - 2 };
            let first = guard + 1;
            self.base = first * PAGE;
            // Each six-page upload can stage four full native rows.
            // Smaller holes may collectively cover more rows per fence.
            let large = gaps[..found]
                .iter()
                .filter(|&&p| p != first)
                .count()
                .min(EXTRA);
            let small = pairs[..pair_count]
                .iter()
                .filter(|&&p| p != first)
                .count()
                .min(EXTRA);
            let candidates = if small > large * 4 {
                self.chunk = 2;
                &pairs[..pair_count]
            } else {
                &gaps[..found]
            };
            for &page in candidates {
                if page != first && self.extras < EXTRA && self.pages() + self.chunk <= COUNT {
                    self.extra[self.extras] = page;
                    self.extras += 1;
                }
            }
        }
        let count = self.pages();
        let mut snapshot = [0; COUNT];
        let saved = &mut snapshot[..count];
        let mut edges = [[0; 2]; EXTRA + 3];
        let guards = &mut edges[..self.primary_regions() + self.extras];
        for (n, pair) in guards.iter_mut().enumerate() {
            *pair = self.guards(n);
            if pair.iter().any(|v| v & 1 != 0) {
                return Err("BCS GGTT changed");
            }
        }
        for (i, v) in saved.iter_mut().enumerate() {
            *v = self.bus.read(pte(self.slot(i)));
            if *v & 1 != 0 {
                return Err("BCS GGTT changed");
            }
        }
        if saved
            .iter()
            .enumerate()
            .any(|(i, &v)| self.bus.read(pte(self.slot(i))) != v)
            || guards
                .iter()
                .enumerate()
                .any(|(n, pair)| self.guards(n) != *pair)
            || !self.eligible()
        {
            return Err("BCS GGTT changed");
        }
        let plan = Probe::new(
            self.slot(1) * PAGE,
            self.slot(3) * PAGE,
            self.slot(4) * PAGE,
            self.serial,
        )
        .ok_or("BCS bad probe layout")?;
        if !self.bus.initialize(&plan) {
            return Err("BCS probe staging failed");
        }
        let mut attempted = 0;
        let result = (|| {
            for i in 0..count {
                if self.bus.read(pte(self.slot(i))) != saved[i] {
                    return Err("BCS GGTT changed");
                }
                attempted = i + 1;
                self.bus.write(pte(self.slot(i)), self.mapping(i));
            }
            self.flush()?;
            if guards
                .iter()
                .enumerate()
                .any(|(n, pair)| self.guards(n) != *pair)
                || (0..count).any(|i| self.bus.read(pte(self.slot(i))) != self.mapping(i))
            {
                return Err("BCS GGTT readback failed");
            }
            self.bus
                .windows(self.mapped, self.extras, self.chunk, self.split.is_some());
            self.run(END as u32 * 4)?;
            if !self.bus.verify(&plan) {
                return Err("BCS pixel mismatch");
            }
            Ok(())
        })();
        // Before HWS publication we can unwind. After publication the
        // hardware status page and all DMA mappings live until power-off.
        if result.is_err() && !self.started && attempted != 0 {
            for i in (0..attempted).rev() {
                if self.bus.read(pte(self.slot(i))) == self.mapping(i) {
                    self.bus.write(pte(self.slot(i)), saved[i])
                }
            }
            self.flush()?;
            if (0..attempted).any(|i| self.bus.read(pte(self.slot(i))) != saved[i]) {
                return Err("BCS GGTT restore failed");
            }
        }
        result
    }

    fn run(&mut self, finish: u32) -> Result<()> {
        if !self.eligible() {
            return Err("BCS not idle");
        }
        let status = self.slot(2) * PAGE;
        if self.started && (self.bus.read(HWS) != status || self.bus.read(BASE) != self.base) {
            return Err("BCS ownership lost");
        }
        // Never update HEAD on an enabled ring. Start empty at the first
        // BATCH_BUFFER_START, bypassing the 32 leading padding dwords.
        self.gt(HEAD, BEGIN)?;
        self.gt(TAIL, BEGIN)?;
        self.gt(BASE, self.base)?;
        if self.bus.read(HEAD) != BEGIN
            || self.bus.read(TAIL) != BEGIN
            || self.bus.read(BASE) != self.base
        {
            return Err("BCS ring setup failed");
        }
        if !self.started {
            self.started = true;
            self.gt(HWS, status)?;
            if self.bus.read(HWS) & !1 != status {
                return Err("BCS status page failed");
            }
        }
        let result = (|| {
            self.gt(CTL, 1)?;
            if self.bus.read(CTL) != 1 {
                return Err("BCS enable failed");
            }
            self.gt(TAIL, finish)?;
            if self.bus.read(TAIL) != finish {
                return Err("BCS tail failed");
            }
            let start = self.bus.ticks();
            for _ in 0..1_000_000 {
                if self.bus.read(FAULT) & 1 != 0 {
                    return Err("BCS translation fault");
                }
                let head = self.bus.read(HEAD);
                if !(BEGIN..=finish).contains(&head) || head % 4 != 0 {
                    return Err("BCS invalid head");
                }
                if self.bus.ticks().wrapping_sub(start) >= self.timeout {
                    break;
                }
                if head == finish
                    && self.bus.cookie() == self.serial
                    && self.bus.read(MI_MODE) & IDLE != 0
                {
                    return Ok(());
                }
                core::hint::spin_loop();
            }
            Err("BCS completion timeout")
        })();
        self.gt(MI_MODE, (STOP << 16) | STOP)?;
        if !wait(&self.bus, self.timeout, || {
            let mode = self.bus.read(MI_MODE);
            mode != u32::MAX && mode & (STOP | IDLE) == STOP | IDLE
        }) {
            return Err("BCS stop timeout");
        }
        self.gt(CTL, 0)?;
        if self.bus.read(CTL) != 0 {
            return Err("BCS disable failed");
        }
        self.gt(MI_MODE, STOP << 16)?;
        if self.bus.read(MI_MODE) & (IDLE | STOP | 2) != IDLE {
            return Err("BCS stop readback failed");
        }
        result
    }

    /// The caller supplies the complete retained BGRX desktop. CPU copies
    /// are cheaper for cursor motion and sparse damage.
    /// Return only the rows actually transferred. The caller must scan
    /// out all other damaged rows, and all rows on any submission error.
    pub fn present(
        &mut self,
        layout: Layout,
        pixels: &[u32],
        rows: &[(u16, u16)],
    ) -> Result<Option<core::ops::Range<usize>>> {
        if !self.active {
            return Ok(None);
        }
        let (w, h) = layout.dimensions();
        if layout.format() != Format::Bgrx
            || layout.bytes() > FRONT_BYTES as usize
            || pixels.len() < (w * h) as usize
            || (w * h) as usize > UPLOAD_PAGES * 1024
            || rows.len() != h as usize
        {
            return Ok(None);
        }
        let mut r = Rect {
            left: w as i32,
            top: h as i32,
            right: 0,
            bottom: 0,
        };
        let mut area = 0;
        for (y, &(left, right)) in rows.iter().enumerate() {
            if left >= right {
                continue;
            }
            if right as u32 > w {
                return Ok(None);
            }
            r.left = r.left.min(left as i32);
            r.top = r.top.min(y as i32);
            r.right = r.right.max(right as i32);
            r.bottom = y as i32 + 1;
            area += i32::from(right - left);
        }
        if area < 32768 || (r.right - r.left) * (r.bottom - r.top) > area * 2 {
            return Ok(None);
        }
        let offset = if self.mapped == PAGES {
            BYTES - 2 * 4096
        } else {
            BYTES
        };
        let width = (r.right - r.left) as usize;
        let dst = Linear {
            offset: 0,
            mapped_bytes: FRONT_BYTES,
            layout,
        };
        let mut end = r.top;
        // Fail closed on any loss of ownership, including a failed wake.
        self.active = false;
        self.awake(|e| {
            if !e.eligible() || e.bus.read(HWS) != e.slot(2) * PAGE || e.bus.read(BASE) != e.base {
                return Err("BCS ownership lost");
            }
            // No other GGTT writer exists. Check both operand ranges
            // again before handing a display destination to the engine.
            if (0..e.pages()).any(|i| e.bus.read(pte(e.slot(i))) != e.mapping(i))
                || (0..layout.bytes().div_ceil(4096) as u32)
                    .any(|i| e.bus.read(pte(i)) & !14 != (e.stolen + i * PAGE) | 1)
            {
                return Err("BCS mapping changed");
            }
            // Bound synchronous work even if only one row fits. The
            // existing CPU presenter handles the unsubmitted remainder.
            for _ in 0..16 {
                // Put one SRC_COPY_BLT per independent window between
                // the standard batch start and the single post-sync store.
                // All packets are six dwords so the tail stays QWord aligned.
                let mut words = [0; MAX_WORDS];
                let mut cursor = 2;
                for n in 0..=e.extras {
                    let (start, capacity) = if n == 0 {
                        (offset, e.mapped * 4096 - offset)
                    } else {
                        ((e.mapped + (n - 1) * e.chunk) * 4096, e.chunk * 4096)
                    };
                    let lines = capacity / (4 * width);
                    if lines == 0 {
                        continue;
                    }
                    let bottom = r.bottom.min(end + lines as i32);
                    let height = bottom - end;
                    let target = Rect {
                        top: end,
                        bottom,
                        ..r
                    };
                    let src = Linear {
                        offset: e.slot(start / 4096) * PAGE,
                        mapped_bytes: capacity as u32,
                        layout: Layout::new(width as u32, height as u32, width * 4, Format::Bgrx)
                            .map_err(|_| "BCS source layout")?,
                    };
                    let source = Rect {
                        left: 0,
                        top: 0,
                        right: width as i32,
                        bottom: height,
                    };
                    let blit = copy(
                        src,
                        dst,
                        Blit {
                            source,
                            target,
                            op: RasterOp::Copy,
                        },
                    )
                    .ok_or("BCS strip layout")?;
                    words[cursor..cursor + 6].copy_from_slice(&blit);
                    cursor += 6;
                    e.bus.stage(start, pixels, w as usize, target);
                    end = bottom;
                    if end == r.bottom {
                        break;
                    }
                }
                if cursor == 2 {
                    return Err("BCS row too wide");
                }
                e.serial = e.serial.checked_add(1).ok_or("BCS fence exhausted")?;
                let packet = Probe::packet(e.slot(1) * PAGE, e.slot(3) * PAGE, [0; 6], e.serial);
                words[..2].copy_from_slice(&packet[..2]);
                let len = cursor + packet.len() - 8;
                words[cursor..len].copy_from_slice(&packet[8..]);
                e.bus.publish(&words[..len]);
                e.run((RING_OFFSET + len * 4) as u32)?;
                if end == r.bottom {
                    break;
                }
            }
            Ok(())
        })?;
        self.active = true;
        Ok(Some(r.top as usize..end as usize))
    }
}

#[cfg(test)]
mod tests;
