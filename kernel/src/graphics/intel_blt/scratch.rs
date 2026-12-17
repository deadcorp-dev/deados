//! Gen6 copy probe and command construction. The offline rehearsal
//! and explicitly opted-in engine use the same clipping and fence image.
//! SNB PRM Vol 1 Part 2 sections 2.2.2, 4.6 and Part 5 pp. 90, 101-104, 115-123.
use super::{BATCH_END, Blit, Layout, Linear, copy};
use crate::graphics::{
    render::RasterOp,
    surface::{Format, Rect, Surface},
};

pub mod engine;
pub mod transaction;
use transaction::{Failure, Retirement, Shadow, Target};

const PAGE: u32 = 4096;
pub const PAGES: usize = 6;
pub const BYTES: usize = PAGES * PAGE as usize;
// GPU addresses only. Skip the board's 32 MiB preallocation and bound
// the scan by the 512 MiB global range in SNB PRM Vol 1 Part 2 section 4.6.
// Read the GTT alias, never dereference a page through the CPU aperture.
const START: u32 = 32 << 20;
const LIMIT: u32 = 512 << 20;

/// Graphics byte offset and the six original PTEs plus both guards.
/// Only an all-zero range is exposed as a reservation candidate.
/// The snapshot is never an ownership token.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Candidate {
    offset: u32,
    original: [u32; PAGES + 2],
}

/// Opaque to the driver. Only the RAM-backed copy check can consume a
/// nonzero, non-present range. No public conversion to Candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShadowSample(Candidate);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Survey {
    #[default]
    Unavailable,
    Found(Candidate),
    ShadowOnly(ShadowSample),
    Changed,
    Fragmented,
    NonPresent,
    Repeated,
    Mapped,
}

impl Survey {
    pub fn description(self) -> &'static str {
        match self {
            Self::Unavailable => "GGTT reads unavailable",
            Self::Found(_) => "GGTT test space found",
            Self::ShadowOnly(_) => "GGTT invalid span (CPU only)",
            Self::Changed => "GGTT changed on reread",
            Self::Fragmented => "GGTT scattered zeros",
            Self::NonPresent => "GGTT nonzero invalid entries",
            Self::Repeated => "GGTT repeated mappings",
            Self::Mapped => "GGTT all mapped",
        }
    }

    pub fn candidate(self) -> Option<Candidate> {
        match self {
            Self::Found(slot) => Some(slot),
            _ => None,
        }
    }

    pub fn rehearsal(self) -> Option<ShadowSample> {
        match self {
            Self::Found(slot) => Some(ShadowSample(slot)),
            Self::ShadowOnly(sample) => Some(sample),
            _ => None,
        }
    }

    /// Indexed by GGTT page number. Only accept eight consecutive zeros
    /// that survive a second read, including the two guards. Never treat
    /// repeated valid aliases or invalid PTEs with metadata as unused.
    pub fn read(mut read: impl FnMut(u32) -> u32) -> Self {
        let mut shadow = None;
        let mut saved = [0; PAGES + 2];
        let mut count = 0;
        let mut zeros = 0;
        let mut previous = 0;
        let mut repeated = false;
        let mut invalid = false;
        let mut scattered = false;
        for i in START / PAGE..LIMIT / PAGE {
            let pte = read(i);
            if pte == u32::MAX {
                return Self::Unavailable;
            }
            // The first guard must be an odd page for 8 KiB alignment.
            // Remember one all-invalid run but continue seeking actual zeros.
            if shadow.is_none() {
                if pte & 1 != 0 {
                    count = 0;
                } else if count != 0 || i % 2 == 1 {
                    saved[count] = pte;
                    count += 1;
                    if count == saved.len() {
                        shadow = Some(Candidate {
                            offset: (i - PAGES as u32) * PAGE,
                            original: saved,
                        });
                    }
                }
            }
            if pte != 0 {
                zeros = 0;
                invalid |= pte & 1 == 0;
                // Ignore cacheability and GFDT, retain high address bits.
                repeated |= pte & 1 != 0 && (pte ^ previous) & !0xe == 0;
                previous = pte;
                continue;
            }
            previous = 0;
            scattered = true;
            zeros += 1;
            // Keep the status page 8 KiB aligned too.
            if zeros >= PAGES + 2 && i % 2 == 0 {
                let slot = Candidate {
                    offset: (i - PAGES as u32) * PAGE,
                    original: [0; PAGES + 2],
                };
                return if slot.unchanged(read) {
                    Self::Found(slot)
                } else {
                    Self::Changed
                };
            }
        }
        if let Some(slot) = shadow {
            if slot.unchanged(read) {
                Self::ShadowOnly(ShadowSample(slot))
            } else {
                Self::Changed
            }
        } else if scattered {
            Self::Fragmented
        } else if invalid {
            Self::NonPresent
        } else if repeated {
            Self::Repeated
        } else {
            Self::Mapped
        }
    }
}

impl Candidate {
    pub fn unchanged(self, mut read: impl FnMut(u32) -> u32) -> bool {
        let first = self.offset / PAGE;
        self.original
            .iter()
            .enumerate()
            .all(|(i, &pte)| read(first - 1 + i as u32) == pte)
    }
}

// One dword per 4 KiB page. Bits 39:32 occupy 11:4, GFDT clear,
// cacheability 01 (UC), valid. Input addresses are device-visible.
pub(in crate::graphics) fn entry(address: u64) -> Option<u32> {
    if address == 0 || address >= (1 << 40) || address % u64::from(PAGE) != 0 {
        return None;
    }
    Some(address as u32 | ((address >> 32) as u32) << 4 | 3)
}

#[repr(C, align(4096))]
pub struct Backing {
    ring: [u32; 1024],
    batch: [u32; 1024],
    status: [u32; 1024],
    completion: [u32; 1024],
    source: [u8; 4096],
    target: [u8; 4096],
}
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Backing>() == BYTES);
    assert!(offset_of!(Backing, batch) == 4096);
    assert!(offset_of!(Backing, status) == 8192);
    assert!(offset_of!(Backing, completion) == 12288);
    assert!(offset_of!(Backing, source) == 16384);
    assert!(offset_of!(Backing, target) == 20480);
};

const SOURCE: usize = 4;
const TARGET: usize = 5;
const MARK: u8 = 0xa5;
const COMMAND: Blit = Blit {
    source: Rect {
        left: 2,
        top: 1,
        right: 31,
        bottom: 23,
    },
    target: Rect {
        left: -2,
        top: 2,
        right: 27,
        bottom: 24,
    },
    op: RasterOp::Copy,
};
const BATCH_START: u32 = 0x31 << 23;
const FLUSH: u32 = (0x26 << 23) | 2;
const LRI: u32 = (0x22 << 23) | 1;
const MI_MODE: u32 = 0x2209c;
const NOP_ID: u32 = 1 << 22;
const LEAD: usize = 32;
const END: usize = LEAD + 24;

/// Staged descriptors only. The caller must exclusively own the backing
/// pages. The live owner must also handle DMA translation, CPU cache
/// maintenance, fenced TLB invalidation and engine quiescence.
pub struct Plan {
    candidate: Candidate,
    entries: [u32; PAGES],
    probe: Probe,
}

/// Packet addresses are independent of contiguous table ownership.
/// Only the engine can create a probe from separate guarded mappings.
pub struct Probe {
    batch: u32,
    completion: u32,
    cookie: u64,
    src: Linear,
    dst: Linear,
}
impl Plan {
    pub fn new(candidate: Candidate, addresses: [u64; PAGES], cookie: u64) -> Option<Self> {
        if cookie == 0 {
            return None;
        }
        let mut entries = [0; PAGES];
        for (i, address) in addresses.into_iter().enumerate() {
            let pte = entry(address)?;
            if entries[..i].contains(&pte) {
                return None;
            }
            entries[i] = pte;
        }
        let base = candidate.offset;
        Some(Self {
            candidate,
            entries,
            probe: Probe::new(base + PAGE, base + 3 * PAGE, base + 4 * PAGE, cookie)?,
        })
    }

    pub fn prepare(&self, b: &mut Backing) -> Option<()> {
        self.probe.prepare(b)
    }
    pub fn matches_completion(&self, b: &Backing) -> bool {
        self.probe.matches_completion(b)
    }
}

impl Probe {
    fn new(batch: u32, completion: u32, pixels: u32, cookie: u64) -> Option<Self> {
        let linear = |offset, pitch| {
            Some(Linear {
                offset,
                mapped_bytes: PAGE,
                layout: Layout::new(32, 24, pitch, Format::Bgrx).ok()?,
            })
        };
        Some(Self {
            batch,
            completion,
            cookie,
            src: linear(pixels, 144)?,
            dst: linear(pixels + PAGE, 160)?,
        })
    }

    fn ring(&self) -> Option<[u32; 24]> {
        Some(Self::packet(
            self.batch,
            self.completion,
            copy(self.src, self.dst, COMMAND)?,
            self.cookie,
        ))
    }

    fn packet(batch: u32, completion: u32, blit: [u32; 6], cookie: u64) -> [u32; 24] {
        let mut words = [0; 24];
        // BCS_RINGBUF tail workaround. Start with a batch containing only
        // MI_BATCH_BUFFER_END. Complete a QWord store before entering the
        // bypass-fence section, which suppresses post-sync writes.
        words[..2].copy_from_slice(&[BATCH_START, batch]);
        words[2..8].copy_from_slice(&blit);
        words[8..12].copy_from_slice(&[
            FLUSH | (1 << 14),
            completion | 4,
            cookie as u32,
            (cookie >> 32) as u32,
        ]);
        words[12..].copy_from_slice(&[
            LRI,
            MI_MODE,
            0x0002_0002,
            FLUSH,
            0,
            0,
            0,
            LRI,
            MI_MODE,
            0x0002_0000,
            NOP_ID,
            0,
        ]);
        words
    }

    pub fn prepare(&self, b: &mut Backing) -> Option<()> {
        let words = self.ring()?;
        b.ring.fill(0);
        b.ring[LEAD..END].copy_from_slice(&words);
        b.batch.fill(0);
        b.batch[0] = BATCH_END;
        b.status.fill(0);
        b.completion.fill(0);
        for (i, v) in b.source.iter_mut().enumerate() {
            *v = pattern(i)
        }
        b.target.fill(MARK);
        Some(())
    }

    /// Check only a synchronized CPU snapshot. A matching cookie alone
    /// cannot authorize reuse of pages or establish that the ring is idle.
    pub fn matches_completion(&self, b: &Backing) -> bool {
        let value = u64::from(b.completion[0]) | (u64::from(b.completion[1]) << 32);
        value == self.cookie && b.completion[2..].iter().all(|&x| x == 0) && data_matches(b)
    }
}

fn pattern(i: usize) -> u8 {
    (i * 37 ^ (i >> 5) ^ 0x5a) as u8
}

// Independently derived visible region. Two clipped columns leave 27
// pixels per row. Check the source, pitch padding and end-of-page guards.
fn data_matches(b: &Backing) -> bool {
    b.source.iter().enumerate().all(|(i, &v)| v == pattern(i))
        && b.target.iter().enumerate().all(|(i, &v)| {
            let (y, x) = (i / 160, i % 160);
            v == if (2..24).contains(&y) && x < 108 {
                pattern((y - 1) * 144 + 16 + x)
            } else {
                MARK
            }
        })
}

/// Checkpoint-only rehearsal. Build the image using real resident frames
/// but keep all PTEs in RAM. Decode both operands through the shadow
/// mapping, run BasicRender and check the full pages. Never synthesize
/// a hardware completion or let the device see the physical addresses.
pub fn rehearse(b: &mut Backing, first: u64, ShadowSample(base): ShadowSample) -> Option<()> {
    let end = first.checked_add(BYTES as u64)?;
    if end > 1 << 40 {
        return None;
    }
    let addresses = core::array::from_fn(|i| first + i as u64 * 4096);
    let plan = Plan::new(base, addresses, 0x1234_5678_89ab_cdef)?;
    plan.prepare(b)?;
    let owner = CpuCopy {
        b,
        addresses,
        map: Shadow::new(base),
    };
    // This backend can never publish anything outside local RAM.
    let Retirement::Released(owner, Ok(())) = plan.execute(owner, 0) else {
        return None;
    };
    (owner.map.table == base.original && owner.map.cached == base.original).then_some(())
}

struct CpuCopy<'a> {
    map: Shadow,
    addresses: [u64; PAGES],
    b: &'a mut Backing,
}
impl Target for CpuCopy<'_> {
    fn read(&self, page: u32) -> u32 {
        self.map.read(page)
    }
    fn write(&mut self, page: u32, value: u32) {
        self.map.write(page, value)
    }
    fn invalidate(&mut self) -> bool {
        self.map.invalidate();
        true
    }

    fn start(&mut self, plan: &Plan) -> Result<(), Failure> {
        let translate = |offset| self.map.translate(offset).ok_or(Failure::Mapping);
        let b = &mut self.b;
        let stream = &b.ring[LEAD..END];
        let addresses = self.addresses;
        if translate(plan.candidate.offset)? != addresses[0]
            || translate(plan.candidate.offset + 2 * PAGE)? != addresses[2]
            || stream[0] != BATCH_START
            || translate(stream[1])? != addresses[1]
            || b.batch[0] != BATCH_END
            || translate(stream[5])? != addresses[TARGET] + 320
            || translate(stream[7])? != addresses[SOURCE] + 160
            || translate(stream[9] & !7)? != addresses[3]
            || stream[9] & 7 != 4
            || stream[4] != ((22 << 16) | 108)
            || stream[6] != 144
            || stream[3] & 0xffff != 160
        {
            return Err(Failure::Mapping);
        }
        let pixels = Surface::bind(&mut b.target, plan.probe.dst.layout)
            .and_then(|mut s| s.blit(&b.source, plan.probe.src.layout, COMMAND))
            .map_err(|_| Failure::Start)?;
        if pixels != 27 * 22 {
            return Err(Failure::Readback);
        }
        Ok(())
    }
    // The CPU copy finishes synchronously. A fence write here would be an error.
    fn progress(&mut self) -> Result<transaction::Progress, Failure> {
        Ok(transaction::Progress::CpuComplete)
    }
    fn quiesce(&mut self) -> bool {
        true
    }
    fn verify(&self, _: &Plan) -> bool {
        data_matches(self.b) && self.b.completion.iter().all(|&v| v == 0)
    }
}

#[cfg(test)]
mod tests;
