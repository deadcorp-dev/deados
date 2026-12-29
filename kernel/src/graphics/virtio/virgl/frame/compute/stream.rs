//! Dense uint jobs in one bounded SSBO. A published slot is immutable.
//! The CPU never selects a byte address inside the shader from user data.
use super::{Cache, Control, Out, R8, STAGE, arithmetic};
use crate::graphics::frame::{Slot, Table};
use deados_abi::{LabWords, graphics::STREAM_WORDS};
mod image;
mod pull;
mod schedule;
pub use pull::{Source, VertexFetch};
pub use schedule::{Access, Backlog, IdlePoll, Schedule, Tail};

const ID: u32 = 0x102;
const CONTEXT: u32 = 3;
const DISPATCH_BARRIER: u32 = (1 << 1) | (1 << 3) | (1 << 11);
// Keep the original result byte budget and per-owner quota. Small
// streams can share its capacity with full-size dispatches.
const OWNER_LIMIT: usize = 4;
const SLOTS: usize = 3 * OWNER_LIMIT;
const UPLOAD: u32 = 8 * STREAM_WORDS * 8;
pub const PACKET_BYTES: usize = 1 << 20;
pub const BYTES: u32 = UPLOAD + PACKET_BYTES as u32;
const _: () = assert!(STREAM_WORDS % 256 == 0 && BYTES % 4096 == 0);

// Include setup and both dispatches even at one group per launch:
// up to 256 pairs of 16-word clears and 32-word transforms.
const COMMAND_BYTES: usize = 56 << 10;
pub fn packet_fits(queued_words: usize, payload_bytes: usize) -> bool {
    const HEADER_BYTES: usize = 8 * 4;
    (PACKET_BYTES - COMMAND_BYTES - HEADER_BYTES)
        .checked_sub(payload_bytes)
        .is_some_and(|bytes| queued_words <= bytes / 4)
}

pub fn create() -> Control {
    Control::Create([ID, 0, R8, 1 << 14, BYTES, 1, 0])
}
pub fn attach(address: u64) -> Control {
    Control::Attach {
        id: ID,
        address,
        bytes: BYTES,
    }
}
pub fn link() -> Control {
    Control::Link(ID)
}

// The arithmetic cache uses 1..=64 and the image shader uses 65.
// Inline uploads to recycled output slots can race a preceding shader
// read. Clear those slots with ordered SSBO stores instead. Values and
// stamps both become zero before any new owner can address a lane.
const CLEAR_PROGRAM: u32 = 66;
const CLEAR: &[u8] = b"COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 256
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL SV[1], BLOCK_ID
DCL BUFFER[0]
DCL CONST[0]
DCL TEMP[0]
IMM[0] UINT32 {8, 3, 0, 0}
SHL TEMP[0].x, SV[1].xxxx, IMM[0].xxxx
UADD TEMP[0].x, TEMP[0].xxxx, SV[0].xxxx
SHL TEMP[0].x, TEMP[0].xxxx, IMM[0].yyyy
UADD TEMP[0].x, TEMP[0].xxxx, CONST[0].xxxx
STORE BUFFER[0].xy, TEMP[0].xxxx, IMM[0].zzzz
END\n\0";

const HEADER: &str = "COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 256
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL SV[1], BLOCK_ID
DCL BUFFER[0]
";
const ADDRESS: &str = "DCL TEMP[0..3]
IMM[0] UINT32 {8, 0, 0, 0}
IMM[1] UINT32 {0, 0, 31, 0}
SHL TEMP[0].w, SV[1].xxxx, IMM[0].xxxx
UADD TEMP[0].w, TEMP[0].wwww, SV[0].xxxx
UMIN TEMP[0].x, TEMP[0].wwww, CONST[3].yyyy
";
const PRIMARY: &str = "UMUL TEMP[0].x, TEMP[0].xxxx, CONST[3].xxxx
UADD TEMP[0].x, TEMP[0].xxxx, CONST[0].zzzz
UMUL TEMP[0].z, TEMP[0].wwww, IMM[0].xxxx
UADD TEMP[0].z, TEMP[0].zzzz, CONST[0].wwww
UADD TEMP[0].w, TEMP[0].wwww, CONST[0].xxxx
";

// A patch selects the load address before reading. Subtraction wraps
// below the interval, so a single unsigned test excludes both sides.
// Padded lanes still use the clamped parent address from HEADER.
const PATCH: &str = "UADD TEMP[2].x, TEMP[0].wwww, CONST[1].xxxx
USLT TEMP[2].y, TEMP[2].xxxx, CONST[1].yyyy
UMUL TEMP[2].x, TEMP[2].xxxx, CONST[1].zzzz
UADD TEMP[2].x, TEMP[2].xxxx, CONST[1].wwww
UCMP TEMP[0].x, TEMP[2].yyyy, TEMP[2].xxxx, TEMP[0].xxxx
";

fn shader<'a>(
    kinds: &[u32; 8],
    masked: bool,
    donor: bool,
    paired: bool,
    buf: &'a mut [u8],
) -> Option<&'a [u8]> {
    let mut at = 0;
    let mut put = |s: &str| {
        let end = at + s.len();
        buf.get_mut(at..end)?.copy_from_slice(s.as_bytes());
        at = end;
        Some(())
    };
    put(HEADER)?;
    put(if donor {
        "DCL CONST[0..4]\n"
    } else {
        "DCL CONST[0..3]\n"
    })?;
    put(ADDRESS)?;
    let merge = donor && paired;
    if paired && !merge {
        // Both views use the same clamped local lane. Uploads and
        // stamped resident results have different byte strides.
        put("UMUL TEMP[2].x, TEMP[0].xxxx, CONST[3].wwww
")?;
        put("UADD TEMP[2].x, TEMP[2].xxxx, CONST[3].zzzz
")?;
    }
    put(PRIMARY)?;
    if merge {
        // The parent supplies every word outside the edit. Subtract the
        // destination offset before computing either donor address. Map
        // all inactive lanes (including padding) to validated donor lane
        // zero. The predicate and saved parent survive arithmetic.
        put("LOAD TEMP[3].x, BUFFER[0], TEMP[0].xxxx\n")?;
        put("UADD TEMP[0].w, TEMP[0].wwww, CONST[3].zzzz\n")?;
        put("USLT TEMP[3].y, TEMP[0].wwww, CONST[3].wwww\n")?;
        put("AND TEMP[2].x, TEMP[0].wwww, TEMP[3].yyyy\n")?;
        put("UMUL TEMP[2].x, TEMP[2].xxxx, IMM[0].xxxx\n")?;
        put("UADD TEMP[0].x, TEMP[2].xxxx, CONST[4].xxxx\n")?;
        put("UADD TEMP[2].x, TEMP[2].xxxx, CONST[4].yyyy\n")?;
    } else if donor {
        // Select the address before LOAD. Even the padded lanes and
        // lanes preceding the view must never access the donor outside
        // its validated extent. The original UAV supplies their value.
        put("UADD TEMP[2].x, TEMP[0].wwww, CONST[3].zzzz\n")?;
        put("USLT TEMP[2].y, TEMP[2].xxxx, CONST[3].wwww\n")?;
        put("UMUL TEMP[2].x, TEMP[2].xxxx, IMM[0].xxxx\n")?;
        put("UADD TEMP[2].x, TEMP[2].xxxx, CONST[4].xxxx\n")?;
        put("UCMP TEMP[0].x, TEMP[2].yyyy, TEMP[2].xxxx, TEMP[0].xxxx\n")?;
    }
    // The empty program is reserved for the interval selection shader.
    if kinds[0] == 0 {
        put(PATCH)?;
    }
    put("LOAD TEMP[1].x, BUFFER[0], TEMP[0].xxxx\n")?;
    if paired {
        put("LOAD TEMP[2].x, BUFFER[0], TEMP[2].xxxx\n")?;
    }
    if masked && !merge {
        // The range is relative to the complete dispatch, including
        // earlier group splits. Integer arithmetic has no side effects.
        put("MOV TEMP[3].x, TEMP[1].xxxx\n")?;
        put("UADD TEMP[0].w, TEMP[0].wwww, CONST[3].zzzz\n")?;
        put("USLT TEMP[3].y, TEMP[0].wwww, CONST[3].wwww\n")?;
    }
    arithmetic(kinds, &mut put)?;
    if masked {
        put("UCMP TEMP[1].x, TEMP[3].yyyy, TEMP[1].xxxx, TEMP[3].xxxx\n")?;
    }
    put(super::TAIL)?;
    Some(&buf[..at])
}

#[derive(Clone, Copy)]
pub struct Patch {
    pub at: u32,
    pub len: u32,
    pub donor: Option<[u32; 2]>,
}

#[derive(Clone, Copy)]
pub enum Second {
    View([u32; 2]),
    Upload,
    Repeat,
}

#[derive(Clone, Copy)]
pub struct Job {
    pub count: u32,
    pub source: u32,
    pub first: Option<u32>,
    pub ops: [[u32; 2]; 8],
    pub patch: Option<Patch>,
    pub mask: Option<[u32; 2]>,
    pub second: Option<Second>,
}

impl Job {
    pub fn upload_words(&self) -> usize {
        if self.second.is_some() {
            return (usize::from(self.source == 0)
                + usize::from(matches!(self.second, Some(Second::Upload))))
                * self.count as usize;
        }
        if self.source == 0 {
            self.count as usize
        } else if let Some(Patch {
            len, donor: None, ..
        }) = self.patch
        {
            len as usize
        } else {
            0
        }
    }

    /// Clears consume only command space. Inline input occupies the
    /// packet's private upload range and never aliases a result slot.
    pub fn payload_bytes(&self) -> usize {
        // Paired loads are clamped before either address is calculated.
        if self.second.is_some() {
            return self.upload_words().min(STREAM_WORDS as usize * 2) * 4;
        }
        let padded = self.count.min(STREAM_WORDS).next_multiple_of(256) as usize;
        let upload = if self.source == 0 {
            padded
        } else {
            self.upload_words().min(STREAM_WORDS as usize)
        };
        upload * 4
    }

    pub fn valid(&self) -> bool {
        let arithmetic = || {
            self.ops[0][0] != 0
                && self.ops[0][0] & 128 == 0
                && LabWords::virgl_program(0, &self.ops, self.second.is_some()).is_some()
        };
        // A two-donor patch never borrows upload storage. Its dispatch
        // spans the parent, but both inputs cover only the edit length.
        if let (Some(patch), Some(second)) = (self.patch, self.second) {
            return (1..=STREAM_WORDS).contains(&self.count)
                && self.source != 0
                && self.first.is_some()
                && self.mask.is_none()
                && matches!(patch.donor, Some([id, _]) if id != 0)
                && matches!(second, Second::View([id, _]) if id != 0)
                && patch.len != 0
                && patch
                    .at
                    .checked_add(patch.len)
                    .is_some_and(|end| end <= self.count)
                && arithmetic();
        }
        (1..=STREAM_WORDS).contains(&self.count)
            && match self.second {
                None => self.first.is_none() || self.source != 0,
                Some(right) => {
                    self.patch.is_none()
                        && self.mask.is_none()
                        && self.first.is_some()
                        && (self.source != 0 || self.first == Some(0))
                        && match right {
                            Second::View([id, _]) => id != 0,
                            Second::Upload => true,
                            Second::Repeat => self.source == 0,
                        }
                }
            }
            && self.mask.is_none_or(|[at, n]| {
                self.source != 0
                    && self.patch.is_none()
                    && self.first.is_none()
                    && n > 0
                    && at.checked_add(n).is_some_and(|end| end <= self.count)
            })
            && match self.patch {
                Some(Patch { at, len: n, donor }) => {
                    self.source != 0
                        && (self.ops == [[0; 2]; 8] || donor.is_some() && arithmetic())
                        && n > 0
                        && at.checked_add(n).is_some_and(|end| end <= self.count)
                }
                None => arithmetic(),
            }
    }
}

#[derive(Clone, Copy, Default)]
struct Span {
    // The result is immutable from its producing batch through release.
    // Zero denotes a reservation whose packet has not been accepted.
    producer: u64,
    start: u32,
    bytes: u32,
    owner: u32,
    cleared: u32,
}

impl Span {
    /// Capture physical regions, not slot numbers. Release can recycle a
    /// range under another handle while the original packet is in flight.
    /// Round outwards, including all padded lanes written by a clear.
    fn regions(self) -> u64 {
        const REGION: u32 = UPLOAD / u64::BITS;
        const _: () = assert!(UPLOAD % u64::BITS == 0);
        let first = self.start / REGION;
        let last = (self.start + self.bytes - 1) / REGION;
        (u64::MAX << first) & (u64::MAX >> (63 - last))
    }

    // A smaller same-owner job can leave a cleared suffix. It carries
    // no handle or hazard and may be reclaimed even while the prefix is
    // live. Only bytes actually cleared by accepted packets qualify.
    fn capacity(self) -> u32 {
        self.bytes.max(self.cleared)
    }

    fn overlaps(self, start: u32, bytes: u32) -> bool {
        self.bytes != 0 && start < self.start + self.bytes && self.start < start + bytes
    }
}

#[derive(Default)]
pub struct Usage {
    pub live_slots: usize,
    pub live_bytes: u32,
    padding: u32,
    pub peak_padding: u32,
    pub reservations: u64,
    pub growths: u64,
    pub reclaims: u64,
    pub revoked_bytes: u64,
    pub exhausted: u64,
    pub fragmented: u64,
    pub peak_slots: usize,
    pub peak_bytes: u32,
    pub hits: u64,
    pub cleared_bytes: u64,
    pub dispatches: u64,
    pub grouped: u64,
    pub denied: u64,
}

impl Usage {
    fn reserve(&mut self, bytes: u32, words: u32) {
        self.reservations += 1;
        self.live_slots += 1;
        self.live_bytes += bytes;
        self.padding += bytes - words * 8;
        self.peak_slots = self.peak_slots.max(self.live_slots);
        self.peak_bytes = self.peak_bytes.max(self.live_bytes);
        self.peak_padding = self.peak_padding.max(self.padding);
    }

    fn release(&mut self, bytes: u32, words: u32) {
        self.live_slots -= 1;
        self.live_bytes -= bytes;
        self.padding -= bytes - words * 8;
    }
}

pub struct Streams {
    pub usage: Usage,
    slots: Table<u32, [Slot<u32>; SLOTS]>,
    programs: Cache<9>,
    bound: Option<usize>,
    image_program: bool,
    clear_program: bool,
    spans: [Span; SLOTS],
}
impl Default for Streams {
    fn default() -> Self {
        Self {
            usage: Usage::default(),
            slots: Table::new([Slot::default(); SLOTS]),
            programs: Default::default(),
            bound: None,
            image_program: false,
            clear_program: false,
            spans: [Span::default(); SLOTS],
        }
    }
}

// VirGL packet lengths have 16 bits including the inline-write fields.
// Keep the offset in bytes and split large contiguous uploads at 128 KiB.
fn upload_words(out: &mut Out<'_>, mut start: u32, words: &[u32]) -> Option<()> {
    for chunk in words.chunks(32768) {
        let bytes = (chunk.len() * 4) as u32;
        out.inline_write(ID, 0, [start, 0, bytes, 1], 0, chunk)?;
        start += bytes;
    }
    Some(())
}

/// Strip the per-lane generation stamps from a retired read transfer.
/// The guest backing is scratch, never an input to subsequent dispatches.
/// Discard the whole span on failure, even if a prefix was compacted.
pub fn compact_read(bytes: &mut [u8], id: u32) -> Option<usize> {
    if id == 0 || bytes.is_empty() || bytes.len() % 8 != 0 {
        return None;
    }
    let (words, _) = bytes.as_chunks_mut::<4>();
    let stamp = id.to_le_bytes();
    let count = words.len() / 2;
    for i in 0..count {
        if words[2 * i + 1] != stamp {
            return None;
        }
        // The destination is behind every unread pair.
        words[i] = words[2 * i];
    }
    Some(count * 4)
}

// Omitted offsets keep the original exact-extent contract.
fn range(n: u32, first: Option<u32>, count: u32) -> Option<u32> {
    match first {
        None if count == n => Some(0),
        Some(i) if count != 0 && i.checked_add(count)? <= n => Some(i),
        _ => None,
    }
}

impl Streams {
    pub fn last_handle(&self) -> u32 {
        self.slots.last_handle()
    }

    pub fn resume_after(&mut self, serial: u32) {
        self.slots.resume_after(serial);
    }

    // A bounded best-fit search. Only cache misses walk the arena.
    // Prefer unclaimed gaps. Under pressure keep just the occupied
    // prefixes and leave the largest contiguous hole available.
    fn gap(&self, bytes: u32, keep_cache: bool) -> Option<u32> {
        let mut start = 0;
        let mut best = None;
        while start + bytes <= UPLOAD {
            let next = self
                .spans
                .iter()
                .enumerate()
                .filter(|(i, s)| {
                    s.bytes != 0 && s.start >= start && (keep_cache || self.slots.occupied(*i))
                })
                .map(|(_, s)| s)
                .min_by_key(|s| s.start);
            let space = next.map_or(UPLOAD, |s| s.start) - start;
            if space == bytes {
                return Some(start);
            }
            if space > bytes && best.is_none_or(|(size, _)| space < size) {
                best = Some((space, start));
            }
            let Some(span) = next else { break };
            start = span.start
                + if keep_cache {
                    span.capacity()
                } else {
                    span.bytes
                };
        }
        best.map(|(_, start)| start)
    }

    fn allocate(&mut self, owner: u32, count: u32) -> Option<(u32, usize)> {
        let bytes = count.next_multiple_of(256) * 8;
        let rank = |i: usize| {
            let span = self.spans[i];
            if span.owner == owner {
                if span.capacity() >= bytes {
                    return (0, span.capacity());
                }
                // A smaller clear may grow only into unclaimed space.
                // Cached suffixes of other spans still have owners.
                if span.cleared != 0
                    && span.start + bytes <= UPLOAD
                    && !self.spans.iter().any(|other| {
                        other.bytes != 0
                            && other.start > span.start
                            && other.start < span.start + bytes
                    })
                {
                    return (1, u32::MAX - span.cleared);
                }
            }
            (2, span.capacity())
        };
        let (id, slot) = self.slots.insert_ranked(owner, count, OWNER_LIMIT, rank)?;
        let old = self.spans[slot];
        match rank(slot).0 {
            0 => self.usage.hits += 1,
            1 => self.usage.growths += 1,
            _ => return self.place(owner, id, slot, old, bytes),
        }
        self.spans[slot].producer = 0;
        self.spans[slot].bytes = bytes;
        Some((id, slot))
    }

    fn place(
        &mut self,
        owner: u32,
        id: u32,
        slot: usize,
        old: Span,
        bytes: u32,
    ) -> Option<(u32, usize)> {
        // Revoke the old clear record before considering a different
        // origin. If necessary reclaim idle spans, never occupied ones.
        self.spans[slot] = Span::default();
        let start = if let Some(at) = self.gap(bytes, true) {
            at
        } else if let Some(at) = self.gap(bytes, false) {
            self.usage.reclaims += 1;
            at
        } else {
            if UPLOAD - self.usage.live_bytes >= bytes {
                self.usage.fragmented += 1;
            } else {
                self.usage.exhausted += 1;
            }
            self.slots.remove(owner, id);
            self.spans[slot] = old;
            return None;
        };
        self.usage.revoked_bytes += u64::from(old.cleared);
        for (i, span) in self.spans.iter_mut().enumerate() {
            if span.overlaps(start, bytes) {
                debug_assert!(!self.slots.occupied(i));
                self.usage.revoked_bytes += u64::from(span.cleared);
                *span = Span::default();
            } else if start >= span.start + span.bytes {
                // Invalidate every borrowed suffix before it can ever be
                // grown again, including after a failed encode.
                let kept = span.cleared.min(start - span.start);
                self.usage.revoked_bytes += u64::from(span.cleared - kept);
                span.cleared = kept;
            }
        }
        self.spans[slot] = Span {
            producer: 0,
            start,
            bytes,
            owner,
            cleared: 0,
        };
        Some((id, slot))
    }

    pub fn reserve(&mut self, owner: u32, job: &Job) -> Option<Dispatch> {
        if !job.valid() {
            return None;
        }
        let source = if job.source == 0 {
            None
        } else {
            let (slot, n) = self.slots.find(owner, job.source)?;
            let first = range(n, job.first, job.count)?;
            Some(self.spans[slot].start + first * 8)
        };
        let donor = if let Some(Patch {
            len,
            donor: Some([handle, first]),
            ..
        }) = job.patch
        {
            let (slot, n) = self.slots.find(owner, handle)?;
            Some(self.spans[slot].start + range(n, Some(first), len)? * 8)
        } else {
            None
        };
        let second = if let Some(Second::View([handle, first])) = job.second {
            let (slot, n) = self.slots.find(owner, handle)?;
            let len = job.patch.map_or(job.count, |patch| patch.len);
            Some(self.spans[slot].start + range(n, Some(first), len)? * 8)
        } else {
            None
        };
        let Some((id, slot)) = self.allocate(owner, job.count) else {
            self.usage.denied += 1;
            return None;
        };
        self.usage.reserve(self.spans[slot].bytes, job.count);
        Some(Dispatch {
            access: Access::Arena(self.spans[slot].regions()),
            second,
            donor,
            owner,
            job: *job,
            source,
            slot,
            id,
        })
    }

    pub fn draw_access(&self, owner: u32, varying: u32, source: Option<Source>) -> Option<Access> {
        let regions = |id| {
            let (slot, _) = self.slots.find(owner, id)?;
            Some(self.spans[slot].regions())
        };
        let mut read = regions(varying)?;
        if let Some(source) = source {
            read |= regions(source.id)?;
            if let Some([indices, _, _]) = source.indices {
                read |= regions(indices)?;
            }
        }
        Some(Access::Frame(read))
    }

    /// Record the actual packet after encoding, including any earlier
    /// sealed packets. Never publish a fence to a recycled slot.
    pub fn submitted(&mut self, run: &Dispatch, batch: u64) -> Option<()> {
        let (slot, _) = self.slots.find(run.owner, run.id)?;
        if batch == 0 || slot != run.slot || self.spans[slot].producer != 0 {
            return None;
        }
        self.spans[slot].producer = batch;
        Some(())
    }

    pub fn producer(&self, owner: u32, id: u32) -> Option<u64> {
        let (slot, _) = self.slots.find(owner, id)?;
        let batch = self.spans[slot].producer;
        (batch != 0).then_some(batch)
    }

    pub fn release(&mut self, owner: u32, id: u32) -> Option<()> {
        let (slot, words) = self.slots.remove(owner, id)?;
        self.usage.release(self.spans[slot].bytes, words);
        Some(())
    }

    pub fn retire(&mut self, owner: u32) -> usize {
        let mut count = 0;
        while let Some((_, id, _)) = self.slots.first(owner) {
            self.release(owner, id).unwrap();
            count += 1;
        }
        // Numeric process IDs can recur. A released handle may have
        // left no live slot but its old clear record must still expire.
        for span in &mut self.spans {
            if span.owner == owner {
                *span = Span::default();
            }
        }
        count
    }

    pub fn read(&self, owner: u32, id: u32, first: Option<u32>, count: u32) -> Option<Control> {
        let (slot, n) = self.slots.find(owner, id)?;
        let first = range(n, first, count)?;
        Some(Control::ReadBuffer {
            id: ID,
            start: self.spans[slot].start + first * 8,
            bytes: count * 8,
        })
    }

    pub fn colors(&self, owner: u32, id: u32, first: u32, count: u32) -> Option<Colors> {
        let (slot, n) = self.slots.find(owner, id)?;
        (count != 0 && count % 3 == 0 && first.checked_add(count)? <= n).then(|| Colors {
            offset: self.spans[slot].start + first * 8,
            count,
        })
    }

    pub fn positions(&self, owner: u32, id: u32, first: u32, vertices: u32) -> Option<Positions> {
        let (slot, n) = self.slots.find(owner, id)?;
        let words = vertices.checked_mul(4)?;
        (vertices != 0 && vertices % 3 == 0 && first.checked_add(words)? <= n).then(|| Positions {
            offset: self.spans[slot].start + first * 8,
            count: vertices,
        })
    }

    pub fn encode(
        &mut self,
        out: &mut Out<'_>,
        run: &Dispatch,
        upload: &[u32],
        groups_x: u32,
    ) -> Option<()> {
        let start = out.used();
        let encoded = self.encode_dispatch(out, run, upload, groups_x, false);
        if encoded.is_none() {
            out.used = start;
        }
        encoded
    }

    /// The private tail ends in a stream dispatch. Keep the
    /// previous storage barrier but postpone the return to context zero
    /// until this dispatch finishes. Never edit a loaned packet.
    pub fn append(
        &mut self,
        out: &mut Out<'_>,
        run: &Dispatch,
        upload: &[u32],
        groups_x: u32,
    ) -> Option<()> {
        let end = out.used();
        let trailer = end.checked_sub(4)?;
        let start = end - 2;
        if !self.clear_program
            || out.words[trailer..end] != [36 | (1 << 16), DISPATCH_BARRIER, 28 | (1 << 16), 0]
        {
            return None;
        }
        out.used = start;
        if self
            .encode_dispatch(out, run, upload, groups_x, true)
            .is_none()
        {
            // Preserve the complete predecessor even if encoding failed
            // after writing part of the next body.
            out.used = start;
            out.packet(28, 0, &[0])?;
            return None;
        }
        self.usage.grouped += 1;
        Some(())
    }

    fn encode_dispatch(
        &mut self,
        out: &mut Out<'_>,
        run: &Dispatch,
        upload: &[u32],
        groups_x: u32,
        continuing: bool,
    ) -> Option<()> {
        let n = run.job.count;
        if groups_x == 0
            || upload.len() != run.job.upload_words()
            || self.slots.find(run.owner, run.id) != Some((run.slot, n))
        {
            return None;
        }
        // Mirror the packet cursor in upload storage. Each inline write
        // advances the cursor by at least its payload (including padding).
        // Later scratch uploads wait for this packet to retire. A
        // paired draw can only read separate result regions.
        let start_word = out.used();
        let input_words = if run.source.is_none() && run.job.second.is_none() {
            n.next_multiple_of(256) as usize
        } else {
            upload.len()
        };
        if start_word.checked_add(input_words)? > PACKET_BYTES / 4 {
            return None;
        }
        if !continuing {
            if !self.clear_program {
                out.packet(29, 0, &[CONTEXT])?;
            }
            out.packet(28, 0, &[CONTEXT])?;
            out.packet(34, 0, &[STAGE, 0, 0, BYTES, ID])?;
        }
        let target = self.spans[run.slot].start;
        let end = n.next_multiple_of(256) * 8;
        let start = self.spans[run.slot].cleared;
        let mut bound = self.bound;
        if start < end {
            if !self.clear_program {
                out.shader(CLEAR_PROGRAM, STAGE, CLEAR)?;
            }
            out.packet(31, 0, &[CLEAR_PROGRAM, STAGE])?;
            bound = None;
            let groups = (end - start) / (256 * 8);
            for group in (0..groups).step_by(groups_x as usize) {
                let base = target + start + group * 256 * 8;
                out.packet(12, 0, &[STAGE, 0, base, 0, 0, 0])?;
                out.packet(
                    37,
                    0,
                    &[256, 1, 1, groups_x.min(groups - group), 1, 1, 0, 0],
                )?;
            }
            out.packet(36, 0, &[1 << 1])?;
        }
        let kinds = run.job.ops.map(|op| op[0]);
        let mut key = [0; 9];
        key[..8].copy_from_slice(&kinds);
        let transformed = run.donor.is_some() && kinds[0] != 0;
        let masked = run.job.mask.is_some() || transformed;
        let paired = run.job.second.is_some();
        key[8] = if paired && transformed {
            4
        } else if paired {
            3
        } else {
            u32::from(masked) + u32::from(transformed)
        };
        let (slot, change) = self.programs.select(&key, &[bound]);
        let program = slot as u32 + 1;
        if let Some(evict) = change {
            if evict {
                out.destroy(4, program)?;
            }
            let mut buf = [0; 2048];
            out.shader(
                program,
                STAGE,
                shader(&kinds, masked, transformed, paired, &mut buf)?,
            )?;
        }
        if bound != Some(slot) {
            out.packet(31, 0, &[program, STAGE])?;
        }
        let (src, stride) = if let Some(offset) = run.source {
            (offset, 8)
        } else {
            let input = UPLOAD + start_word as u32 * 4;
            upload_words(out, input, &upload[..n as usize])?;
            let tail = if paired {
                0
            } else {
                n.next_multiple_of(256) - n
            };
            if tail != 0 {
                out.inline_write(
                    ID,
                    0,
                    [input + n * 4, 0, tail * 4, 1],
                    0,
                    &[0; 256][..tail as usize],
                )?;
            }
            (input, 4)
        };
        let mut constants = [0; 22];
        constants[0] = STAGE;
        constants[3] = run.id;
        constants[14] = stride;
        let secondary = match run.job.second {
            None => None,
            Some(Second::View(_)) if transformed => {
                constants[19] = run.second?;
                None
            }
            Some(Second::View(_)) => Some((run.second?, 8)),
            Some(Second::Repeat) => Some((src, stride)),
            Some(Second::Upload) => {
                let first = upload.len() - n as usize;
                let input = UPLOAD + (start_word + first) as u32 * 4;
                upload_words(out, input, &upload[first..])?;
                Some((input, 4))
            }
        };
        if let Some([at, len]) = run.job.mask {
            constants[16] = at.wrapping_neg();
            constants[17] = len;
        }
        for (dst, op) in constants[6..14].iter_mut().zip(run.job.ops) {
            *dst = op[1];
        }
        if let Some(Patch { at, len, .. }) = run.job.patch {
            let (input, stride) = if let Some(offset) = run.donor {
                (offset, 8)
            } else {
                let input = UPLOAD + start_word as u32 * 4;
                upload_words(out, input, upload)?;
                (input, 4)
            };
            if transformed {
                constants[16..19].copy_from_slice(&[at.wrapping_neg(), len, input]);
            } else {
                constants[6..10].copy_from_slice(&[at.wrapping_neg(), len, stride, input]);
            }
        }
        // One queue ticket for the entire grid. The last group writes
        // inside private padding, never exposed by read or vertex fetch.
        let groups = n.div_ceil(256);
        for group in (0..groups).step_by(groups_x as usize) {
            let base = group * 256;
            // A slice may end on the final word of the physical slot.
            // Clamp padded lanes before LOAD, even for a split grid.
            constants[15] = n - base - 1;
            constants[2] = base;
            constants[4] = src + base * stride;
            if let Some((addr, step)) = secondary {
                constants[16] = addr + base * step;
                constants[17] = step;
            }
            constants[5] = target + base * 8;
            out.packet(12, 0, &constants[..if transformed { 22 } else { 18 }])?;
            out.packet(
                37,
                0,
                &[256, 1, 1, groups_x.min(groups - group), 1, 1, 0, 0],
            )?;
        }
        // Gallium shader storage, vertex input and buffer update barriers.
        out.packet(36, 0, &[DISPATCH_BARRIER])?;
        out.packet(28, 0, &[0])?;
        // The entire dispatch, including its barrier and closing context,
        // now survives rollback. Publish its state as a unit.
        if start < end {
            self.clear_program = true;
            self.spans[run.slot].cleared = end;
            self.usage.cleared_bytes += u64::from(end - start);
        }
        self.programs.commit(slot, key, change);
        self.bound = Some(slot);
        self.usage.dispatches += 1;
        Some(())
    }
}

pub struct Dispatch {
    pub access: Access,
    second: Option<u32>,
    donor: Option<u32>,
    owner: u32,
    job: Job,
    source: Option<u32>,
    slot: usize,
    pub id: u32,
}

pub struct Colors {
    pub(crate) offset: u32,
    pub(crate) count: u32,
}

pub struct Positions {
    offset: u32,
    pub(crate) count: u32,
}

impl Positions {
    pub(crate) fn binding(&self) -> [u32; 3] {
        [32, self.offset, ID]
    }
}

impl Colors {
    pub(crate) fn binding(&self) -> [u32; 3] {
        [8, self.offset, ID]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_transfer_compacts_only_the_requested_span() {
        let id = 0x8765_4321u32;
        let mut data = [0x55; 8 + 5 * 8 + 8];
        let body = &mut data[8..48];
        let values = [0, u32::MAX, 0x8040_2010, id, 42];
        for (pair, value) in body.chunks_exact_mut(8).zip(values) {
            pair[..4].copy_from_slice(&value.to_le_bytes());
            pair[4..].copy_from_slice(&id.to_le_bytes());
        }
        let len = compact_read(body, id).unwrap();
        assert_eq!(len, 20);
        for (word, value) in body[..len].chunks_exact(4).zip(values) {
            assert_eq!(word, value.to_le_bytes());
        }
        assert_eq!(&data[..8], &[0x55; 8]);
        assert_eq!(&data[48..], &[0x55; 8]);
    }

    #[test]
    fn missing_or_stale_stamp_never_returns_a_partial_read() {
        let id = 0x0101_0101;
        for i in [4, 12, 20] {
            let mut data = [1; 24];
            data[i] = 0;
            assert_eq!(compact_read(&mut data, id), None);
        }
        assert_eq!(compact_read(&mut [], id), None);
        assert_eq!(compact_read(&mut [0; 8], 0), None);
        assert_eq!(compact_read(&mut [1; 12], id), None);
        assert_eq!(compact_read(&mut [1; 8], id), Some(4));
    }

    fn job(source: u32) -> Job {
        let mut ops = [[0; 2]; 8];
        ops[0] = [30, 7];
        Job {
            mask: None,
            second: None,
            patch: None,
            count: 576,
            first: None,
            source,
            ops,
        }
    }

    #[test]
    fn physical_regions_survive_name_reuse_and_cover_all_vertex_sources() {
        const SIZE: u32 = UPLOAD / 64;
        let mask = |start, bytes| {
            Span {
                start,
                bytes,
                ..Default::default()
            }
            .regions()
        };
        assert_eq!(mask(0, UPLOAD), u64::MAX);
        assert_eq!(mask(SIZE - 2048, 4096), 3);
        assert_eq!(mask(UPLOAD - SIZE, SIZE), 1 << 63);
        let mut streams = Streams::default();
        let whole = Job {
            count: SIZE / 8,
            ..job(0)
        };
        let varying = streams.reserve(5, &whole).unwrap();
        let position = streams.reserve(5, &whole).unwrap();
        let indices = streams.reserve(5, &whole).unwrap();
        let source = Some(Source {
            id: position.id,
            first_word: 0,
            clip: deados_abi::graphics::StreamClip::Gl,
            ends: None,
            indices: Some([indices.id, 0, 2]),
        });
        let read = streams.draw_access(5, varying.id, source).unwrap();
        assert_eq!(read, Access::Frame(7));
        assert_eq!(streams.draw_access(6, varying.id, source), None);
        streams.release(5, indices.id).unwrap();
        assert_eq!(streams.draw_access(5, varying.id, source), None);
        let next = streams.reserve(5, &whole).unwrap();
        assert_ne!(next.id, indices.id);
        let mut s = Schedule::default();
        s.submit(false, read).unwrap();
        assert!(!s.can_pair(next.access));
        assert!(s.can_pair(streams.reserve(6, &whole).unwrap().access));
    }

    #[test]
    fn read_depends_on_its_own_generation_even_with_sealed_work_behind_it() {
        let mut streams = Streams::default();
        let mut schedule = Schedule::default();
        let a = streams.reserve(5, &job(0)).unwrap();
        assert!(streams.producer(5, a.id).is_none());
        assert!(streams.submitted(&a, 0).is_none());
        schedule.submit(false, Access::Arena(u64::MAX)).unwrap();
        streams.submitted(&a, schedule.fence(false)).unwrap();
        let b = streams.reserve(6, &job(0)).unwrap();
        streams.submitted(&b, schedule.fence(true)).unwrap();
        assert!(streams.submitted(&a, schedule.fence(true)).is_none());
        assert!(streams.producer(6, a.id).is_none());
        let producer = streams.producer(5, a.id).unwrap();
        assert!(producer < streams.producer(6, b.id).unwrap());
        schedule
            .read(producer, streams.read(5, a.id, Some(12), 15).unwrap())
            .unwrap();
        assert!(schedule.ready_read().is_none());
        schedule.complete(0).unwrap();
        assert!(schedule.ready_read().is_some());
        assert!(schedule.submit(false, Access::Arena(u64::MAX)).is_err());
        schedule.complete(0).unwrap();
        schedule.submit(false, Access::Arena(u64::MAX)).unwrap();
        streams.release(5, a.id).unwrap();
        let c = streams.reserve(5, &job(0)).unwrap();
        assert_eq!(a.slot, c.slot);
        assert!(streams.producer(5, c.id).is_none());
        assert!(streams.submitted(&a, 3).is_none());
        streams.submitted(&c, 3).unwrap();
        assert_eq!(streams.producer(5, c.id), Some(3));
        assert!(streams.producer(5, a.id).is_none());
        streams.retire(5);
        assert!(streams.producer(5, c.id).is_none());
    }

    #[test]
    fn patch_payload_and_ownership_are_checked_before_booking_a_slot() {
        let mut streams = Streams::default();
        let source = streams.reserve(5, &job(0)).unwrap().id;
        let patch = Job {
            mask: None,
            second: None,
            source,
            count: 504,
            first: Some(72),
            ops: [[0; 2]; 8],
            patch: Some(Patch {
                at: 499,
                len: 5,
                donor: None,
            }),
        };
        assert_eq!(patch.upload_words(), 5);
        assert_eq!(patch.payload_bytes(), 20);
        for span in [[499, 6], [1, 0], [u32::MAX, 1]] {
            assert!(
                streams
                    .reserve(
                        5,
                        &Job {
                            patch: Some(Patch {
                                at: span[0],
                                len: span[1],
                                donor: None
                            }),
                            ..patch
                        }
                    )
                    .is_none()
            );
        }
        assert!(streams.reserve(6, &patch).is_none());
        assert!(
            streams
                .reserve(
                    5,
                    &Job {
                        first: Some(73),
                        ..patch
                    }
                )
                .is_none()
        );
        let other = streams.reserve(6, &job(0)).unwrap().id;
        let copy = |id, first| Job {
            patch: Some(Patch {
                at: 499,
                len: 5,
                donor: Some([id, first]),
            }),
            ..patch
        };
        assert!(streams.reserve(5, &copy(other, 0)).is_none());
        assert!(streams.reserve(5, &copy(source, 572)).is_none());
        let merge = streams.reserve(5, &copy(source, 571)).unwrap();
        assert_eq!(merge.donor, Some(571 * 8));
        assert_eq!(merge.job.upload_words(), 0);
        let run = streams.reserve(5, &patch).unwrap();
        let mut buf = [0; 4096];
        let mut out = Out::new(&mut buf);
        assert!(streams.encode(&mut out, &run, &[1; 4], 1).is_none());
        assert!(streams.encode(&mut out, &run, &[1; 5], 1).is_some());
        assert!(
            out.words()
                .windows(4)
                .any(|s| s == [499u32.wrapping_neg(), 5, 4, UPLOAD])
        );
    }

    #[test]
    fn transformed_copy_uses_one_free_slot_and_rejects_stale_donors() {
        let mut streams = Streams::default();
        let a = streams.reserve(7, &job(0)).unwrap().id;
        let b = streams.reserve(7, &job(a)).unwrap().id;
        let c = streams.reserve(7, &job(b)).unwrap().id;
        let copy = Job {
            ops: [[82 | 256, 0]; 8],
            patch: Some(Patch {
                at: 11,
                len: 504,
                donor: Some([a, 72]),
            }),
            ..job(b)
        };
        let merged = streams.reserve(7, &copy).unwrap();
        assert_eq!(merged.job.upload_words(), 0);
        assert!(streams.reserve(7, &copy).is_none());
        let mut packet = [0; 4096];
        let mut out = Out::new(&mut packet);
        streams.encode(&mut out, &merged, &[], 1).unwrap();
        assert_eq!(
            out.words()
                .windows(3)
                .filter(|v| *v == [11u32.wrapping_neg(), 504, 72 * 8])
                .count(),
            3
        );
        streams.release(7, a).unwrap();
        assert!(streams.reserve(7, &copy).is_none());
        assert!(streams.read(7, c, None, 576).is_some());
        assert_eq!(streams.retire(7), 3);
        assert!(streams.read(7, merged.id, None, 576).is_none());
    }

    #[test]
    fn longest_variable_shift_program_fits_and_respects_the_write_mask() {
        for (masked, donor, paired) in [
            (true, true, false),
            (true, false, false),
            (false, false, true),
        ] {
            let code = if paired { 41 | 512 } else { 85 | 256 };
            let mut buf = [0; 2048];
            let text =
                core::str::from_utf8(shader(&[code; 8], masked, donor, paired, &mut buf).unwrap())
                    .unwrap();
            assert!(text.contains("IMM[1] UINT32 {0, 0, 31, 0}"));
            assert_eq!(text.matches("AND TEMP[3].z,").count(), 8);
            assert_eq!(text.contains("UCMP TEMP[1].x, TEMP[3].yyyy"), masked);
        }
    }

    #[test]
    fn exact_paired_uploads_and_resident_ranges_use_separate_strides() {
        for (cpu, other, uploads) in [
            (true, Second::Upload, 2usize),
            (false, Second::Upload, 1),
            (true, Second::View([1, 63]), 1),
            (true, Second::Repeat, 1),
        ] {
            let mut s = Streams::default();
            let id = s.reserve(8, &job(0)).unwrap().id;
            assert_eq!(id, 1);
            let mut pair = Job {
                first: Some(if cpu { 0 } else { 11 }),
                count: 513,
                second: Some(other),
                ..job(if cpu { 0 } else { id })
            };
            pair.ops[0] = [30 | 512, 0];
            assert!(
                !Job {
                    source: 0,
                    first: Some(1),
                    ..pair
                }
                .valid()
            );
            assert!(
                !Job {
                    source: id,
                    second: Some(Second::Repeat),
                    ..pair
                }
                .valid()
            );
            let run = s.reserve(8, &pair).unwrap();
            let n = 513 * uploads;
            assert_eq!((pair.upload_words(), pair.payload_bytes()), (n, n * 4));
            let mut packet = [0; 4096];
            let mut out = Out::new(&mut packet);
            assert!(s.encode(&mut out, &run, &[1; 1026][..n - 1], 1).is_none());
            assert_eq!(out.used(), 0);
            s.encode(&mut out, &run, &[1; 1026][..n], 1).unwrap();
            let mut words = out.words();
            let mut groups = 0;
            let mut writes = 0;
            let a = run.source.unwrap_or(UPLOAD);
            let b = run.second.unwrap_or(if uploads == 2 {
                UPLOAD + 513 * 4
            } else {
                UPLOAD
            });
            let left_stride = if cpu { 4 } else { 8 };
            let right_stride = if run.second.is_some() { 8 } else { 4 };
            while !words.is_empty() {
                let size = 1 + (words[0] >> 16) as usize;
                match words[0] & 255 {
                    9 => writes += 1,
                    12 if size == 19 => {
                        let lane = 256 * groups;
                        assert_eq!(words[5], a + lane * left_stride);
                        assert_eq!(
                            &words[15..19],
                            &[
                                left_stride,
                                512 - lane,
                                b + lane * right_stride,
                                right_stride
                            ]
                        );
                        groups += 1;
                    }
                    _ => (),
                }
                words = &words[size..];
            }
            assert_eq!((groups, writes), (3, uploads));
        }
    }

    #[test]
    fn paired_views_validate_both_generations_and_split_without_uploads() {
        let mut streams = Streams::default();
        let right = streams.reserve(7, &job(0)).unwrap().id;
        let left = streams.reserve(7, &job(0)).unwrap().id;
        let foreign = streams.reserve(8, &job(0)).unwrap().id;
        let mut pair = Job {
            first: Some(11),
            count: 513,
            second: Some(Second::View([right, 63])),
            ..job(left)
        };
        assert!(!pair.valid());
        pair.ops[0] = [deados_abi::WORD_WRITE_SECOND | 82, 3];
        pair.ops[1] = [87 | 512, 0];
        assert!(
            !Job {
                first: None,
                ..pair
            }
            .valid()
        );
        assert!(
            !Job {
                second: None,
                ..pair
            }
            .valid()
        );
        assert!(
            !Job {
                mask: Some([0, 1]),
                ..pair
            }
            .valid()
        );
        assert!(
            !Job {
                patch: Some(Patch {
                    at: 0,
                    len: 1,
                    donor: None
                }),
                ..pair
            }
            .valid()
        );
        for view in [[foreign, 0], [0, 0], [right, 64], [right, u32::MAX]] {
            assert!(
                streams
                    .reserve(
                        7,
                        &Job {
                            second: Some(Second::View(view)),
                            ..pair
                        }
                    )
                    .is_none()
            );
        }
        let run = streams.reserve(7, &pair).unwrap();
        assert_eq!(run.job.payload_bytes(), 0);
        let src = run.source.unwrap();
        let second = run.second.unwrap();
        assert!(second < src);
        let mut packet = [0; 4096];
        let mut out = Out::new(&mut packet);
        streams.encode(&mut out, &run, &[], 1).unwrap();
        let mut words = out.words();
        let mut groups = 0;
        let mut barrier = false;
        while !words.is_empty() {
            let n = 1 + (words[0] >> 16) as usize;
            match words[0] & 255 {
                9 => panic!("unexpected inline upload"),
                12 if n == 19 => {
                    let lane = 256 * groups;
                    assert_eq!(words[3], lane);
                    assert_eq!(words[5], src + lane * 8);
                    assert_eq!(words[16], 512 - lane);
                    assert_eq!(words[17], second + lane * 8);
                    assert_eq!(words[18], 8);
                    groups += 1;
                }
                36 if groups == 3 => barrier = words[1] & (1 << 1) != 0,
                _ => (),
            }
            words = &words[n..];
        }
        assert_eq!(groups, 3);
        assert!(barrier);
        streams.release(7, right).unwrap();
        assert!(streams.reserve(7, &pair).is_none());
        assert!(
            streams
                .reserve(
                    7,
                    &Job {
                        second: Some(Second::View([left, 63])),
                        ..pair
                    }
                )
                .is_some()
        );
    }

    #[test]
    fn paired_edit_checks_each_generation_and_preserves_split_lane_origins() {
        let mut streams = Streams::default();
        let parent = streams.reserve(7, &job(0)).unwrap();
        let a = streams.reserve(7, &job(0)).unwrap();
        let b = streams.reserve(7, &job(0)).unwrap();
        let mut edit = Job {
            count: 528,
            first: Some(19),
            patch: Some(Patch {
                at: 11,
                len: 504,
                donor: Some([a.id, 72]),
            }),
            second: Some(Second::View([b.id, 71])),
            ..job(parent.id)
        };
        edit.ops[0] = [30 | 512, 0];
        edit.ops[1] = [87 | 256, 0];
        assert_eq!(edit.upload_words(), 0);
        assert!(edit.valid());
        assert!(streams.reserve(8, &edit).is_none());
        for bad in [
            Second::Repeat,
            Second::Upload,
            Second::View([0, 0]),
            Second::View([b.id, 73]),
        ] {
            assert!(
                streams
                    .reserve(
                        7,
                        &Job {
                            second: Some(bad),
                            ..edit
                        }
                    )
                    .is_none()
            );
        }
        for (at, len, offset) in [(25, 504, 0), (0, 0, 0), (0, 504, 73), (u32::MAX, 2, 0)] {
            let patch = Some(Patch {
                at,
                len,
                donor: Some([a.id, offset]),
            });
            assert!(streams.reserve(7, &Job { patch, ..edit }).is_none());
        }
        let run = streams.reserve(7, &edit).unwrap();
        let mut packet = [0; 4096];
        let mut out = Out::new(&mut packet);
        streams.encode(&mut out, &run, &[], 1).unwrap();
        let mut commands = out.words();
        let mut group = 0;
        while !commands.is_empty() {
            let n = 1 + (commands[0] >> 16) as usize;
            if commands[0] & 255 == 12 && n == 23 {
                assert_eq!(commands[3], group * 256);
                assert_eq!(commands[5], run.source.unwrap() + group * 256 * 8);
                assert_eq!(commands[16], 527 - group * 256);
                assert_eq!(
                    &commands[17..21],
                    &[
                        11u32.wrapping_neg(),
                        504,
                        run.donor.unwrap(),
                        run.second.unwrap()
                    ]
                );
                group += 1;
            }
            commands = &commands[n..];
        }
        assert_eq!(group, 3);
        assert_eq!(streams.usage.dispatches, 1);
        streams.release(7, run.id).unwrap();
        streams.release(7, b.id).unwrap();
        assert!(streams.reserve(7, &edit).is_none());
    }

    #[test]
    fn paired_edit_keeps_all_variable_shifts_in_the_shader_budget() {
        let mut buf = [0; 2048];
        let text = shader(&[85 | 512; 8], true, true, true, &mut buf).unwrap();
        let text = core::str::from_utf8(text).unwrap();
        let safe = text
            .find("AND TEMP[2].x, TEMP[0].wwww, TEMP[3].yyyy")
            .unwrap();
        for address in ["CONST[4].xxxx", "CONST[4].yyyy"] {
            assert!(text.find(address).unwrap() > safe);
        }
        assert_eq!(text.matches("USHR TEMP").count(), 8);
        assert_eq!(text.matches("LOAD ").count(), 3);
        assert!(text.contains("UCMP TEMP[1].x, TEMP[3].yyyy"));
    }

    #[test]
    fn masked_arithmetic_has_private_program_and_global_split_bounds() {
        let mut streams = Streams::default();
        let id = streams.reserve(7, &job(0)).unwrap().id;
        let masked = Job {
            mask: Some([67, 277]),
            ..job(id)
        };
        assert_eq!(masked.upload_words(), 0);
        for span in [[576, 1], [1, 0], [u32::MAX, 1]] {
            assert!(
                streams
                    .reserve(
                        7,
                        &Job {
                            mask: Some(span),
                            ..masked
                        }
                    )
                    .is_none()
            );
        }
        assert!(
            !Job {
                source: 0,
                ..masked
            }
            .valid()
        );
        assert!(
            !Job {
                first: Some(0),
                ..masked
            }
            .valid()
        );
        assert!(streams.reserve(8, &masked).is_none());
        let ordinary = streams.reserve(7, &job(id)).unwrap();
        let run = streams.reserve(7, &masked).unwrap();
        let mut packet = [0; 4096];
        let mut out = Out::new(&mut packet);
        streams.encode(&mut out, &ordinary, &[], 1).unwrap();
        let before = streams.bound;
        let start = out.used();
        streams.encode(&mut out, &run, &[], 1).unwrap();
        assert_ne!(before, streams.bound);
        let mut words = &out.words()[start..];
        let mut groups = 0;
        while !words.is_empty() {
            let n = 1 + (words[0] >> 16) as usize;
            assert_ne!(words[0] & 255, 9);
            if words[0] & 255 == 12 && n == 19 {
                assert_eq!(words[3], 256 * groups);
                assert_eq!(&words[17..19], &[67u32.wrapping_neg(), 277]);
                groups += 1;
            }
            words = &words[n..];
        }
        assert_eq!(groups, 3);
    }

    #[test]
    fn range_jobs_keep_both_ends_inside_the_source_generation() {
        let mut streams = Streams::default();
        let id = streams.reserve(7, &job(0)).unwrap().id;
        let sub = Job {
            count: 17,
            first: Some(559),
            ..job(id)
        };
        let run = streams.reserve(7, &sub).unwrap();
        assert_eq!(run.source, Some(559 * 8));
        assert!(matches!(
            streams.read(7, id, Some(559), 17),
            Some(Control::ReadBuffer {
                start: 4472,
                bytes: 136,
                ..
            })
        ));
        let mut encoded = [0; 18];
        let transfer = streams.read(7, id, Some(559), 17).unwrap();
        assert_eq!(transfer.encode(1, &mut encoded), Some(18));
        assert_eq!((encoded[6], encoded[9], encoded[12]), (4472, 136, 4472));
        for first in [Some(560), Some(u32::MAX), None] {
            assert!(streams.reserve(7, &Job { first, ..sub }).is_none());
            assert!(streams.read(7, id, first, 17).is_none());
        }
        assert!(streams.reserve(7, &Job { source: 0, ..sub }).is_none());
        assert!(streams.reserve(8, &sub).is_none());
    }

    #[test]
    fn streams_enforce_generation_owner_extent_and_quota() {
        let mut streams = Streams::default();
        for n in [0, STREAM_WORDS + 1] {
            assert!(streams.reserve(5, &Job { count: n, ..job(0) }).is_none());
        }
        let mut bad = job(0);
        bad.ops[0] = [128, 0];
        assert!(!bad.valid());
        bad.ops[0] = [542, 0];
        assert!(!bad.valid());
        let a = streams.reserve(5, &job(0)).unwrap().id;
        assert!(streams.reserve(6, &job(a)).is_none());
        assert!(
            streams
                .reserve(
                    5,
                    &Job {
                        count: 575,
                        ..job(a)
                    }
                )
                .is_none()
        );
        assert!(streams.read(6, a, None, 576).is_none());
        assert!(streams.read(5, a, None, 575).is_none());
        assert!(streams.colors(5, a, u32::MAX, 3).is_none());
        assert!(streams.colors(5, a, 574, 3).is_none());
        assert!(streams.colors(5, a, 573, 3).is_some());
        assert!(streams.positions(5, a, 564, 3).is_some());
        assert!(streams.positions(5, a, 565, 3).is_none());
        assert!(streams.positions(5, a, 0, u32::MAX).is_none());
        assert!(streams.positions(5, a, u32::MAX, 3).is_none());
        assert!(streams.positions(6, a, 0, 3).is_none());
        assert!(streams.release(6, a).is_none());
        for _ in 1..4 {
            streams.reserve(5, &job(a)).unwrap();
        }
        assert!(streams.reserve(5, &job(a)).is_none());
        streams.release(5, a).unwrap();
        assert!(streams.positions(5, a, 0, 3).is_none());
        let b = streams.reserve(6, &job(0)).unwrap().id;
        assert_ne!(a, b);
        assert!(streams.read(5, a, None, 576).is_none());
        assert_eq!(streams.retire(5), 3);
        assert!(streams.read(6, b, None, 576).is_some());
    }

    #[test]
    fn image_dispatch_checks_owner_bounds_and_reuses_the_program() {
        let mut streams = Streams::default();
        let id = streams.reserve(3, &job(0)).unwrap().id;
        let layout = 5 | deados_abi::graphics::STREAM_BGRA;
        assert!(streams.image(3, id, 563, 3, 3, layout).is_some());
        assert!(streams.image(3, id, 564, 3, 3, layout).is_none());
        assert!(streams.image(3, id, 0, 3, 3, 2).is_none());
        assert!(streams.image(3, id, 0, 3, 4, u32::MAX).is_none());
        assert!(streams.image(4, id, 0, 1, 1, 1).is_none());
        for (start, w, h) in [(0, 0, 1), (0, u32::MAX, 2), (u32::MAX, 1, 1), (16, 17, 33)] {
            assert!(streams.image(3, id, start, w, h, w).is_none());
        }
        let mut packet = [0; 2048];
        let mut out = Out::new(&mut packet);
        for overwrite in [false, true] {
            let image = streams.image(3, id, 15, 17, 33, 17).unwrap();
            streams
                .store_image(&mut out, image, 2, overwrite, [3, 5], 2)
                .unwrap();
        }
        let mut words = out.words();
        let mut launches = 0;
        let mut creates = 0;
        let mut barriers = 0;
        let mut unbinds = 0;
        while let Some((&header, tail)) = words.split_first() {
            let (body, next) = tail.split_at((header >> 16) as usize);
            match header & 255 {
                1 => creates += 1,
                12 => assert_eq!(
                    body,
                    [STAGE, 0, (launches % 2) * 512, 17, 561, 120, 3, 5, 17, 0]
                ),
                37 => {
                    assert_eq!(body[3], 2 - launches % 2);
                    launches += 1;
                }
                36 => {
                    assert_eq!(body, [if barriers == 1 { 256 } else { 386 }]);
                    assert_eq!(launches, if barriers == 2 { 4 } else { 2 });
                    barriers += 1;
                }
                35 if body[6] == 0 => unbinds += 1,
                17 | 9 => panic!("unexpected copy or inline upload"),
                _ => {}
            }
            words = next;
        }
        assert_eq!((creates, launches, barriers, unbinds), (1, 4, 3, 2));
        streams.release(3, id).unwrap();
        assert!(streams.image(3, id, 0, 1, 1, 1).is_none());
    }

    #[test]
    fn packet_capacity_tracks_each_upload_and_resident_source() {
        let full = Job {
            count: STREAM_WORDS,
            ..job(0)
        };
        let resident = Job { source: 1, ..full };
        assert!(packet_fits(0, full.payload_bytes()));
        assert!(packet_fits(100_000, full.payload_bytes()));
        assert!(!packet_fits(200_000, full.payload_bytes()));
        assert!(packet_fits(100_000, resident.payload_bytes()));
        assert!(packet_fits(210_000, job(0).payload_bytes()));
        assert!(packet_fits(210_000, resident.payload_bytes()));
        assert!(!packet_fits(250_000, resident.payload_bytes()));
        assert!(!packet_fits(PACKET_BYTES / 4, 0));
        assert!(!packet_fits(0, usize::MAX));
        assert_eq!(job(0).payload_bytes(), 3 * 256 * 4);
        assert_eq!(resident.payload_bytes(), 0);

        // Use the advertised reservation itself as the encoder's limit.
        extern crate std;
        let mut streams = Streams::default();
        let run = streams.reserve(1, &full).unwrap();
        let mut packet = std::vec![0; PACKET_BYTES / 4 - 8];
        let used = packet.len() - (full.payload_bytes() + COMMAND_BYTES) / 4;
        assert!(packet_fits(used, full.payload_bytes()));
        assert!(!packet_fits(used + 1, full.payload_bytes()));
        let mut out = Out::resume(&mut packet, used).unwrap();
        streams
            .encode(&mut out, &run, &std::vec![7; STREAM_WORDS as usize], 1)
            .unwrap();
    }

    #[test]
    fn queued_uploads_remain_disjoint_until_the_packet_fence() {
        let mut streams = Streams::default();
        let mut packet = [0; 8192];
        let mut used = 0;
        for count in [128, 64] {
            let mut out = Out::resume(&mut packet, used).unwrap();
            let run = streams.reserve(1, &Job { count, ..job(0) }).unwrap();
            streams
                .encode(&mut out, &run, &[9; 128][..count as usize], 1)
                .unwrap();
            used = out.used();
        }
        let mut words = &packet[..used];
        let mut end = UPLOAD;
        let mut written = 0;
        let mut dispatches = 0;
        while !words.is_empty() {
            if words[0] & 255 == 9 && words[6] >= UPLOAD {
                assert!(words[6] >= end);
                end = words[6] + words[9];
                written += words[9];
            }
            if words[0] & 255 == 12 && words[0] >> 16 == 18 {
                let src = words[5];
                assert_eq!(written, 256 * 4);
                assert_eq!(src + written, end);
                assert!(end <= BYTES);
                written = 0;
                dispatches += 1;
            }
            words = &words[1 + (words[0] >> 16) as usize..];
        }
        assert_eq!(dispatches, 2);
    }

    #[test]
    fn growing_private_stream_clears_only_the_uninitialized_tail() {
        let mut streams = Streams::default();
        let mut packet = [0; 4096];
        let input = [3; 2048];
        for count in (1..=8).map(|groups| groups * 256 - 7) {
            let run = streams.reserve(17, &Job { count, ..job(0) }).unwrap();
            let span = streams.spans[run.slot];
            assert_eq!(span.start, 0);
            assert_eq!(span.cleared, span.bytes - 2048);
            let mut short = [0; 5];
            let data = &input[..count as usize];
            assert!(
                streams
                    .encode(&mut Out::new(&mut short), &run, data, 256)
                    .is_none()
            );
            assert_eq!(streams.spans[run.slot].cleared, span.cleared);
            streams
                .encode(&mut Out::new(&mut packet), &run, data, 256)
                .unwrap();
            streams.release(17, run.id).unwrap();
        }
        assert_eq!(streams.usage.cleared_bytes, 16384);
        assert_eq!(streams.usage.growths, 7);
        assert_eq!(streams.usage.peak_padding, 56);
        assert_eq!(
            (
                streams.usage.live_slots,
                streams.usage.live_bytes,
                streams.usage.padding
            ),
            (0, 0, 0)
        );
        let last = streams.reserve(17, &job(0)).unwrap();
        // Another owner cannot overwrite even a cached suffix during growth.
        let adjacent = streams.reserve(21, &job(0)).unwrap();
        assert_eq!(streams.spans[adjacent.slot].start, 16384);
        assert_eq!(streams.spans[adjacent.slot].cleared, 0);
        streams.release(17, last.id).unwrap();
        let larger = streams
            .reserve(
                17,
                &Job {
                    count: 2304,
                    ..job(0)
                },
            )
            .unwrap();
        assert!(streams.spans[larger.slot].start >= 16384 + 6144);
        assert_eq!(streams.spans[larger.slot].cleared, 0);
    }

    #[test]
    fn alternating_sizes_preserve_private_clear_until_reclaimed() {
        let mut streams = Streams::default();
        let large = Job {
            count: 1024,
            ..job(0)
        };
        let small = Job {
            count: 256,
            ..job(0)
        };
        let mut packet = [0; 4096];
        for i in 0..16 {
            let job = if i % 2 == 0 { large } else { small };
            let run = streams.reserve(1, &job).unwrap();
            let mut out = Out::new(&mut packet);
            streams
                .encode(&mut out, &run, &[1; 1024][..job.count as usize], 256)
                .unwrap();
            assert_eq!(streams.spans[run.slot].start, 0);
            assert_eq!(streams.spans[run.slot].bytes, job.count * 8);
            streams.release(1, run.id).unwrap();
        }
        assert_eq!(streams.usage.hits, 15);
        assert_eq!(streams.usage.cleared_bytes, 8192);
        // Keep one group occupied and consume every other byte.
        let live = streams.reserve(1, &small).unwrap();
        for i in 0..8 {
            let count = if i == 0 {
                STREAM_WORDS - 1024
            } else {
                STREAM_WORDS
            };
            streams
                .reserve(2 + i / 4, &Job { count, ..job(0) })
                .unwrap();
        }
        assert_eq!(streams.spans[live.slot].cleared, 8192);
        let other = streams.reserve(4, &job(0)).unwrap();
        assert_eq!(streams.spans[other.slot].start, 2048);
        assert_eq!(streams.spans[other.slot].cleared, 0);
        assert_eq!(streams.spans[live.slot].cleared, 2048);
        assert_eq!(streams.usage.reclaims, 1);
        assert_eq!(streams.usage.revoked_bytes, 6144);
        streams.release(1, live.id).unwrap();
        assert!(streams.reserve(1, &large).is_none());
        assert_eq!(streams.usage.peak_bytes, UPLOAD);
        streams.release(4, other.id).unwrap();
        let fresh = streams.reserve(1, &large).unwrap();
        assert_eq!(streams.spans[fresh.slot].cleared, 0);
    }

    #[test]
    fn fragmented_arena_never_reuses_foreign_clear_or_live_storage() {
        // Independent, group-by-group ownership model. Exercise growth
        // after overlapping evictions, reissued PIDs and failed submits.
        const GROUP: u32 = 256 * 8;
        let mut owners = [0u32; (UPLOAD / GROUP) as usize];
        let mut streams = Streams::default();
        let mut seed = 17u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        let mut grants = 0;
        for _ in 0..8192 {
            let owner = 1 + (next() >> 16) % 6;
            match next() >> 28 {
                0 => {
                    streams.retire(owner);
                    for old in &mut owners {
                        if *old == owner {
                            *old = 0;
                        }
                    }
                }
                1..=6 => {
                    if let Some((_, id, _)) = streams.slots.first(owner) {
                        streams.release(owner, id).unwrap();
                        assert!(streams.release(owner, id).is_none());
                    }
                }
                _ => {
                    let count = 1 + (next() >> 16) % STREAM_WORDS;
                    let Some(run) = streams.reserve(owner, &Job { count, ..job(0) }) else {
                        continue;
                    };
                    grants += 1;
                    let span = streams.spans[run.slot];
                    assert_eq!(span.bytes, count.next_multiple_of(256) * 8);
                    assert_eq!(span.start % GROUP, 0);
                    if next() >> 29 == 0 {
                        streams.release(owner, run.id).unwrap();
                    } else {
                        // Model the clear committed by encode_dispatch.
                        let used = (span.start / GROUP) as usize
                            ..((span.start + span.bytes) / GROUP) as usize;
                        for offset in used {
                            if offset < ((span.start + span.cleared) / GROUP) as usize {
                                assert_eq!(owners[offset], owner);
                            }
                            owners[offset] = owner;
                        }
                        streams.spans[run.slot].cleared = span.capacity();
                    }
                }
            }
            let live: u32 = streams
                .spans
                .iter()
                .enumerate()
                .filter(|(i, _)| streams.slots.occupied(*i))
                .map(|(_, s)| s.bytes)
                .sum();
            assert_eq!(streams.usage.live_bytes, live);
            assert_eq!(streams.usage.live_slots, streams.slots.used());
            for (i, s) in streams.spans.iter().enumerate() {
                if s.bytes == 0 {
                    continue;
                }
                assert!(s.start + s.capacity() <= UPLOAD);
                for t in &streams.spans[..i] {
                    assert!(
                        t.bytes == 0
                            || s.start >= t.start + t.capacity()
                            || t.start >= s.start + s.capacity()
                    );
                }
            }
        }
        assert!(grants > 1000);
    }

    #[test]
    fn fragmented_failure_does_not_consume_a_handle_slot_or_live_budget() {
        let mut streams = Streams::default();
        let full = Job {
            count: STREAM_WORDS,
            ..job(0)
        };
        let half = Job {
            count: STREAM_WORDS / 2,
            ..job(0)
        };
        // Fill with two separated half-size holes and six full spans.
        let left = streams.reserve(1, &half).unwrap();
        streams.reserve(2, &full).unwrap();
        let right = streams.reserve(1, &half).unwrap();
        streams.reserve(2, &half).unwrap();
        streams.reserve(2, &half).unwrap();
        for i in 0..5 {
            streams.reserve(3 + i / 4, &full).unwrap();
        }
        assert_eq!(streams.usage.live_bytes, UPLOAD);
        assert_eq!(streams.retire(1), 2);
        assert_eq!(streams.usage.live_bytes, UPLOAD - STREAM_WORDS * 8);
        assert!(streams.reserve(5, &full).is_none());
        assert_eq!(streams.usage.live_slots, 8);
        assert_eq!(streams.usage.fragmented, 1);
        assert_eq!(streams.usage.exhausted, 0);
        assert_eq!(streams.usage.denied, 1);
        assert!(streams.release(1, left.id).is_none());
        assert!(streams.release(1, right.id).is_none());
        for _ in 0..2 {
            streams.reserve(5, &half).unwrap();
        }
        assert_eq!(streams.usage.live_bytes, UPLOAD);
        for owner in 2..=5 {
            streams.retire(owner);
        }
        assert_eq!(
            (
                streams.usage.live_slots,
                streams.usage.live_bytes,
                streams.usage.padding
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn mixed_pressure_preserves_a_large_hole_for_the_next_client() {
        let mut streams = Streams::default();
        let large = Job {
            count: STREAM_WORDS,
            ..job(0)
        };
        let small = Job {
            count: STREAM_WORDS / 2,
            ..job(0)
        };
        let first = streams.reserve(1, &large).unwrap();
        extern crate std;
        let mut guards = std::vec![];
        for i in 0..6 {
            guards.push(streams.reserve(2 + i / 4, &large).unwrap());
        }
        let last = streams.reserve(1, &small).unwrap();
        guards.push(streams.reserve(3, &small).unwrap());
        streams.release(1, first.id).unwrap();
        streams.release(1, last.id).unwrap();
        let half = streams.reserve(4, &small).unwrap();
        let full = streams.reserve(4, &large).unwrap();
        assert_eq!(streams.spans[half.slot].start, 7 * STREAM_WORDS * 8);
        assert_eq!(streams.spans[full.slot].start, 0);
        assert_eq!(streams.usage.denied, 0);
        for run in guards {
            assert_eq!(
                streams.slots.find(run.owner, run.id),
                Some((run.slot, run.job.count))
            );
        }
    }

    #[test]
    fn arena_exhaustion_and_reuse_preserve_live_ranges() {
        let mut streams = Streams::default();
        let large = Job {
            count: STREAM_WORDS,
            ..job(0)
        };
        let mut ids = [0; 8];
        for (i, id) in ids.iter_mut().enumerate() {
            *id = streams.reserve(1 + i as u32 / 4, &large).unwrap().id;
        }
        assert_eq!(streams.usage.peak_bytes, UPLOAD);
        assert!(streams.reserve(3, &job(0)).is_none());
        assert_eq!(streams.slots.used(), 8);
        streams.release(1, ids[2]).unwrap();
        let start = 2 * STREAM_WORDS * 8;
        for i in 0..4 {
            let item = streams.reserve(3, &job(0)).unwrap();
            let span = streams.spans[item.slot];
            assert_eq!(span.start, start + i * 768 * 8);
            assert_eq!(span.bytes, 768 * 8);
            assert_eq!(span.cleared, 0);
        }
        assert!(streams.reserve(3, &job(0)).is_none());
        assert_eq!(streams.usage.denied, 2);
        // Full arena, then a per-process limit. Neither was fragmentation.
        assert_eq!((streams.usage.exhausted, streams.usage.fragmented), (1, 0));
        // Releasing the small allocations lets another client evict
        // all four cached spans to reclaim one full-size slot.
        while let Some((_, id, _)) = streams.slots.first(3) {
            streams.release(3, id).unwrap();
        }
        let restored = streams.reserve(4, &large).unwrap();
        assert_eq!(streams.spans[restored.slot].start, start);
        assert!(!streams.spans.iter().any(|span| span.owner == 3));
        for (i, &id) in ids.iter().enumerate() {
            let read = streams.read(1 + i as u32 / 4, id, None, STREAM_WORDS);
            if i == 2 {
                assert!(read.is_none());
            } else {
                assert!(matches!(read, Some(Control::ReadBuffer { start, .. })
                    if start == i as u32 * STREAM_WORDS * 8));
            }
        }
    }

    #[test]
    fn grouped_dispatches_retain_barriers_independent_uploads_and_one_binding() {
        let mut streams = Streams::default();
        let mut packet = [0; 8192];
        let first = streams.reserve(5, &job(0)).unwrap();
        let next = streams.reserve(5, &job(first.id)).unwrap();
        let other = streams.reserve(6, &job(0)).unwrap();
        let mut out = Out::new(&mut packet);
        assert!(streams.append(&mut out, &first, &[3; 576], 256).is_none());
        streams.encode(&mut out, &first, &[3; 576], 256).unwrap();
        let used = out.used();
        let mut out = Out::resume(&mut packet, used).unwrap();
        streams.append(&mut out, &next, &[], 256).unwrap();
        streams.append(&mut out, &other, &[4; 576], 256).unwrap();
        assert_eq!((streams.usage.dispatches, streams.usage.grouped), (3, 2));
        let (mut binds, mut fences, mut contexts, mut uploads) = (0, 0, 0, 0);
        let mut end = UPLOAD;
        let mut words = out.words();
        while !words.is_empty() {
            let n = 1 + (words[0] >> 16) as usize;
            match words[0] & 255 {
                28 => {
                    assert_eq!(words[1], if contexts == 0 { CONTEXT } else { 0 });
                    contexts += 1;
                }
                34 => binds += 1,
                36 if words[1] == (1 << 1) | (1 << 3) | (1 << 11) => fences += 1,
                9 => {
                    assert!(words[6] >= end);
                    end = words[6] + words[9];
                    uploads += 1;
                }
                _ => {}
            }
            words = &words[n..];
        }
        assert_eq!((binds, fences, contexts, uploads), (1, 3, 2, 4));
        assert_eq!(&out.words()[out.used() - 2..], &[28 | (1 << 16), 0]);
    }

    #[test]
    fn retry_after_short_dispatch_recreates_every_clear_and_shader() {
        // Fail late enough to have emitted all setup, missing only the
        // final context switch. A retry must reproduce the clean packet.
        let mut reference = [0; 4096];
        let mut expected = Streams::default();
        let mut out = Out::new(&mut reference);
        let first = expected.reserve(5, &job(0)).unwrap();
        expected.encode(&mut out, &first, &[1; 576], 256).unwrap();
        let split = out.used();
        let mut other = job(first.id);
        other.ops[1] = [30, 9];
        let second = expected.reserve(5, &other).unwrap();
        expected.append(&mut out, &second, &[], 256).unwrap();
        let end = out.used();

        let mut streams = Streams::default();
        let mut packet = [0; 4096];
        let first = streams.reserve(5, &job(0)).unwrap();
        let mut out = Out::new(&mut packet[..split - 1]);
        assert!(streams.encode(&mut out, &first, &[1; 576], 256).is_none());
        assert_eq!(streams.spans[first.slot].cleared, 0);
        assert_eq!(streams.usage.cleared_bytes, 0);
        assert_eq!(streams.programs.live, 0);
        assert!(!streams.clear_program && streams.bound.is_none());
        assert_eq!(out.used(), 0);

        let mut out = Out::new(&mut packet);
        streams.encode(&mut out, &first, &[1; 576], 256).unwrap();
        assert_eq!(out.used(), split);
        let second = streams.reserve(5, &other).unwrap();
        let clock = streams.programs.clock;
        let mut out = Out::resume(&mut packet[..end - 1], split).unwrap();
        assert!(streams.append(&mut out, &second, &[], 256).is_none());
        assert_eq!(streams.programs.clock, clock);
        assert_eq!(streams.spans[second.slot].cleared, 0);
        assert_eq!(out.used(), split);
        let mut out = Out::resume(&mut packet, split).unwrap();
        streams.append(&mut out, &second, &[], 256).unwrap();
        assert_eq!(out.words(), &reference[..end]);
        assert_eq!(streams.usage.cleared_bytes, expected.usage.cleared_bytes);
        assert_eq!((streams.usage.dispatches, streams.usage.grouped), (2, 1));
    }

    #[test]
    fn failed_append_preserves_the_closed_packet() {
        let mut streams = Streams::default();
        let mut packet = [0; 8192];
        let mut out = Out::new(&mut packet);
        let first = streams.reserve(5, &job(0)).unwrap();
        streams.encode(&mut out, &first, &[1; 576], 256).unwrap();
        let second = streams.reserve(5, &job(first.id)).unwrap();
        let used = out.used();
        let saved = packet;
        let mut out = Out::resume(&mut packet[..used + 16], used).unwrap();
        assert!(streams.append(&mut out, &second, &[], 256).is_none());
        assert_eq!(out.words(), &saved[..used]);
        packet[used - 3] = 0;
        let mut out = Out::resume(&mut packet, used).unwrap();
        assert!(streams.append(&mut out, &second, &[], 256).is_none());
        assert_eq!(out.used(), used);
        assert_eq!((streams.usage.dispatches, streams.usage.grouped), (1, 0));
    }

    #[test]
    fn retired_process_cannot_reuse_a_clear_when_its_pid_returns() {
        let mut streams = Streams::default();
        let mut packet = [0; 8192];
        let mut out = Out::new(&mut packet);
        let first = streams.reserve(1, &job(0)).unwrap();
        streams.encode(&mut out, &first, &[7; 576], 256).unwrap();
        streams.release(1, first.id).unwrap();
        assert_eq!(streams.retire(1), 0);
        let start = out.used();
        let next = streams.reserve(1, &job(0)).unwrap();
        assert_eq!(next.slot, first.slot);
        streams.encode(&mut out, &next, &[9; 576], 256).unwrap();
        let mut packets = &out.words()[start..];
        let mut clears = 0;
        while !packets.is_empty() {
            let code = packets[0] & 255;
            assert_ne!(code, 29, "duplicate context creation");
            if code == 31 && packets[1] == CLEAR_PROGRAM {
                clears += 1;
            }
            packets = &packets[1 + (packets[0] >> 16) as usize..];
        }
        assert_eq!(clears, 1);
    }

    #[test]
    fn interleaved_clients_preserve_private_cleared_slots() {
        let mut streams = Streams::default();
        let mut packet = [0; 8192];
        let mut out = Out::new(&mut packet);
        let a = streams.reserve(1, &job(0)).unwrap();
        streams.encode(&mut out, &a, &[3; 576], 256).unwrap();
        streams.release(1, a.id).unwrap();
        let b = streams.reserve(2, &job(0)).unwrap();
        assert_ne!(b.slot, a.slot);
        streams.encode(&mut out, &b, &[5; 576], 256).unwrap();
        streams.release(2, b.id).unwrap();
        for (owner, slot) in [(2, b.slot), (1, a.slot)] {
            let again = streams.reserve(owner, &job(0)).unwrap();
            assert_eq!(again.slot, slot);
            assert_eq!(streams.spans[slot].cleared, 768 * 8);
        }
    }

    #[test]
    fn owner_change_clears_after_the_old_reader_without_inline_result_writes() {
        let mut streams = Streams::default();
        let mut packet = [0; 8192];
        let mut out = Out::new(&mut packet);
        let source = streams.reserve(1, &job(0)).unwrap();
        streams.encode(&mut out, &source, &[7; 576], 256).unwrap();
        let reader = streams.reserve(1, &job(source.id)).unwrap();
        streams.encode(&mut out, &reader, &[], 256).unwrap();
        // Force a cross-owner reuse even with an empty arena tail.
        for i in 2..SLOTS {
            streams.reserve(i as u32 + 2, &job(0)).unwrap();
        }
        streams.release(1, source.id).unwrap();
        let mark = out.used();
        let next = streams
            .reserve(
                2,
                &Job {
                    count: 256,
                    ..job(0)
                },
            )
            .unwrap();
        assert_eq!(next.slot, source.slot);
        streams.encode(&mut out, &next, &[9; 256], 256).unwrap();
        let mut words = &out.words()[mark..];
        let mut clear = false;
        let mut stores = 0;
        let mut visible = false;
        let mut dispatches = 0;
        while !words.is_empty() {
            let n = 1 + (words[0] >> 16) as usize;
            match words[0] & 255 {
                9 => assert!(words[6] >= UPLOAD),
                31 => clear = words[1] == CLEAR_PROGRAM,
                12 if clear => assert_eq!(words[3], 0),
                37 if clear => stores += words[4],
                36 if clear => visible = words[1] & (1 << 1) != 0,
                37 => {
                    assert!(visible);
                    dispatches += words[4];
                }
                _ => {}
            }
            words = &words[n..];
        }
        assert_eq!((stores, dispatches), (1, 1));
        assert_eq!(streams.spans[next.slot].cleared, 256 * 8);
    }

    #[test]
    fn large_grid_splits_only_at_transport_and_device_limits() {
        extern crate std;
        let mut streams = Streams::default();
        let run = streams
            .reserve(
                1,
                &Job {
                    count: STREAM_WORDS,
                    ..job(0)
                },
            )
            .unwrap();
        let mut packet = std::vec![0; 262144];
        let mut out = Out::new(&mut packet);
        streams
            .encode(&mut out, &run, &std::vec![9;STREAM_WORDS as usize], 100)
            .unwrap();
        let mut data = out.words();
        let mut groups = 0;
        let mut upload = 0;
        let mut clearing = false;
        let mut cleared = 0;
        while !data.is_empty() {
            let n = 1 + (data[0] >> 16) as usize;
            match data[0] & 255 {
                9 if data[6] >= UPLOAD => {
                    assert_eq!(data[6], UPLOAD + upload);
                    assert_eq!(data[9], (n as u32 - 12) * 4);
                    upload += data[9];
                }
                9 => panic!("inline write targets output storage"),
                31 => clearing = data[1] == CLEAR_PROGRAM,
                12 if clearing => assert_eq!(data[3], cleared * 256 * 8),
                37 if clearing => {
                    assert_eq!(data[4], 100.min(256 - cleared));
                    cleared += data[4];
                }
                12 => assert_eq!(data[3], groups * 256),
                37 => {
                    assert_eq!(data[4], 100.min(256 - groups));
                    groups += data[4];
                }
                _ => (),
            }
            data = &data[n..];
        }
        assert_eq!((upload, cleared, groups), (4 * STREAM_WORDS, 256, 256));
    }

    #[test]
    fn reused_slot_dispatches_three_groups_with_no_inline_data() {
        let mut streams = Streams::default();
        let mut packet = [0; 32768];
        let first = streams.reserve(1, &job(0)).unwrap();
        streams
            .encode(&mut Out::new(&mut packet), &first, &[3; 576], 256)
            .unwrap();
        let second = streams.reserve(1, &job(first.id)).unwrap();
        streams
            .encode(&mut Out::new(&mut packet), &second, &[], 256)
            .unwrap();
        streams.release(1, first.id).unwrap();
        let third = streams.reserve(1, &job(second.id)).unwrap();
        let mut out = Out::new(&mut packet);
        streams.encode(&mut out, &third, &[], 256).unwrap();
        let mut words = out.words();
        let mut groups = 0;
        let mut barriers = 0;
        while !words.is_empty() {
            let n = 1 + (words[0] >> 16) as usize;
            match words[0] & 255 {
                12 => {
                    let base = groups * 256;
                    assert_eq!(
                        &words[3..7],
                        &[
                            base,
                            third.id,
                            576u32.next_multiple_of(256) * 8 + base * 8,
                            base * 8
                        ]
                    );
                    assert_eq!(words[15], 8);
                }
                37 => {
                    assert_eq!(words[4], 3);
                    groups += words[4];
                }
                36 => {
                    assert_eq!(words[1], 0x80a);
                    barriers += 1;
                }
                28 | 34 => (),
                command => panic!("unexpected command {command}"),
            }
            words = &words[n..];
        }
        assert_eq!((groups, barriers), (3, 1));
    }
}
