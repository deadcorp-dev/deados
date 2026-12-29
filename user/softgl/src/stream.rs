//! Deferred visibility for dense, whole-buffer uint transformations.
//! Every accepted operation has a replay path from the original upload.
//! No application pointer survives a call into the graphics provider.
use alloc::{sync::Arc, vec::Vec};
use deados_abi::{LabWords, graphics as op};

pub const MAX_WORDS: usize = op::STREAM_WORDS as usize;
pub type Transport = fn(&[u32]) -> Option<u32>;
pub type Program = [[u32; 2]; 8];

// The low 32 bits of multiplication by -1 give the two's complement,
// including for 0x80000000. Both device encoders and replay implement it.
pub const NEGATE: [u32; 2] = [82, u32::MAX];

/// The host slice is borrowed only while capturing the original input.
/// Device ranges keep their own immutable replay history.
#[derive(Clone, Copy)]
pub enum Input<'a> {
    Host(&'a [u32]),
    Resident(&'a Stream, usize),
}

/// The ticket denotes a batch in the device timeline. It owns no
/// resource names and remains usable after the application releases them.
#[derive(Clone, Copy)]
pub struct Fence {
    call: Transport,
    ticket: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    Pending,
    Ready,
    Satisfied,
}

impl Fence {
    pub fn capture(call: Transport) -> Result<Option<Self>, ()> {
        let ticket = call(&[op::STREAM_FENCE]).ok_or(())?;
        Ok((ticket != 0).then_some(Self { call, ticket }))
    }

    pub fn wait(self, nanos: u64) -> Result<Completion, ()> {
        match (self.call)(&[
            op::STREAM_POLL,
            self.ticket,
            nanos as u32,
            (nanos >> 32) as u32,
        ]) {
            Some(0) => Ok(Completion::Pending),
            Some(1) => Ok(Completion::Ready),
            Some(2) => Ok(Completion::Satisfied),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Copy)]
pub struct PositionStream<'a> {
    pub buffer: &'a Stream,
    pub first_word: u32,
    pub clip: op::StreamClip,
    pub indices: Option<IndexStream<'a>>,
}

#[derive(Clone, Copy)]
pub struct IndexStream<'a> {
    pub buffer: &'a Stream,
    pub first: u32,
    pub width: u32,
}

pub struct Stream {
    call: Transport,
    id: u32,
    // This generation may have been derived from a view of its parent.
    base: usize,
    words: usize,
    original: Arc<Vec<u32>>,
    history: Vec<Step>,
}

#[derive(PartialEq)]
struct ReplaySource {
    original: Arc<Vec<u32>>,
    base: usize,
    history: Vec<Step>,
    cost: usize,
}

#[derive(Clone, PartialEq)]
enum Step {
    Operation {
        op: u32,
        literal: u32,
        first: u32,
        len: u32,
    },
    Load {
        second: bool,
        first: usize,
        len: usize,
        source: Arc<ReplaySource>,
    },
    Replace {
        first: usize,
        data: Arc<Vec<u8>>,
    },
}

impl Step {
    fn cost(&self) -> usize {
        match self {
            Self::Load { source, .. } => source.cost,
            _ => 0,
        }
    }

    fn bounds(&self) -> (usize, usize) {
        let (start, words) = match self {
            Self::Load { first, len, .. } => (*first, *len),
            Self::Replace { first, data } => (*first, data.len() / 4),
            Self::Operation { first, len, .. } => (*first as usize, *len as usize),
        };
        (start, start + words)
    }
}

fn replay(original: &[u32], history: &[Step], i: usize) -> u32 {
    let mut value = original[i];
    let mut other = 0;
    for step in history {
        let (op, rhs) = match step {
            Step::Operation {
                op,
                literal,
                first,
                len,
            } => {
                let lane = (i as u32).wrapping_sub(*first);
                if lane >= *len {
                    continue;
                }
                let rhs = if op & 512 != 0 {
                    other
                } else if op & 256 != 0 {
                    lane
                } else {
                    *literal
                };
                (*op, rhs)
            }
            Step::Load {
                first,
                len,
                source,
                second,
            } => {
                if let Some(j) = i.checked_sub(*first).filter(|&j| j < *len) {
                    let v = replay(&source.original, &source.history, source.base + j);
                    if *second {
                        other = v;
                    } else {
                        value = v;
                    }
                }
                continue;
            }
            Step::Replace { first, data } => {
                if let Some(at) = i.checked_sub(*first).filter(|&j| j < data.len() / 4) {
                    value = u32::from_le_bytes(data[at * 4..at * 4 + 4].try_into().unwrap());
                }
                continue;
            }
        };
        let dst = if op & deados_abi::WORD_WRITE_SECOND != 0 {
            &mut other
        } else {
            &mut value
        };
        let value = *dst;
        *dst = match op & 255 {
            1 => value & rhs,
            30 => value.wrapping_add(rhs),
            32 => u32::from(value == rhs).wrapping_neg(),
            33 => u32::from(value as i32 >= rhs as i32).wrapping_neg(),
            34 => u32::from((value as i32) < rhs as i32).wrapping_neg(),
            39 => u32::from(value != rhs).wrapping_neg(),
            79 => u32::from(value < rhs).wrapping_neg(),
            80 => u32::from(value >= rhs).wrapping_neg(),
            36 => (value as i32).max(rhs as i32) as u32,
            37 => (value as i32).min(rhs as i32) as u32,
            41 => value.wrapping_shl(rhs),
            42 => (value as i32).wrapping_shr(rhs) as u32,
            60 => value | rhs,
            82 => value.wrapping_mul(rhs),
            83 => value.max(rhs),
            84 => value.min(rhs),
            85 => value.wrapping_shr(rhs),
            87 => value ^ rhs,
            _ => unreachable!(),
        }
    }
    value
}

/// CPU visibility for a texture must survive edits or deletion of the
/// unpack buffer. Share only the immutable input, never a kernel handle.
pub(crate) struct ImageReplay {
    source: ReplaySource,
    // Keep the common case of one generation allocation-free for donors.
    donors: Vec<Option<ReplaySource>>,
    base: Patch,
    patches: Vec<Patch>,
}

#[derive(Clone, Copy)]
pub(crate) struct Unpack {
    pub pitch: usize,
    pub bgra: bool,
}

impl Unpack {
    fn layout(self, first: usize, [w, h]: [usize; 2], words: usize) -> Option<u32> {
        let span = h.checked_sub(1)?.checked_mul(self.pitch)?.checked_add(w)?;
        if w == 0 || self.pitch < w || self.pitch > MAX_WORDS || first.checked_add(span)? > words {
            return None;
        }
        Some(self.pitch as u32 | if self.bgra { op::STREAM_BGRA } else { 0 })
    }
}

#[derive(Clone, Copy)]
struct Patch {
    donor: Option<usize>,
    first: usize,
    origin: [usize; 2],
    size: [usize; 2],
    unpack: Unpack,
}

impl ReplaySource {
    fn capture(stream: &Stream, base: usize) -> Option<Self> {
        let mut history = Vec::new();
        history.try_reserve_exact(stream.history.len()).ok()?;
        history.extend_from_slice(&stream.history);
        Some(Self {
            original: stream.original.clone(),
            base,
            history,
            cost: 1 + stream.replay_cost(),
        })
    }

    fn matches(&self, stream: &Stream) -> bool {
        Arc::ptr_eq(&self.original, &stream.original) && self.history == stream.history
    }
}

impl ImageReplay {
    pub(crate) fn read(&self, out: &mut [[u8; 4]]) {
        let stride = self.base.size[0];
        for &Patch {
            donor,
            first,
            origin: [x, y],
            size: [w, h],
            unpack,
        } in core::iter::once(&self.base).chain(&self.patches)
        {
            let source = donor.map_or(&self.source, |i| self.donors[i].as_ref().unwrap());
            for row in 0..h {
                let start = (y + row) * stride + x;
                for (i, dst) in out[start..start + w].iter_mut().enumerate() {
                    *dst = replay(
                        &source.original,
                        &source.history,
                        first + row * unpack.pitch + i,
                    )
                    .to_le_bytes();
                    if unpack.bgra {
                        dst.swap(0, 2);
                    }
                }
            }
        }
    }

    /// Record immutable inputs for the visible patches. A fully overwritten
    /// patch needs neither its replay steps nor its donor after acceptance.
    pub(crate) fn patch(
        &mut self,
        stream: &Stream,
        target: u32,
        first: usize,
        [x, y]: [usize; 2],
        [w, h]: [usize; 2],
        unpack: Unpack,
    ) -> Option<()> {
        let layout = unpack.layout(first, [w, h], stream.words)?;
        let right = x.checked_add(w)?;
        let bottom = y.checked_add(h)?;
        if target == 0 || right > self.base.size[0] || bottom > self.base.size[1] {
            return None;
        }
        let visible = |p: &Patch| {
            let [px, py] = p.origin;
            px < x || py < y || px + p.size[0] > right || py + p.size[1] > bottom
        };
        // At most eight additional origins including nested replay loads.
        // Never retire the previous state before the device accepts the edit.
        let mut used = [false; 8];
        let mut count = 0;
        for p in self.patches.iter().filter(|p| visible(p)) {
            count += 1;
            if let Some(i) = p.donor {
                used[i] = true;
            }
        }
        if count >= 32 {
            return None;
        }
        if count == self.patches.len() {
            self.patches.try_reserve(1).ok()?;
        }
        let mut replacement = None;
        let donor = if self.source.matches(stream) {
            None
        } else if let Some(i) = self
            .donors
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.matches(stream)))
        {
            used[i] = true;
            Some(i)
        } else {
            let i = used.iter().position(|&live| !live)?;
            let retained: usize = self
                .donors
                .iter()
                .zip(used)
                .filter_map(|(s, live)| {
                    if live {
                        Some(s.as_ref().unwrap().cost)
                    } else {
                        None
                    }
                })
                .sum();
            if retained + 1 + stream.replay_cost() > used.len() {
                return None;
            }
            if i == self.donors.len() {
                self.donors.try_reserve(1).ok()?;
            }
            used[i] = true;
            replacement = Some((i, ReplaySource::capture(stream, 0)?));
            Some(i)
        };
        let args = [
            op::STREAM_IMAGE,
            stream.id,
            first as u32,
            w as u32,
            h as u32,
            target,
            x as u32,
            y as u32,
            layout,
        ];
        let handle = (stream.call)(&args[..8 + usize::from(layout != w as u32)])?;
        if handle != target {
            return None;
        }
        self.patches.retain(visible);
        for (i, slot) in self.donors.iter_mut().enumerate() {
            if !used[i] {
                *slot = None;
            }
        }
        if let Some((i, source)) = replacement {
            if i == self.donors.len() {
                self.donors.push(Some(source));
            } else {
                self.donors[i] = Some(source);
            }
        }
        self.patches.push(Patch {
            donor,
            unpack,
            first: stream.base + first,
            origin: [x, y],
            size: [w, h],
        });
        Some(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if self.id != 0 {
            (self.call)(&[op::STREAM_RELEASE, self.id]);
        }
    }
}

impl Stream {
    pub fn upload(call: Transport, data: &[u32], program: &Program) -> Option<Self> {
        let mut stream = Self::capture(call, data)?;
        stream.run(program)?;
        Some(stream)
    }

    fn capture(call: Transport, data: &[u32]) -> Option<Self> {
        if data.is_empty() || data.len() > MAX_WORDS {
            return None;
        }
        let mut original = Vec::new();
        original.try_reserve_exact(data.len()).ok()?;
        original.extend_from_slice(data);
        Some(Self {
            call,
            id: 0,
            base: 0,
            words: data.len(),
            original: Arc::new(original),
            history: Vec::new(),
        })
    }

    /// One packet with two loads. A repeated host range needs only
    /// one capture, one transfer and one retained recovery allocation.
    pub fn combine(
        call: Transport,
        ops: &Program,
        words: usize,
        left: Input<'_>,
        right: Input<'_>,
    ) -> Option<Self> {
        let a;
        let b;
        let (src, first) = match left {
            Input::Resident(s, first) => (s, first),
            Input::Host(data) => {
                if data.len() != words {
                    return None;
                }
                a = Self::capture(call, data)?;
                (&a, 0)
            }
        };
        let other = match right {
            Input::Resident(s, start) => (s, start),
            Input::Host(data) => {
                if data.len() != words {
                    return None;
                }
                if matches!(left, Input::Host(x) if core::ptr::eq(x, data)) {
                    (src, 0)
                } else {
                    b = Self::capture(call, data)?;
                    (&b, 0)
                }
            }
        };
        src.derive_inputs(ops, first, words, Some(other))
    }

    /// The caller retains the input resource. Preserve its handle and
    /// immutable recovery image even if the derived submission fails.
    pub fn derive(&self, program: &Program) -> Option<Self> {
        self.derive_range(program, 0, self.words)
    }

    pub fn words(&self) -> usize {
        self.words
    }

    /// The kernel reads directly from a bounded source view. The new
    /// dispatch indexes from zero, including during recovery replay.
    pub fn derive_range(&self, program: &Program, first: usize, words: usize) -> Option<Self> {
        self.derive_inputs(program, first, words, None)
    }

    fn replay_cost(&self) -> usize {
        self.history.iter().map(Step::cost).sum()
    }

    // Every step is lane-local. A load reads its own immutable history,
    // even for a copy within the same buffer. Keep absolute origins for
    // partially visible steps so their invocation indices do not change.
    fn view_history(
        &self,
        first: usize,
        words: usize,
        overwrite: Option<(usize, usize)>,
        extra: usize,
    ) -> Option<Vec<Step>> {
        if words == 0 || first.checked_add(words)? > self.words {
            return None;
        }
        let mut history = Vec::new();
        history.try_reserve_exact(self.history.len() + extra).ok()?;
        if overwrite.is_none() && words == self.words {
            history.extend_from_slice(&self.history);
        } else {
            let start = self.base + first;
            let end = start + words;
            let (left, right) =
                overwrite.map_or((end, end), |(at, n)| (start + at, start + at + n));
            for step in &self.history {
                let (lo, hi) = step.bounds();
                if lo < end && hi > start && (lo.max(start) < left || hi.min(end) > right) {
                    history.push(step.clone());
                }
            }
        }
        (history.len() + extra <= 256).then_some(history)
    }

    /// Two resident views may share backing. Recovery retains their
    /// immutable histories, never their device names.
    fn input_history(
        &self,
        first: usize,
        words: usize,
        second: Option<(&Self, usize)>,
        extra: usize,
    ) -> Option<Vec<Step>> {
        let mut history =
            self.view_history(first, words, None, extra + usize::from(second.is_some()))?;
        if let Some((right, start)) = second {
            if !core::ptr::fn_addr_eq(self.call, right.call) {
                return None;
            }
            let inputs = right.view_history(start, words, None, 0)?;
            let cost = 1 + inputs.iter().map(Step::cost).sum::<usize>();
            if cost + history.iter().map(Step::cost).sum::<usize>() > 8 {
                return None;
            }
            history.push(Step::Load {
                first: self.base + first,
                len: words,
                second: true,
                source: Arc::new(ReplaySource {
                    original: right.original.clone(),
                    base: right.base + start,
                    history: inputs,
                    cost,
                }),
            });
        }
        Some(history)
    }

    fn derive_inputs(
        &self,
        program: &Program,
        first: usize,
        words: usize,
        second: Option<(&Self, usize)>,
    ) -> Option<Self> {
        let history = self.input_history(
            first,
            words,
            second,
            program.iter().take_while(|op| **op != [0, 0]).count(),
        )?;
        let mut next = Self {
            call: self.call,
            id: 0,
            base: self.base + first,
            words,
            original: self.original.clone(),
            history,
        };
        next.submit(
            self.id,
            program,
            (words != self.words || second.is_some()).then_some(first as u32),
            None,
            second,
        )?;
        Some(next)
    }

    /// Fork the selected range. Only replacement bytes cross the transport.
    /// Bound retained deltas to one maximum-sized upload per generation.
    pub fn patch(&self, first: usize, words: usize, at: usize, data: Arc<Vec<u8>>) -> Option<Self> {
        if data.len() % 4 != 0 || data.len() > MAX_WORDS * 4 {
            return None;
        }
        let len = data.len() / 4;
        let addr = data.as_ptr() as u64;
        self.fork(
            first,
            words,
            at,
            len,
            [op::STREAM_PATCH, addr as u32, (addr >> 32) as u32],
            None,
            None,
            |first| Some(Step::Replace { first, data }),
        )
    }

    /// The donor may be the previous generation of this same allocation.
    /// Keep a bounded replay tree without pinning a single device handle.
    pub fn copy_range(
        &self,
        first: usize,
        words: usize,
        at: usize,
        donor: &Self,
        offset: usize,
        len: usize,
    ) -> Option<Self> {
        self.transform_range(first, words, at, donor, offset, len, None)
    }

    /// Apply a shader only to the copied words. Both live input views
    /// can share a generation without needing an intermediate slot.
    pub fn transform_range(
        &self,
        first: usize,
        words: usize,
        at: usize,
        donor: &Self,
        offset: usize,
        len: usize,
        program: Option<&Program>,
    ) -> Option<Self> {
        self.edit(first, words, at, donor, offset, len, program, None)
    }

    /// Keep the complete destination immutable. The new generation
    /// reads the two selected views only inside the replacement span.
    pub fn combine_range(
        &self,
        first: usize,
        words: usize,
        at: usize,
        len: usize,
        left: Input<'_>,
        right: Input<'_>,
        program: &Program,
    ) -> Option<Self> {
        let (Input::Resident(a, x), Input::Resident(b, y)) = (left, right) else {
            return None;
        };
        self.edit(first, words, at, a, x, len, Some(program), Some((b, y)))
    }

    fn edit(
        &self,
        first: usize,
        words: usize,
        at: usize,
        donor: &Self,
        offset: usize,
        len: usize,
        program: Option<&Program>,
        second: Option<(&Self, usize)>,
    ) -> Option<Self> {
        let ops = match program {
            Some(p) if p[0][0] & 128 == 0 => LabWords::virgl_program(0, p, second.is_some())?,
            None if second.is_none() => &[],
            _ => return None,
        };
        if offset.checked_add(len)? > donor.words || !core::ptr::fn_addr_eq(self.call, donor.call) {
            return None;
        }
        self.fork(
            first,
            words,
            at,
            len,
            [op::STREAM_COPY, donor.id, offset as u32],
            program,
            second.map(|(s, start)| [s.id, start as u32]),
            |first| {
                let mut history = donor.input_history(offset, len, second, ops.len())?;
                let donor_cost = 1 + history.iter().map(Step::cost).sum::<usize>();
                history.extend(ops.iter().map(|&[op, literal]| Step::Operation {
                    op,
                    literal,
                    first: (donor.base + offset) as u32,
                    len: len as u32,
                }));
                Some(Step::Load {
                    second: false,
                    first,
                    len,
                    source: Arc::new(ReplaySource {
                        original: donor.original.clone(),
                        history,
                        base: donor.base + offset,
                        cost: donor_cost,
                    }),
                })
            },
        )
    }

    fn fork(
        &self,
        first: usize,
        words: usize,
        at: usize,
        len: usize,
        [code, lo, hi]: [u32; 3],
        program: Option<&Program>,
        second: Option<[u32; 2]>,
        step: impl FnOnce(usize) -> Option<Step>,
    ) -> Option<Self> {
        if len == 0 || at.checked_add(len)? > words {
            return None;
        }
        let mut history = self.view_history(first, words, Some((at, len)), 1)?;
        let base = self.base + first;
        history.push(step(base + at)?);
        // Charge only the proposed generation. Earlier generations and
        // image donors remain unchanged even when submission fails.
        match history.last()? {
            Step::Replace { .. } => {
                let retained = history
                    .iter()
                    .map(|step| match step {
                        Step::Replace { data, .. } => data.len(),
                        _ => 0,
                    })
                    .sum::<usize>();
                if retained > MAX_WORDS * 4 {
                    return None;
                }
            }
            Step::Load { .. } if history.iter().map(Step::cost).sum::<usize>() > 8 => return None,
            _ => (),
        }
        let address = program.map_or(0, |p| p.as_ptr() as u64);
        let args = [
            code,
            self.id,
            first as u32,
            words as u32,
            at as u32,
            len as u32,
            lo,
            hi,
            address as u32,
            (address >> 32) as u32,
            second.map_or(0, |v| v[0]),
            second.map_or(0, |v| v[1]),
        ];
        let count = if second.is_some() {
            12
        } else if program.is_some() {
            10
        } else {
            8
        };
        let id = (self.call)(&args[..count])?;
        (id != 0).then(|| Self {
            call: self.call,
            id,
            base,
            words,
            original: self.original.clone(),
            history,
        })
    }

    pub fn run(&mut self, program: &Program) -> Option<()> {
        self.run_range(program, 0, self.words)
    }

    pub(crate) fn run_range(&mut self, program: &Program, at: usize, n: usize) -> Option<()> {
        if n == 0 || at.checked_add(n)? > self.words {
            return None;
        }
        let old = self.id;
        let mask = (n != self.words).then_some([at as u32, n as u32]);
        self.submit(old, program, None, mask, None)?;
        if old != 0 {
            (self.call)(&[op::STREAM_RELEASE, old]);
        }
        Some(())
    }

    fn submit(
        &mut self,
        source: u32,
        program: &Program,
        first: Option<u32>,
        mask: Option<[u32; 2]>,
        second: Option<(&Self, usize)>,
    ) -> Option<()> {
        let ops = LabWords::virgl_program(0, program, second.is_some())?;
        if ops[0][0] & 128 != 0 || self.history.len() + ops.len() > 256 {
            return None;
        }
        self.history.try_reserve(ops.len()).ok()?;
        let data = if source == 0 {
            self.original.as_ptr() as u64
        } else {
            0
        };
        let code = program.as_ptr() as u64;
        let (suffix, tail) = match second {
            Some((s, at)) if s.id != 0 => (3, [s.id, at as u32, 0]),
            Some((s, _)) if Arc::ptr_eq(&s.original, &self.original) => (4, [1, 0, 0]),
            Some((s, _)) => {
                let ptr = s.original.as_ptr() as u64;
                (4, [0, ptr as u32, (ptr >> 32) as u32])
            }
            None => match mask {
                Some([_, n]) => (2, [n, 0, 0]),
                None => (usize::from(first.is_some()), [0; 3]),
            },
        };
        let args = [
            op::STREAM_RUN,
            source,
            self.words as u32,
            data as u32,
            (data >> 32) as u32,
            code as u32,
            (code >> 32) as u32,
            mask.map_or(first.unwrap_or_default(), |m| m[0]),
            tail[0],
            tail[1],
            tail[2],
        ];
        let id = (self.call)(&args[..7 + suffix])?;
        if id == 0 {
            return None;
        }
        // Keep absolute bounds in the immutable upload. A subsequent
        // slice must still use each operation's original lane zero.
        let [at, len] = mask.unwrap_or([0, self.words as u32]);
        let first = self.base as u32 + at;
        self.history
            .extend(ops.iter().map(|&[op, literal]| Step::Operation {
                op,
                literal,
                first,
                len,
            }));
        self.id = id;
        Some(())
    }

    /// Materialize only at a CPU consumer. A lost device, rejected
    /// transfer or bad stamp discards the entire response.
    pub fn resolve(&self, out: &mut [u32]) -> bool {
        assert_eq!(out.len(), self.words);
        self.resolve_range(0, out)
    }

    pub fn resolve_range(&self, first: usize, out: &mut [u32]) -> bool {
        assert!(first <= self.words && out.len() <= self.words - first);
        let addr = out.as_mut_ptr() as u64;
        let count = out.len() as u32;
        let args = [
            op::STREAM_READ,
            self.id,
            count,
            addr as u32,
            (addr >> 32) as u32,
            first as u32,
        ];
        if (self.call)(&args[..5 + usize::from(out.len() != self.words)]) == Some(count) {
            return true;
        }
        for (i, dst) in out.iter_mut().enumerate() {
            *dst = replay(&self.original, &self.history, self.base + first + i);
        }
        false
    }

    /// Submit a strided RGBA or BGRA range without mapping the buffer.
    pub(crate) fn write_image(
        &self,
        first: usize,
        [w, h]: [usize; 2],
        target: u32,
        unpack: Unpack,
    ) -> Option<(u32, ImageReplay)> {
        let layout = unpack.layout(first, [w, h], self.words)?;
        let source = ReplaySource::capture(self, 0)?;
        let args = [
            op::STREAM_IMAGE,
            self.id,
            first as u32,
            w as u32,
            h as u32,
            target,
            layout,
        ];
        let id = (self.call)(&args[..6 + usize::from(layout != w as u32)])?;
        (id != 0 && (target == 0 || target == id)).then(|| {
            (
                id,
                ImageReplay {
                    source,
                    donors: Vec::new(),
                    base: Patch {
                        donor: None,
                        first: self.base + first,
                        origin: [0, 0],
                        size: [w, h],
                        unpack,
                    },
                    patches: Vec::new(),
                },
            )
        })
    }

    /// Fetch float4 positions and either RGBA8 or float2 texture
    /// coordinates. Only frame state crosses the user/kernel boundary.
    pub fn draw_resident(
        &self,
        target: u32,
        first: u32,
        count: u32,
        state: &[u32],
        positions: PositionStream<'_>,
    ) -> bool {
        self.draw_bounded(
            target,
            first,
            count,
            state,
            positions,
            [positions.buffer.words as u32, self.words as u32],
        )
    }

    /// The caller rebases offsets into immutable generations. Keep the
    /// logical end of each resource for indices only the GPU can see.
    pub fn draw_bounded(
        &self,
        target: u32,
        first: u32,
        count: u32,
        state: &[u32],
        positions: PositionStream<'_>,
        ends: [u32; 2],
    ) -> bool {
        let fits =
            |offset: u32, len: u32, end: u32| offset.checked_add(len).is_some_and(|n| n <= end);
        let stride = if state.get(1).is_some_and(|flags| {
            (flags >> op::frame::COMBINE_SHIFT) & 15 == op::frame::COMBINE_REPLACE
        }) {
            2
        } else {
            1
        };
        let records = if positions.indices.is_some() {
            1
        } else {
            count
        };
        if !(1..=op::STREAM_VERTICES).contains(&count)
            || count % 3 != 0
            || state.is_empty()
            || state.len() > op::frame::MAX_STATE_WORDS + 1
            || ends[0] as usize > positions.buffer.words
            || ends[1] as usize > self.words
            || !fits(first, records * stride, ends[1])
            || !fits(positions.first_word, records * 4, ends[0])
            || !core::ptr::fn_addr_eq(self.call, positions.buffer.call)
        {
            return false;
        }
        let p = state.as_ptr() as u64;
        let mut args = [
            op::STREAM_DRAW,
            target,
            self.id,
            first,
            count,
            state.len() as u32,
            p as u32,
            (p >> 32) as u32,
            positions.buffer.id,
            positions.first_word,
            positions.clip as u32,
            0,
            0,
            0,
            ends[0],
            ends[1],
        ];
        let len = if let Some(i) = positions.indices {
            if !matches!(i.width, 2 | 4)
                || !core::ptr::fn_addr_eq(self.call, i.buffer.call)
                || i.first
                    .checked_add(count)
                    .is_none_or(|end| end as usize > i.buffer.words * (4 / i.width as usize))
            {
                return false;
            }
            args[11..14].copy_from_slice(&[i.buffer.id, i.first, i.width]);
            if ends == [positions.buffer.words as u32, self.words as u32] {
                14
            } else {
                args.len()
            }
        } else {
            11
        };
        (self.call)(&args[..len]) == Some(count)
    }

    pub fn draw(&self, target: u32, first: u32, header: usize, packet: &[u32]) -> bool {
        let p = packet.as_ptr() as u64;
        let Some(words) = packet.len().checked_sub(header) else {
            return false;
        };
        if header > op::frame::MAX_STATE_WORDS + 1
            || words % 12 != 0
            || words == 0
            || words / 4 > op::STREAM_VERTICES as usize
        {
            return false;
        }
        let n = (words / 4) as u32;
        if first
            .checked_add(n)
            .is_none_or(|end| end as usize > self.words)
        {
            return false;
        }
        (self.call)(&[
            op::STREAM_DRAW,
            target,
            self.id,
            first,
            n,
            header as u32,
            p as u32,
            (p >> 32) as u32,
        ]) == Some(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_masks_variable_shift_counts_after_device_loss() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, 504, _, _, _, _, 0, 0, _, _] => Some(1),
                [op::STREAM_READ, 1, ..] => None,
                [op::STREAM_RELEASE, 1] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [41 | 512, 0];
        ops[1] = [85 | 256, 0];
        let a: [u32; 504] = core::array::from_fn(|i| 0xfedcba98 ^ i as u32);
        let b: [u32; 504] = core::array::from_fn(|i| (i as u32).wrapping_mul(0xfffffff1));
        let job = Stream::combine(mock, &ops, 504, Input::Host(&a), Input::Host(&b)).unwrap();
        let mut out = [0; 504];
        assert!(!job.resolve(&mut out));
        for i in 0..504 {
            assert_eq!(out[i], (a[i] << (b[i] & 31)) >> (i & 31));
        }
        let a: [u32; 504] = core::array::from_fn(|i| (i as u32).wrapping_mul(0x81000011));
        ops[0] = [42 | 512, 0];
        ops[1] = [36, -617283i32 as u32];
        ops[2] = [37, 1234567];
        let job = Stream::combine(mock, &ops, 504, Input::Host(&a), Input::Host(&b)).unwrap();
        assert!(!job.resolve(&mut out));
        for i in 0..504 {
            let shifted = (a[i] as i32) >> (b[i] & 31);
            assert_eq!(out[i], shifted.clamp(-617283, 1234567) as u32);
        }
    }

    #[test]
    fn paired_host_views_capture_once_and_replay_after_mutation() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, 3, _, _, _, _, 0, 0, _, _] => Some(1),
                [op::STREAM_RUN, 0, 3, _, _, _, _, 0, 1, 0, 0] => Some(2),
                [op::STREAM_RUN, 1, 3, 0, 0, _, _, 0, 0, _, _] => Some(3),
                [op::STREAM_RUN, 0, 3, _, _, _, _, 0, 2, 0] => Some(4),
                [op::STREAM_READ, 1..=4, ..] => None,
                [op::STREAM_RELEASE, 1..=4] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [82 | deados_abi::WORD_WRITE_SECOND, 3];
        ops[1] = [30 | 512, 0];
        let mut a = [1, 2, 3];
        let mut b = [4, 5, 6];
        let x = Input::Host(&a);
        let y = Input::Host(&b);
        assert!(Stream::combine(mock, &ops, 2, x, y).is_none());
        let joined = Stream::combine(mock, &ops, 3, x, y).unwrap();
        let same = Stream::combine(mock, &ops, 3, x, x).unwrap();
        let left = Stream::combine(mock, &ops, 3, Input::Resident(&joined, 0), x).unwrap();
        let right = Stream::combine(mock, &ops, 3, y, Input::Resident(&same, 0)).unwrap();
        a.fill(0);
        b.fill(0);
        for (job, expected) in [
            (joined, [13, 17, 21]),
            (same, [4, 8, 12]),
            (left, [16, 23, 30]),
            (right, [16, 29, 42]),
        ] {
            let mut out = [0; 3];
            assert!(!job.resolve(&mut out));
            assert_eq!(out, expected);
        }
    }

    #[test]
    fn paired_recovery_keeps_each_origin_and_survives_rejection() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, n, ..] => Some(n),
                [op::STREAM_RUN, 8, 6, 0, 0, _, _, 1] => Some(9),
                [op::STREAM_RUN, 9, 3, 0, 0, _, _, 2, 7, 4] => Some(10),
                [op::STREAM_RUN, 9, 3, 0, 0, _, _, 2, 7, 3] => None,
                [op::STREAM_READ, 10, ..] => None,
                [op::STREAM_RELEASE, 7..=10] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let a = Stream::upload(mock, &[10; 8], &ops).unwrap();
        let b = Stream::upload(mock, &[50; 7], &ops).unwrap();
        let left = a.derive_range(&ops, 1, 6).unwrap();
        ops[0] = [82 | deados_abi::WORD_WRITE_SECOND, 3];
        ops[1] = [30 | 256, 0];
        ops[2] = [87 | 512, 0];
        assert!(left.derive_inputs(&ops, 2, 3, Some((&b, 5))).is_none());
        assert!(left.derive_inputs(&ops, 2, 3, Some((&b, 3))).is_none());
        let next = left.derive_inputs(&ops, 2, 3, Some((&b, 4))).unwrap();
        drop((a, b, left));
        let mut out = [0; 3];
        assert!(!next.resolve(&mut out));
        assert_eq!(out, [15 ^ 162, 18 ^ 165, 21 ^ 168]);
    }

    #[test]
    fn paired_edit_preserves_the_parent_on_rejection_and_replays_both_views() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, n, ..] => Some(n),
                [op::STREAM_COPY, 9, 1, 7, 2, 3, 8, 4, _, _, 7, 3] => None,
                [op::STREAM_COPY, 9, 1, 7, 2, 3, 8, 4, _, _, 7, 4] => Some(10),
                [op::STREAM_READ, 9 | 10, ..] => None,
                [op::STREAM_RELEASE, 7..=10] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let a = Stream::upload(mock, &[10; 8], &ops).unwrap();
        let b = Stream::upload(mock, &[50; 7], &ops).unwrap();
        let parent = Stream::upload(mock, &[100; 9], &ops).unwrap();
        ops[0] = [82 | deados_abi::WORD_WRITE_SECOND, 3];
        ops[1] = [30 | 256, 0];
        ops[2] = [87 | 512, 0];
        let edit = |start| {
            parent.combine_range(
                1,
                7,
                2,
                3,
                Input::Resident(&a, 4),
                Input::Resident(&b, start),
                &ops,
            )
        };
        assert!(edit(5).is_none());
        assert!(edit(3).is_none());
        let next = edit(4).unwrap();
        let mut old = [0; 9];
        assert!(!parent.resolve(&mut old));
        assert_eq!(old, [100, 101, 102, 103, 104, 105, 106, 107, 108]);
        drop((parent, a, b));
        let mut out = [0; 7];
        assert!(!next.resolve(&mut out));
        assert_eq!(out, [101, 102, 14 ^ 162, 16 ^ 165, 18 ^ 168, 106, 107]);
    }

    #[test]
    fn transformed_donor_replays_local_indices_and_rolls_back_rejections() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, n, ..] => Some(n),
                [op::STREAM_COPY, 8, 1, 6, 2, 3, 7, 4, _, _] => Some(9),
                [op::STREAM_COPY, 9, 0, 6, 0, 1, 7, 1, _, _] => None,
                [op::STREAM_READ, ..] => None,
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let a = Stream::upload(mock, &[10; 8], &ops).unwrap();
        let b = Stream::upload(mock, &[50; 7], &ops).unwrap();
        ops[0] = [82 | 256, 0];
        ops[1] = [30, 2];
        assert!(a.transform_range(1, 6, 2, &b, 5, 3, Some(&ops)).is_none());
        let c = a.transform_range(1, 6, 2, &b, 4, 3, Some(&ops)).unwrap();
        assert!(c.transform_range(0, 6, 0, &b, 1, 1, Some(&ops)).is_none());
        drop((a, b));
        let mut out = [0; 6];
        assert!(!c.resolve(&mut out));
        assert_eq!(out, [11, 12, 2, 57, 114, 16]);
    }

    #[test]
    fn lost_donor_and_receiver_replay_from_independent_ranges() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, n, ..] => Some(n),
                [op::STREAM_COPY, 6, 1, 4, 1, 2, 5, 3] => Some(7),
                [op::STREAM_COPY, 7, 0, 4, 3, 1, 7, 1] => Some(8),
                [op::STREAM_READ, ..] => None,
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let a = Stream::upload(mock, &[10; 6], &ops).unwrap();
        let b = Stream::upload(mock, &[50; 5], &ops).unwrap();
        assert!(a.copy_range(1, 4, 1, &b, 4, 2).is_none());
        let c = a.copy_range(1, 4, 1, &b, 3, 2).unwrap();
        let d = c.copy_range(0, 4, 3, &c, 1, 1).unwrap();
        drop((a, b, c));
        let mut out = [0; 4];
        assert!(!d.resolve(&mut out));
        assert_eq!(out, [11, 53, 54, 53]);
    }

    #[test]
    fn overwritten_self_copies_keep_only_the_visible_donor_and_its_own_inputs() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, id, ..] => Some(id + 1),
                [op::STREAM_PATCH, id, 0, 11, 1, 3, ..] => Some(id + 1),
                [op::STREAM_COPY, id, _, _, 7, 3, donor, 1] if id == donor => Some(id + 1),
                [op::STREAM_COPY, _, _, _, 7, 3, _, 0] | [op::STREAM_READ, ..] => None,
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let mut src = Stream::upload(mock, &[10; 14], &ops).unwrap();
        src = src.derive_range(&ops, 2, 11).unwrap();
        let mut out = [0; 11];
        for i in 1..=300u32 {
            src.run_range(&ops, 1, 3).unwrap();
            src = src.copy_range(0, 11, 7, &src, 1, 3).unwrap();
            assert!(src.copy_range(0, 11, 7, &src, 0, 3).is_none());
            assert!(!src.resolve(&mut out));
            assert_eq!(out, [12, 14, 16 + i, 20, 20, 22, 24, 14, 16 + i, 20, 32]);
            assert_eq!(src.replay_cost(), 1);
            // Replace the source only. The previous destination still
            // depends on the three words as they were before replacement.
            let bytes = Arc::new(
                [14u32, 16 + i, 18]
                    .into_iter()
                    .flat_map(u32::to_le_bytes)
                    .collect(),
            );
            src = src.patch(0, 11, 1, bytes).unwrap();
            assert!(!src.resolve(&mut out));
            assert_eq!(out, [12, 14, 16 + i, 18, 20, 22, 24, 14, 16 + i, 20, 32]);
        }
    }

    #[test]
    fn overlapping_replacements_release_bytes_only_when_completely_covered() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN | op::STREAM_PATCH, id, ..] => Some(id + 1),
                [op::STREAM_READ, ..] => None,
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let src = Stream::upload(mock, &alloc::vec![0; MAX_WORDS], &ops).unwrap();
        let n = MAX_WORDS / 2 + 1;
        let fill = |x| Arc::new(alloc::vec![x; n * 4]);
        let old = src.patch(0, MAX_WORDS, 2, fill(1)).unwrap();
        assert!(old.patch(0, MAX_WORDS, 3, fill(2)).is_none());
        let next = old.patch(1, MAX_WORDS - 1, 1, fill(3)).unwrap();
        let mut out = [0; 2];
        assert!(!old.resolve_range(1, &mut out));
        assert_eq!(out, [1, 0x01010101]);
        assert!(!next.resolve_range(n, &mut out));
        assert_eq!(out, [0x03030303, n as u32 + 2]);
        assert!(!next.resolve_range(0, &mut out));
        assert_eq!(out, [1, 0x03030303]);
    }

    #[test]
    fn replay_matches_visible_lanes_across_sliced_and_paired_edits() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN | op::STREAM_COPY | op::STREAM_PATCH, id, ..] => Some(id + 1),
                [op::STREAM_READ, ..] => None,
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut lane = [[0; 2]; 8];
        lane[0] = [30 | 256, 0];
        let mut pair = [[0; 2]; 8];
        pair[0] = [deados_abi::WORD_WRITE_SECOND | 256 | 87, 0];
        pair[1] = [30 | 512, 0];
        let mut state = 0x91827365u32;
        let mut pick = |max| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as usize % max
        };
        let mut accepted = [0; 4];
        for _ in 0..64 {
            let mut reference = [0u32; 32];
            for v in &mut reference {
                *v = pick(1 << 20) as u32;
            }
            let mut stream = Stream::upload(mock, &reference, &lane).unwrap();
            for (i, v) in reference.iter_mut().enumerate() {
                *v += i as u32;
            }
            let mut values = &mut reference[..];
            for _ in 0..32 {
                let trim = usize::from(values.len() > 16 && pick(3) == 0);
                let n = values.len() - trim;
                let len = 1 + pick(n);
                let at = pick(n - len + 1);
                let a = pick(values.len() - len + 1);
                let b = pick(values.len() - len + 1);
                let choice = pick(4);
                let old = &stream;
                let mut expected = [0u32; 32];
                for (i, word) in expected[..len].iter_mut().enumerate() {
                    *word = match choice {
                        0 => pick(1 << 20) as u32,
                        1 => values[a + i],
                        2 => values[a + i].wrapping_add(i as u32),
                        _ => values[a + i].wrapping_add(values[b + i] ^ i as u32),
                    };
                }
                let result = match choice {
                    0 => old.patch(
                        trim,
                        n,
                        at,
                        Arc::new(
                            expected[..len]
                                .iter()
                                .flat_map(|x| x.to_le_bytes())
                                .collect(),
                        ),
                    ),
                    1 => old.copy_range(trim, n, at, old, a, len),
                    2 => old.transform_range(trim, n, at, old, a, len, Some(&lane)),
                    _ => old.combine_range(
                        trim,
                        n,
                        at,
                        len,
                        Input::Resident(old, a),
                        Input::Resident(old, b),
                        &pair,
                    ),
                };
                if let Some(next) = result {
                    stream = next;
                    values = &mut values[trim..];
                    values[at..at + len].copy_from_slice(&expected[..len]);
                    accepted[choice] += 1;
                }
                let mut out = [0; 32];
                assert!(!stream.resolve(&mut out[..values.len()]));
                assert_eq!(&out[..values.len()], values);
            }
        }
        assert!(accepted.iter().all(|&n| n > 50), "{accepted:?}");
    }

    #[test]
    fn lost_device_replays_overlapping_patches_and_rebased_lane_indices() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, id, ..] => Some(id + 1),
                [op::STREAM_PATCH, 1, 1, 4, 1, 2, ..] => Some(2),
                [op::STREAM_PATCH, 2, 0, 4, 2, 1, ..] => Some(3),
                [op::STREAM_PATCH, 3, ..] | [op::STREAM_READ, ..] => None,
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let src = Stream::upload(mock, &[10; 6], &ops).unwrap();
        let data = |v: &[u32]| Arc::new(v.iter().flat_map(|x| x.to_le_bytes()).collect());
        assert!(src.patch(1, 4, 3, data(&[0, 1])).is_none());
        let a = src.patch(1, 4, 1, data(&[33, 44])).unwrap();
        let b = a.patch(0, 4, 2, data(&[77])).unwrap();
        assert!(b.patch(0, 4, 1, data(&[100])).is_none());
        let c = b.derive_range(&ops, 1, 3).unwrap();
        let mut out = [0; 4];
        assert!(!a.resolve(&mut out));
        assert_eq!(out, [11, 33, 44, 14]);
        drop((src, a, b));
        assert!(!c.resolve(&mut out[..3]));
        assert_eq!(&out[..3], &[33, 78, 16]);
    }

    #[test]
    fn strided_bgra_replay_skips_padding_and_preserves_alpha() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, 5, ..] => Some(1),
                [op::STREAM_IMAGE, 1, 0, 2, 2, 0, 0x80000003] => Some(9),
                [op::STREAM_RELEASE, 1] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30, 1];
        let src = Stream::upload(mock, &[0x11223343, 1, 0xffff, 2, 3], &ops).unwrap();
        let unpack = Unpack {
            pitch: 3,
            bgra: true,
        };
        assert!(src.write_image(1, [2, 2], 0, unpack).is_none());
        let (_, img) = src.write_image(0, [2, 2], 0, unpack).unwrap();
        drop(src);
        let mut out = [[0; 4]; 4];
        img.read(&mut out);
        assert_eq!(
            out,
            [
                [0x22, 0x33, 0x44, 0x11],
                [0, 0, 2, 0],
                [0, 0, 3, 0],
                [0, 0, 4, 0]
            ]
        );
    }

    #[test]
    fn image_replay_keeps_the_original_range_after_buffer_replacement() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, source, 6, ..] => Some(source + 1),
                [op::STREAM_IMAGE, 1, 2, 2, 2, 0 | 9] => Some(9),
                [op::STREAM_IMAGE, 1, 2, 2, 2, 7] => None,
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let mut source = Stream::upload(mock, &[0, 0, 0x4433220f, 4, u32::MAX, 0], &ops).unwrap();
        assert!(
            source
                .write_image(
                    3,
                    [2, 2],
                    0,
                    Unpack {
                        pitch: 2,
                        bgra: false
                    }
                )
                .is_none()
        );
        assert!(
            source
                .write_image(
                    usize::MAX,
                    [2, 2],
                    0,
                    Unpack {
                        pitch: 2,
                        bgra: false
                    }
                )
                .is_none()
        );
        assert!(
            source
                .write_image(
                    0,
                    [0, 2],
                    0,
                    Unpack {
                        pitch: 0,
                        bgra: false
                    }
                )
                .is_none()
        );
        assert!(
            source
                .write_image(
                    2,
                    [2, 2],
                    7,
                    Unpack {
                        pitch: 2,
                        bgra: false
                    }
                )
                .is_none()
        );
        let (id, _) = source
            .write_image(
                2,
                [2, 2],
                0,
                Unpack {
                    pitch: 2,
                    bgra: false,
                },
            )
            .unwrap();
        let (_, image) = source
            .write_image(
                2,
                [2, 2],
                id,
                Unpack {
                    pitch: 2,
                    bgra: false,
                },
            )
            .unwrap();
        source.run(&ops).unwrap();
        drop(source);
        let mut pixels = [[0; 4]; 4];
        image.read(&mut pixels);
        assert_eq!(pixels, [0x44332211u32, 7, 3, 5].map(u32::to_le_bytes));
    }

    #[test]
    fn rectangular_updates_replay_in_order_without_reading_the_source() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, source, 6, ..] => Some(source + 1),
                [op::STREAM_IMAGE, 1, 0, 3, 2, 0] => Some(9),
                [op::STREAM_IMAGE, 1, 1, 2, 1, 9, 1, 1] => Some(9),
                [op::STREAM_IMAGE, 1, 5, 1, 1, 9, 1, 1] => Some(9),
                [op::STREAM_IMAGE, 1, 0, 1, 1, 9, 0, 0] => None,
                [op::STREAM_IMAGE, 2, 1, 2, 1, 9, 1, 1] => Some(9),
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let mut source = Stream::upload(mock, &[10; 6], &ops).unwrap();
        let (id, mut image) = source
            .write_image(
                0,
                [3, 2],
                0,
                Unpack {
                    pitch: 3,
                    bgra: false,
                },
            )
            .unwrap();
        assert!(
            image
                .patch(
                    &source,
                    id,
                    1,
                    [2, 1],
                    [2, 1],
                    Unpack {
                        pitch: 2,
                        bgra: false
                    }
                )
                .is_none()
        );
        assert!(
            image
                .patch(
                    &source,
                    id,
                    5,
                    [1, 1],
                    [2, 1],
                    Unpack {
                        pitch: 2,
                        bgra: false
                    }
                )
                .is_none()
        );
        image
            .patch(
                &source,
                id,
                1,
                [1, 1],
                [2, 1],
                Unpack {
                    pitch: 2,
                    bgra: false,
                },
            )
            .unwrap();
        image
            .patch(
                &source,
                id,
                5,
                [1, 1],
                [1, 1],
                Unpack {
                    pitch: 1,
                    bgra: false,
                },
            )
            .unwrap();
        assert!(
            image
                .patch(
                    &source,
                    id,
                    0,
                    [0, 0],
                    [1, 1],
                    Unpack {
                        pitch: 1,
                        bgra: false
                    }
                )
                .is_none()
        );
        let mut pixels = [[0; 4]; 6];
        image.read(&mut pixels);
        assert_eq!(pixels, [10u32, 11, 12, 13, 15, 12].map(u32::to_le_bytes));
        source.run(&ops).unwrap();
        image
            .patch(
                &source,
                id,
                1,
                [1, 1],
                [2, 1],
                Unpack {
                    pitch: 2,
                    bgra: false,
                },
            )
            .unwrap();
        drop(source);
        image.read(&mut pixels);
        assert_eq!(pixels, [10u32, 11, 12, 13, 12, 14].map(u32::to_le_bytes));
    }

    #[test]
    fn rectangular_updates_bound_distinct_donors_and_drop_only_covered_rectangles() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, _, 64, ..] => Some(2),
                [op::STREAM_IMAGE, 2, 0, 8, 8, 0] => Some(11),
                [op::STREAM_IMAGE, 2, 63, 1, 1, 11, ..] => None,
                [op::STREAM_IMAGE, 2, _, _, _, 11, ..] => Some(11),
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let unpack = Unpack {
            pitch: 8,
            bgra: false,
        };
        let base = Stream::upload(mock, &[10; 64], &ops).unwrap();
        let (id, mut image) = base.write_image(0, [8, 8], 0, unpack).unwrap();
        let mut expected = core::array::from_fn::<_, 64, _>(|i| 10 + i as u32);
        for x in 0..8 {
            let donor = Stream::upload(mock, &[100 * x as u32; 64], &ops).unwrap();
            // The same generation can serve four noncontiguous rectangles.
            for y in 0..4 {
                image.patch(&donor, id, y, [x, y], [1, 1], unpack).unwrap();
                expected[y * 8 + x] = 100 * x as u32 + y as u32;
            }
        }
        let mut next = Stream::upload(mock, &[0x00223344; 64], &ops).unwrap();
        assert!(image.patch(&next, id, 0, [0, 4], [1, 1], unpack).is_none());
        // One covered record frees a rectangle but not an entire donor.
        assert!(image.patch(&next, id, 0, [0, 0], [1, 1], unpack).is_none());
        // Free the whole first donor. Preserve the still-visible neighbors.
        image
            .patch(
                &next,
                id,
                1,
                [0, 0],
                [1, 4],
                Unpack {
                    pitch: 8,
                    bgra: true,
                },
            )
            .unwrap();
        for row in 0..4 {
            expected[row * 8] = 0x00453322 + ((row as u32 * 8) << 16);
        }
        let mut pixels = [[0; 4]; 64];
        image.read(&mut pixels);
        assert_eq!(pixels, expected.map(u32::to_le_bytes));
        // Replacing a column must retire the previous donor even at capacity.
        for n in 0..48 {
            next.run(&ops).unwrap();
            image.patch(&next, id, 3, [0, 0], [1, 4], unpack).unwrap();
            for row in 0..4 {
                expected[row * 8] = 0x00223344 + (3 + row as u32 * 8) * (n + 2);
            }
        }
        // A failed command cannot discard any accepted patches.
        assert!(image.patch(&base, id, 63, [1, 1], [1, 1], unpack).is_none());
        drop(base);
        drop(next);
        image.read(&mut pixels);
        assert_eq!(pixels, expected.map(u32::to_le_bytes));
    }

    #[test]
    fn rectangular_updates_charge_nested_loads_and_keep_absolute_view_origins() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, _, 64, ..] => Some(1),
                [op::STREAM_COPY, ..] => Some(2),
                [op::STREAM_IMAGE, 1, 0, 8, 8, 0] => Some(3),
                [op::STREAM_IMAGE, 2, 0, 1, 1, 3, 0, 0] => Some(3),
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30 | 256, 0];
        let base = Stream::upload(mock, &[0; 64], &ops).unwrap();
        let other = Stream::upload(mock, &[100; 64], &ops).unwrap();
        let mut donor = base.copy_range(1, 63, 12, &other, 1, 1).unwrap();
        for i in 2..=7 {
            donor = donor
                .copy_range(1, 64 - i, 14 - 2 * i, &other, i, 1)
                .unwrap();
        }
        let (id, mut image) = base
            .write_image(
                0,
                [8, 8],
                0,
                Unpack {
                    pitch: 8,
                    bgra: false,
                },
            )
            .unwrap();
        let one = Unpack {
            pitch: 1,
            bgra: false,
        };
        image.patch(&donor, id, 0, [0, 0], [1, 1], one).unwrap();
        // Seven loads plus the donor fill the entire additional history budget.
        // Overwriting the patch with an even deeper replay tree also fails.
        assert!(image.patch(&other, id, 0, [1, 0], [1, 1], one).is_none());
        let next = donor.copy_range(0, 57, 7, &other, 8, 1).unwrap();
        assert!(image.patch(&next, id, 0, [0, 0], [1, 1], one).is_none());
        let mut pixels = [[0; 4]; 64];
        image.read(&mut pixels);
        assert_eq!(pixels[0], 107u32.to_le_bytes());
        assert_eq!(pixels[1], 1u32.to_le_bytes());
    }

    #[test]
    fn repeated_indices_can_use_a_shorter_vertex_stream() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, n, ..] => Some(n),
                [op::STREAM_DRAW, 7, 5, 1, 6, 2, _, _, 16, 0, 0, 4, 1, 2] => Some(6),
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30, 1];
        let colors = Stream::upload(mock, &[0; 5], &ops).unwrap();
        let positions = Stream::upload(mock, &[0; 16], &ops).unwrap();
        let indices = Stream::upload(mock, &[0; 4], &ops).unwrap();
        let draw = |first, width| {
            colors.draw_resident(
                7,
                1,
                6,
                &[1, 2],
                PositionStream {
                    buffer: &positions,
                    first_word: 0,
                    clip: op::StreamClip::Gl,
                    indices: Some(IndexStream {
                        buffer: &indices,
                        first,
                        width,
                    }),
                },
            )
        };
        assert!(draw(1, 2));
        assert!(!draw(1, 4));
        assert!(!draw(3, 2));
        assert!(!draw(u32::MAX, 2));
        assert!(!draw(0, 1));
    }

    #[test]
    fn texture_fetch_requires_both_words_of_the_last_coordinate() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, n, ..] => Some(n),
                [op::STREAM_DRAW, 7, 7, 1, 3, 2, _, _, 12, 0, 0] => Some(3),
                [op::STREAM_RELEASE, _] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30, 1];
        let uv = Stream::upload(mock, &[0; 7], &ops).unwrap();
        let positions = Stream::upload(mock, &[0; 12], &ops).unwrap();
        let state = [1, op::frame::COMBINE_REPLACE << op::frame::COMBINE_SHIFT];
        let draw = |first| {
            uv.draw_resident(
                7,
                first,
                3,
                &state,
                PositionStream {
                    buffer: &positions,
                    first_word: 0,
                    clip: op::StreamClip::Gl,
                    indices: None,
                },
            )
        };
        assert!(draw(1));
        assert!(!draw(2));
        assert!(!draw(u32::MAX));
    }

    #[test]
    fn resident_draw_checks_both_ranges_and_sends_only_frame_state() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, 8, ..] => Some(1),
                [op::STREAM_RUN, 0, 32, ..] => Some(2),
                [op::STREAM_DRAW, 7, 1, 2, 6, 2, lo, hi, 2, 8, 0] if lo | hi != 0 => Some(6),
                [op::STREAM_RELEASE, 1 | 2] => Some(0),
                _ => panic!("unexpected transfer {args:?}"),
            }
        }
        let mut ops = [[0; 2]; 8];
        ops[0] = [30, 1];
        let colors = Stream::upload(mock, &[0; 8], &ops).unwrap();
        let buffer = Stream::upload(mock, &[0; 32], &ops).unwrap();
        let draw = |first, count, first_word| {
            colors.draw_resident(
                7,
                first,
                count,
                &[1, 2],
                PositionStream {
                    buffer: &buffer,
                    first_word,
                    clip: op::StreamClip::Gl,
                    indices: None,
                },
            )
        };
        assert!(draw(2, 6, 8));
        assert!(!draw(3, 6, 8));
        assert!(!draw(2, 6, 9));
        assert!(!draw(0, 5, 0));
        assert!(!draw(0, 3, u32::MAX));
    }

    #[test]
    fn nested_views_rebase_index_operands_and_replay_after_source_release() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, 7, ..] => Some(1),
                [op::STREAM_RUN, 1, 5, 0, 0, _, _, 1] => Some(2),
                [op::STREAM_RUN, 2, 3, 0, 0, _, _, 2] => Some(3),
                [op::STREAM_READ, 3, 2, _, _, 1] => None,
                [op::STREAM_RELEASE, 1..=3] => Some(0),
                _ => panic!("unexpected range"),
            }
        }
        let mut p = [[0; 2]; 8];
        p[0] = [286, 0];
        let a = Stream::upload(mock, &[10; 7], &p).unwrap();
        assert!(a.derive_range(&p, usize::MAX, 2).is_none());
        assert!(a.derive_range(&p, 5, 3).is_none());
        let b = a.derive_range(&p, 1, 5).unwrap();
        drop(a);
        let c = b.derive_range(&p, 2, 3).unwrap();
        drop(b);
        let mut out = [0; 2];
        assert!(!c.resolve_range(1, &mut out));
        assert_eq!(out, [10 + 4 + 3 + 1, 10 + 5 + 4 + 2]);
    }

    #[test]
    fn replay_after_loss_keeps_branches_and_rejected_work_separate() {
        fn mock(args: &[u32]) -> Option<u32> {
            match *args {
                [op::STREAM_RUN, 0, 3, lo, hi, ..] if lo | hi != 0 => Some(1),
                [op::STREAM_RUN, 1, 3, 0, 0, ..] => Some(2),
                [op::STREAM_RUN, 2, 3, 0, 0, ..] | [op::STREAM_READ, ..] => None,
                [op::STREAM_RELEASE, 1 | 2] => Some(0),
                _ => panic!("bad stream operation"),
            }
        }
        let mut p = [[0; 2]; 8];
        p[0] = [30, 1];
        let a = Stream::upload(mock, &[u32::MAX, 2, 3], &p).unwrap();
        p[0] = [82, 3];
        p[1] = [343, 0];
        let mut b = a.derive(&p).unwrap();
        assert!(b.run(&p).is_none());
        let mut out = [0; 3];
        assert!(!b.resolve(&mut out));
        assert_eq!(out, [0, 8, 14]);
        assert!(!a.resolve(&mut out));
        assert_eq!(out, [0, 3, 4]);
    }
}
