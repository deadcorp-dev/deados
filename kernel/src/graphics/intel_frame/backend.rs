//! Process-owned surfaces and textures on an Intel render engine
//! (deados_abi::graphics::frame). The platform lends pinned pages and an
//! awake GT. This core owns one global GTT range, the render ring and
//! every translation in that range: each page maps a live object or the
//! scratch page. Client values reach the engine only through the frame
//! decoder and the generation's encoder.
use super::gfx6::{self, Encoder, Layout, Output, Target, ring};
use super::gtt::{Heap, entry};
use super::{Batch, Object, Space};
use crate::graphics::device::Error;
use crate::graphics::frame::{Command, Decoder, Slot, Table};
use crate::graphics::memory::Pool;
use core::sync::atomic::{Ordering, fence};
use deados_abi::graphics::frame as f;
use ring::{Registers, Ring};

/// A pinned loan of whole pages that the render engine may access.
pub trait Memory {
    fn bytes(&self) -> &[u8];
    fn bytes_mut(&mut self) -> &mut [u8];
    fn words_mut(&mut self) -> &mut [u32];
    /// A volatile read of one word the engine writes.
    fn load(&self, word: usize) -> u32;
    /// Physical address of page `index`.
    fn page(&self, index: usize) -> u64;
}

pub enum Fault {
    Request(Error),
    Device(&'static str),
}

impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        Self::Request(e)
    }
}

type Outcome<T> = Result<T, Fault>;

pub const SURFACES: usize = 16;
pub const TEXTURES: usize = 4096;
const SURFACE_QUOTA: usize = SURFACES / 2;
const BATCHES: usize = 3;
const BATCH_PAGES: usize = 256;
const RING_PAGES: usize = 8;
const PROGRAM_PAGES: usize = gfx6::PROGRAM_BYTES / 4096;

/// The global GTT range the backend owns: 384 MiB to 512 MiB, above the
/// CPU aperture. Register offset of the GTT alias in the MMIO BAR.
pub const GTT_FIRST: u32 = (384 << 20) / 4096;
pub const GTT_PAGES: u32 = (128 << 20) / 4096;
const GTT_ALIAS: u32 = 0x20_0000;
const GTT_FLUSH: u32 = 0x10_1008;
/// Arbiter mode, a masked register. Before Gen8 its bits 5:4 configure
/// bit-6 address swizzling; bit 4 alone decides it for Y-tiled render and
/// sampler access (measured on an HD 3000).
const ARB_MODE: u32 = 0x4030;
const ARB_SWIZZLE: u32 = 1 << 4;
const HEAP_WORDS: usize = GTT_PAGES as usize / 64;

/// Pages of one object and where they are mapped. `used` is the last
/// sequence number of a batch that names the object.
pub struct Resident<B> {
    memory: B,
    first: u32,
    pages: u32,
    used: u32,
}

impl<B> Resident<B> {
    fn address(&self) -> u32 {
        (GTT_FIRST + self.first) * 4096
    }
}

#[derive(Clone, Copy, Default)]
pub struct SurfaceInfo {
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Default)]
pub struct TextureInfo {
    width: u16,
    height: u16,
    levels: u32,
}

impl TextureInfo {
    /// The value of a free slot, for statically allocated tables.
    pub const EMPTY: Slot<Self> = Slot {
        owner: 0,
        id: 0,
        value: Self {
            width: 0,
            height: 0,
            levels: 0,
        },
    };
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub submits: u64,
    pub batches: u64,
    pub draws: u64,
    pub vertices: u64,
    pub waits: u64,
}

pub struct Config {
    /// Y-tiled addresses flip bit 6 with bit 9. The backend programs the
    /// engine to match, so either value is consistent with CPU access.
    pub swizzle: bool,
    /// Ticks before a wait for the engine fails.
    pub timeout: u64,
}

pub struct Backend<'a, B> {
    heap: Heap<HEAP_WORDS>,
    ring: Ring,
    ring_memory: Resident<B>,
    status: Resident<B>,
    scratch: Resident<B>,
    programs: Resident<B>,
    batches: [Option<Resident<B>>; BATCHES],
    next: usize,
    surfaces: Table<SurfaceInfo, [Slot<SurfaceInfo>; SURFACES]>,
    planes: [Option<[Resident<B>; 2]>; SURFACES],
    textures: Table<TextureInfo, &'a mut [Slot<TextureInfo>]>,
    texels: &'a mut [Option<Resident<B>>],
    swizzle: bool,
    failed: bool,
    /// While the ring is ours: the registers to restore when parking.
    resumed: Option<[u32; 4]>,
    /// A copy of the last present, `width * 4` bytes a row, and its size.
    shadow: Option<Resident<B>>,
    presented: Option<(u32, u32)>,
    pub stats: Stats,
}

/// Addresses for one batch. Naming an object marks it used by `seqno`.
struct Book<'b, B> {
    batch: u32,
    programs: u32,
    scratch: u32,
    planes: &'b mut [Option<[Resident<B>; 2]>],
    texels: &'b mut [Option<Resident<B>>],
    shadow: Option<&'b mut Resident<B>>,
    seqno: u32,
}

impl<B> Space for Book<'_, B> {
    fn address(&mut self, _at: usize, object: Object, delta: u32, _write: bool) -> u32 {
        let base = match object {
            Object::Batch => self.batch,
            Object::Programs => self.programs,
            Object::Scratch => self.scratch,
            Object::Color(i) | Object::Depth(i) => {
                let planes = self.planes[i as usize].as_mut().expect("resolved surface");
                let plane = &mut planes[usize::from(matches!(object, Object::Depth(_)))];
                plane.used = self.seqno;
                plane.address()
            }
            Object::Texture(i) => {
                let texture = self.texels[i as usize].as_mut().expect("resolved texture");
                texture.used = self.seqno;
                texture.address()
            }
            // The platform names the scanout by its GTT address.
            Object::Scanout => 0,
            Object::Shadow => {
                let shadow = self.shadow.as_mut().expect("placed shadow");
                shadow.used = self.seqno;
                shadow.address()
            }
        };
        base + delta
    }
}

fn pages_for(bytes: usize) -> usize {
    bytes.div_ceil(4096)
}

/// Byte offset of depth sample (x, y) in the tiled plane.
fn depth_at(x: u32, y: u32, pitch: u32, swizzle: bool) -> usize {
    let a = gfx6::y_tiled(x * 4, y, pitch);
    (if swizzle { a ^ ((a >> 3) & 64) } else { a }) as usize
}

impl<'a, B: Memory> Backend<'a, B> {
    /// Claim the GTT range and prepare a parked render ring: the first
    /// submission takes the ring. `slots` and `texels` hold TEXTURES empty
    /// entries each. Nothing stays mapped on failure, but the range may
    /// hold scratch translations.
    pub fn start(
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        config: Config,
        slots: &'a mut [Slot<TextureInfo>],
        texels: &'a mut [Option<Resident<B>>],
    ) -> Result<Self, &'static str> {
        if slots.len() != TEXTURES || texels.len() != TEXTURES {
            return Err("frame texture tables");
        }
        let mut heap = Heap::new(GTT_PAGES);
        let mut loans: [Option<Resident<B>>; 4 + BATCHES] = core::array::from_fn(|_| None);
        let sizes = [
            1,
            1,
            RING_PAGES,
            PROGRAM_PAGES,
            BATCH_PAGES,
            BATCH_PAGES,
            BATCH_PAGES,
        ];
        for (loan, &pages) in loans.iter_mut().zip(&sizes) {
            let memory = match pool.reserve(pages) {
                Some(m) => m,
                None => {
                    for r in loans.into_iter().flatten() {
                        pool.release(r.memory);
                    }
                    return Err("frame memory");
                }
            };
            let first = heap.allocate(pages as u32).expect("fixed objects fit");
            *loan = Some(Resident {
                memory,
                first,
                pages: pages as u32,
                used: 0,
            });
        }
        let swizzle = if config.swizzle { ARB_SWIZZLE } else { 0 };
        hw.write(ARB_MODE, ARB_SWIZZLE << 16 | swizzle);
        let refused = hw.read(ARB_MODE) & ARB_SWIZZLE != swizzle;
        let scratch_page = loans[0].as_ref().map(|r| r.memory.page(0)).unwrap();
        let blank = match entry(scratch_page) {
            Some(blank) if !refused => blank,
            _ => {
                for r in loans.into_iter().flatten() {
                    pool.release(r.memory);
                }
                return Err(if refused {
                    "frame swizzle mode"
                } else {
                    "frame scratch address"
                });
            }
        };
        let [scratch, status, ring_memory, programs, b0, b1, b2] = loans.map(Option::unwrap);
        for page in 0..GTT_PAGES {
            hw.write(GTT_ALIAS + (GTT_FIRST + page) * 4, blank);
        }
        let mut backend = Self {
            heap,
            ring: Ring::new(
                ring_memory.address(),
                (RING_PAGES * 4096) as u32,
                status.address(),
                scratch.address(),
                config.timeout,
            ),
            ring_memory,
            status,
            scratch,
            programs,
            batches: [Some(b0), Some(b1), Some(b2)],
            next: 0,
            surfaces: Table::new([Slot::default(); SURFACES]),
            planes: core::array::from_fn(|_| None),
            textures: Table::new(slots),
            texels,
            swizzle: config.swizzle,
            failed: false,
            resumed: None,
            shadow: None,
            presented: None,
            stats: Stats::default(),
        };
        let fixed = [
            &backend.scratch,
            &backend.status,
            &backend.ring_memory,
            &backend.programs,
        ];
        let mapped = fixed
            .into_iter()
            .chain(backend.batches.iter().flatten())
            .try_for_each(|r| map(hw, r));
        match mapped {
            Ok(()) => {
                gfx6::programs(&mut backend.programs.memory.words_mut()[..gfx6::PROGRAM_BYTES / 4]);
                backend.status.memory.bytes_mut().fill(0);
                flush_gtt(hw);
                Ok(backend)
            }
            Err(reason) => {
                backend.release(hw, pool);
                Err(reason)
            }
        }
    }

    /// Take the ring from whatever another RCS user left. Idempotent.
    pub fn resume(&mut self, hw: &mut impl Registers) -> Outcome<()> {
        self.live()?;
        if self.resumed.is_some() {
            return Ok(());
        }
        let saved = Ring::snapshot(hw);
        fence(Ordering::SeqCst);
        let started = self.ring.start(hw, self.ring_memory.memory.words_mut());
        if let Err(reason) = started {
            // An enabled ring is empty: stop it and put the registers back.
            if self.ring.stop(hw).is_err() || self.ring.restore(hw, saved).is_err() {
                self.failed = true;
            }
            return Err(Fault::Device(reason));
        }
        self.resumed = Some(saved);
        Ok(())
    }

    /// Wait through the current tail without giving up the active ring.
    pub fn finish(&mut self, hw: &impl Registers) -> Outcome<()> {
        self.live()?;
        if self.active() {
            self.wait(hw, self.ring.seqno())?;
        }
        Ok(())
    }

    /// Wait for every submission, stop the ring and restore the registers
    /// `resume` found. Another RCS or copy engine user may then run.
    pub fn park(&mut self, hw: &mut impl Registers) -> Outcome<()> {
        let Some(saved) = self.resumed else {
            return Ok(());
        };
        self.wait(hw, self.ring.seqno())?;
        let parked = self
            .ring
            .stop(hw)
            .and_then(|()| self.ring.restore(hw, saved));
        parked.map_err(|reason| {
            self.failed = true;
            Fault::Device(reason)
        })?;
        self.resumed = None;
        Ok(())
    }

    /// True while the ring is enabled for this backend.
    pub fn active(&self) -> bool {
        self.resumed.is_some()
    }

    fn release(mut self, hw: &mut impl Registers, pool: &mut impl Pool<B>) {
        let blank = entry(self.scratch.memory.page(0)).expect("mapped scratch");
        for page in 0..GTT_PAGES {
            hw.write(GTT_ALIAS + (GTT_FIRST + page) * 4, blank);
        }
        flush_gtt(hw);
        for planes in self.planes.iter_mut().filter_map(Option::take) {
            for p in planes {
                pool.release(p.memory);
            }
        }
        for t in self.texels.iter_mut().filter_map(Option::take) {
            pool.release(t.memory);
        }
        if let Some(shadow) = self.shadow.take() {
            pool.release(shadow.memory);
        }
        for b in self.batches.into_iter().flatten() {
            pool.release(b.memory);
        }
        for r in [self.ring_memory, self.programs, self.status, self.scratch] {
            pool.release(r.memory);
        }
    }

    /// Wait for the engine, stop the ring and return every loan. A ring
    /// that does not stop keeps every page pinned.
    pub fn shutdown(
        mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
    ) -> Result<(), &'static str> {
        if self.park(hw).is_err() {
            core::mem::forget(self);
            return Err("frame engine did not stop");
        }
        self.release(hw, pool);
        Ok(())
    }

    fn done(&self) -> u32 {
        self.status.memory.load(ring::SEQNO_INDEX)
    }

    fn wait(&mut self, hw: &impl Registers, seqno: u32) -> Outcome<()> {
        if ring::passed(self.done(), seqno) {
            return Ok(());
        }
        self.stats.waits += 1;
        let status = &self.status.memory;
        let result = self
            .ring
            .wait_for(hw, seqno, || status.load(ring::SEQNO_INDEX));
        fence(Ordering::SeqCst);
        result.map_err(|reason| {
            self.failed = true;
            Fault::Device(reason)
        })
    }

    fn live(&self) -> Outcome<()> {
        if self.failed {
            Err(Fault::Request(Error::Lost))
        } else {
            Ok(())
        }
    }

    /// Reserve, map and record pages for a new object. One extra
    /// translation after the object keeps prefetches on the scratch page.
    fn place(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        bytes: usize,
    ) -> Outcome<Resident<B>> {
        let pages = pages_for(bytes);
        let first = self
            .heap
            .allocate(pages as u32 + 1)
            .ok_or(Error::NoMemory)?;
        let Some(memory) = pool.reserve(pages) else {
            self.heap.release(first, pages as u32 + 1);
            return Err(Error::NoMemory.into());
        };
        let r = Resident {
            memory,
            first,
            pages: pages as u32,
            used: 0,
        };
        if let Err(reason) = map(hw, &r) {
            self.heap.release(first, pages as u32 + 1);
            pool.release(r.memory);
            return Err(Fault::Device(reason));
        }
        flush_gtt(hw);
        Ok(r)
    }

    /// Unmap and release an object once the engine is done with it.
    fn evict(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        r: Resident<B>,
    ) -> Outcome<()> {
        if let Err(fault) = self.wait(hw, r.used) {
            // The engine may still read these pages: keep them pinned.
            core::mem::forget(r);
            return Err(fault);
        }
        let blank = entry(self.scratch.memory.page(0)).expect("mapped scratch");
        for page in 0..r.pages {
            hw.write(GTT_ALIAS + (GTT_FIRST + r.first + page) * 4, blank);
        }
        flush_gtt(hw);
        self.heap.release(r.first, r.pages + 1);
        pool.release(r.memory);
        Ok(())
    }

    pub fn create_surface(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        owner: u32,
        width: u32,
        height: u32,
    ) -> Outcome<u32> {
        self.live()?;
        if !(1..=f::MAX_SIDE).contains(&width) || !(1..=f::MAX_SIDE).contains(&height) {
            return Err(Error::InvalidParameter.into());
        }
        let info = SurfaceInfo { width, height };
        let (id, slot) = self
            .surfaces
            .insert(owner, info, SURFACE_QUOTA)
            .ok_or(Error::NoMemory)?;
        let color = gfx6::color_pitch(width) * height;
        let depth = gfx6::depth_pitch(width) * gfx6::depth_rows(height);
        let color = match self.place(hw, pool, color as usize) {
            Ok(r) => r,
            Err(e) => {
                self.surfaces.remove(owner, id);
                return Err(e);
            }
        };
        let depth = match self.place(hw, pool, depth as usize) {
            Ok(r) => r,
            Err(e) => {
                self.surfaces.remove(owner, id);
                let _ = self.evict(hw, pool, color);
                return Err(e);
            }
        };
        self.planes[slot] = Some([color, depth]);
        Ok(id)
    }

    pub fn release_surface(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        owner: u32,
        id: u32,
    ) -> Outcome<()> {
        let (slot, _) = self
            .surfaces
            .remove(owner, id)
            .ok_or(Error::InvalidHandle)?;
        let [color, depth] = self.planes[slot].take().expect("surface planes");
        let first = self.evict(hw, pool, color);
        self.evict(hw, pool, depth)?;
        first
    }

    pub fn create_texture(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        owner: u32,
        size: [u32; 3],
    ) -> Outcome<u32> {
        self.live()?;
        let [width, height, levels] = size;
        let largest = 32 - width.max(height).leading_zeros();
        if !(1..=f::MAX_SIDE).contains(&width)
            || !(1..=f::MAX_SIDE).contains(&height)
            || levels == 0
            || levels > largest
        {
            return Err(Error::InvalidParameter.into());
        }
        let info = TextureInfo {
            width: width as u16,
            height: height as u16,
            levels,
        };
        let (id, slot) = self
            .textures
            .insert(owner, info, TEXTURES - 1)
            .ok_or(Error::NoMemory)?;
        let bytes = Layout::new(width, height, levels).bytes() as usize;
        match self.place(hw, pool, bytes) {
            Ok(r) => {
                self.texels[slot] = Some(r);
                Ok(id)
            }
            Err(e) => {
                self.textures.remove(owner, id);
                Err(e)
            }
        }
    }

    pub fn release_texture(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        owner: u32,
        id: u32,
    ) -> Outcome<()> {
        let (slot, _) = self
            .textures
            .remove(owner, id)
            .ok_or(Error::InvalidHandle)?;
        let r = self.texels[slot].take().expect("texture pages");
        self.evict(hw, pool, r)
    }

    /// Width and height of one level.
    pub fn texture_level(&self, owner: u32, id: u32, level: u32) -> Outcome<(u32, u32)> {
        self.live()?;
        let (_, t) = self.textures.find(owner, id).ok_or(Error::InvalidHandle)?;
        if level >= t.levels {
            return Err(Error::InvalidParameter.into());
        }
        let size = |n: u16| (u32::from(n) >> level).max(1);
        Ok((size(t.width), size(t.height)))
    }

    /// Store rows `y..` of one level: whole RGBA8 rows, top row first.
    pub fn upload_rows(
        &mut self,
        hw: &impl Registers,
        owner: u32,
        id: u32,
        level: u32,
        y: u32,
        rows: &[u8],
    ) -> Outcome<()> {
        let (w, h) = self.texture_level(owner, id, level)?;
        let (slot, t) = self.textures.find(owner, id).ok_or(Error::InvalidHandle)?;
        let row = (w * 4) as usize;
        if rows.len() % row != 0 || y as usize + rows.len() / row > h as usize {
            return Err(Error::InvalidParameter.into());
        }
        let used = self.texels[slot].as_ref().expect("texture pages").used;
        self.wait(hw, used)?;
        let layout = Layout::new(u32::from(t.width), u32::from(t.height), t.levels);
        let pitch = layout.pitch as usize;
        let base = layout.offset(level) as usize + y as usize * pitch;
        let bytes = self.texels[slot].as_mut().unwrap().memory.bytes_mut();
        for (i, src) in rows.chunks_exact(row).enumerate() {
            let at = base + i * pitch;
            bytes[at..at + row].copy_from_slice(src);
        }
        Ok(())
    }

    fn texture(&self, owner: u32, id: u32) -> Option<gfx6::Texture> {
        let (slot, t) = self.textures.find(owner, id)?;
        Some(gfx6::Texture {
            slot: slot as u16,
            width: u32::from(t.width),
            height: u32::from(t.height),
            levels: t.levels,
            plane: false,
        })
    }

    /// Validate a whole stream, then encode and queue it in batches.
    pub fn submit(
        &mut self,
        hw: &mut impl Registers,
        owner: u32,
        surface: u32,
        words: &[u32],
    ) -> Outcome<()> {
        self.live()?;
        let (slot, info) = self
            .surfaces
            .find(owner, surface)
            .ok_or(Error::InvalidHandle)?;
        let (width, height) = (info.width, info.height);
        for command in Decoder::new(words, width, height) {
            if let Command::State(state) = command? {
                for handle in [state.texture, state.second_texture] {
                    if handle != 0 && self.texture(owner, handle).is_none() {
                        return Err(Error::InvalidHandle.into());
                    }
                }
                if !gfx6::supports_sampling(&state) {
                    return Err(Error::Unsupported.into());
                }
            }
        }
        self.resume(hw)?;
        self.stats.submits += 1;
        let mut encoder = Encoder::new(Target {
            slot: slot as u16,
            width,
            height,
        });
        let mut commands = Decoder::new(words, width, height);
        // A command the previous batch could not finish.
        let mut current: Option<Command<'_>> = None;
        loop {
            let (index, mut batch, seqno) = self.next_batch(hw)?;
            let mut book = Book {
                batch: batch.address(),
                programs: self.programs.address(),
                scratch: self.scratch.address(),
                planes: &mut self.planes,
                texels: &mut *self.texels,
                shadow: None,
                seqno,
            };
            let (length, full) = {
                let mut out = Batch::new(batch.memory.words_mut(), &mut book);
                encoder.begin(&mut out).expect("batch fits a start");
                let mut full = false;
                loop {
                    let command = match current
                        .take()
                        .or_else(|| commands.next().map(|c| c.expect("validated")))
                    {
                        Some(c) => c,
                        None => break,
                    };
                    if let Command::State(state) = command {
                        let texture = [state.texture, state.second_texture].map(|id| {
                            if id == 0 {
                                return None;
                            }
                            let (slot, t) = self.textures.find(owner, id).expect("validated");
                            Some(gfx6::Texture {
                                slot: slot as u16,
                                width: u32::from(t.width),
                                height: u32::from(t.height),
                                levels: t.levels,
                                plane: false,
                            })
                        });
                        encoder.set_state(state, texture);
                    }
                    match encoder.command(&mut out, &command) {
                        None => {
                            current = Some(command);
                            full = true;
                            break;
                        }
                        Some(n) => {
                            if let Command::Triangles(color, data) = command
                                && n < data.len()
                            {
                                current = Some(Command::Triangles(color, &data[n..]));
                            }
                        }
                    }
                }
                encoder.end(&mut out);
                (out.length(), full)
            };
            debug_assert!(length > 0);
            self.queue(hw, index, batch, seqno)?;
            if !full {
                break;
            }
        }
        self.stats.draws += u64::from(encoder.draws);
        self.stats.vertices += u64::from(encoder.vertices);
        Ok(())
    }

    /// Wait for the next batch object. Returns its index, the object and
    /// the sequence number its submission will complete.
    fn next_batch(&mut self, hw: &impl Registers) -> Outcome<(usize, Resident<B>, u32)> {
        let index = self.next;
        let used = self.batches[index].as_ref().expect("idle batch").used;
        self.wait(hw, used)?;
        let batch = self.batches[index].take().expect("idle batch");
        Ok((index, batch, self.ring.seqno().wrapping_add(1)))
    }

    /// Execute an encoded batch from `next_batch` after everything queued.
    fn queue(
        &mut self,
        hw: &mut impl Registers,
        index: usize,
        mut batch: Resident<B>,
        seqno: u32,
    ) -> Outcome<()> {
        fence(Ordering::SeqCst);
        let submitted = self
            .ring
            .submit(hw, self.ring_memory.memory.words_mut(), batch.address());
        batch.used = seqno;
        self.batches[index] = Some(batch);
        self.next = (index + 1) % BATCHES;
        match submitted {
            Ok(s) => debug_assert_eq!(s, seqno),
            Err(reason) => {
                self.failed = true;
                return Err(Fault::Device(reason));
            }
        }
        self.stats.batches += 1;
        Ok(())
    }

    /// Queue a copy of the color plane to the platform's linear B8G8R8X8
    /// scanout, top-left pixel at GTT byte `address` with `pitch`, and to
    /// the private copy `presented` returns. The caller keeps every byte
    /// from `address` to the end of the last row mapped as scanout.
    pub fn present(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        owner: u32,
        surface: u32,
        address: u32,
        pitch: u32,
    ) -> Outcome<()> {
        self.live()?;
        let (slot, info) = self
            .surfaces
            .find(owner, surface)
            .ok_or(Error::InvalidHandle)?;
        let (width, height) = (info.width, info.height);
        let end =
            u64::from(address) + u64::from(height - 1) * u64::from(pitch) + u64::from(width) * 4;
        // RENDER_SURFACE_STATE holds a pitch below 128 KiB.
        if address % 4 != 0
            || pitch % 4 != 0
            || pitch < width * 4
            || pitch > 1 << 17
            || end > u64::from(GTT_FIRST) * 4096
        {
            return Err(Error::InvalidParameter.into());
        }
        let bytes = (width * height * 4) as usize;
        if self
            .shadow
            .as_ref()
            .is_none_or(|r| r.memory.bytes().len() < bytes)
        {
            self.presented = None;
            if let Some(old) = self.shadow.take() {
                self.evict(hw, pool, old)?;
            }
            self.shadow = Some(self.place(hw, pool, bytes)?);
        }
        self.resume(hw)?;
        let (index, mut batch, seqno) = self.next_batch(hw)?;
        let mut book = Book {
            batch: batch.address(),
            programs: self.programs.address(),
            scratch: self.scratch.address(),
            planes: &mut self.planes,
            texels: &mut *self.texels,
            shadow: self.shadow.as_mut(),
            seqno,
        };
        let mut encoder = Encoder::new(Target {
            slot: slot as u16,
            width,
            height,
        });
        let outputs = [
            Output {
                object: Object::Scanout,
                offset: address,
                pitch,
            },
            Output {
                object: Object::Shadow,
                offset: 0,
                pitch: width * 4,
            },
        ];
        let mut out = Batch::new(batch.memory.words_mut(), &mut book);
        encoder.begin(&mut out).expect("batch fits a start");
        encoder
            .present(&mut out, &outputs)
            .expect("batch fits a present");
        encoder.end(&mut out);
        self.queue(hw, index, batch, seqno)?;
        self.presented = Some((width, height));
        self.stats.draws += u64::from(encoder.draws);
        Ok(())
    }

    /// The color of the last present, `width * 4` bytes a row, once the
    /// engine has written it.
    pub fn presented(&mut self, hw: &impl Registers) -> Outcome<(u32, u32, &[u8])> {
        self.live()?;
        let (width, height) = self.presented.ok_or(Error::InvalidParameter)?;
        let used = self.shadow.as_ref().expect("placed shadow").used;
        self.wait(hw, used)?;
        let bytes = self.shadow.as_ref().unwrap().memory.bytes();
        Ok((width, height, &bytes[..(width * height * 4) as usize]))
    }

    /// Width and height of a surface; each plane holds 4 bytes a pixel.
    pub fn surface_size(&self, owner: u32, surface: u32) -> Outcome<(u32, u32)> {
        self.live()?;
        let (_, info) = self
            .surfaces
            .find(owner, surface)
            .ok_or(Error::InvalidHandle)?;
        Ok((info.width, info.height))
    }

    fn plane(&self, owner: u32, surface: u32, plane: u32) -> Outcome<(usize, SurfaceInfo, usize)> {
        let (slot, info) = self
            .surfaces
            .find(owner, surface)
            .ok_or(Error::InvalidHandle)?;
        let index = match plane {
            f::COLOR => 0,
            f::DEPTH => 1,
            _ => return Err(Error::InvalidParameter.into()),
        };
        Ok((slot, info, index))
    }

    /// Copy one plane out, top row first, after the engine finishes it.
    pub fn read(
        &mut self,
        hw: &impl Registers,
        owner: u32,
        surface: u32,
        plane: u32,
        out: &mut [u8],
    ) -> Outcome<()> {
        self.live()?;
        let (slot, info, index) = self.plane(owner, surface, plane)?;
        let (w, h) = (info.width as usize, info.height as usize);
        if out.len() != w * h * 4 {
            return Err(Error::InvalidParameter.into());
        }
        let used = self.planes[slot].as_ref().unwrap()[index].used;
        self.wait(hw, used)?;
        let bytes = self.planes[slot].as_ref().unwrap()[index].memory.bytes();
        if index == 0 {
            let pitch = gfx6::color_pitch(info.width) as usize;
            for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
                row.copy_from_slice(&bytes[y * pitch..y * pitch + w * 4]);
            }
        } else {
            let pitch = gfx6::depth_pitch(info.width);
            for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
                for (x, px) in row.chunks_exact_mut(4).enumerate() {
                    let a = depth_at(x as u32, y as u32, pitch, self.swizzle);
                    px.copy_from_slice(&bytes[a..a + 4]);
                }
            }
        }
        Ok(())
    }

    /// Replace one plane, top row first, once the engine is done with it.
    pub fn write(
        &mut self,
        hw: &impl Registers,
        owner: u32,
        surface: u32,
        plane: u32,
        data: &[u8],
    ) -> Outcome<()> {
        self.live()?;
        let (slot, info, index) = self.plane(owner, surface, plane)?;
        let (w, h) = (info.width as usize, info.height as usize);
        if data.len() != w * h * 4 {
            return Err(Error::InvalidParameter.into());
        }
        let used = self.planes[slot].as_ref().unwrap()[index].used;
        self.wait(hw, used)?;
        let swizzle = self.swizzle;
        let bytes = self.planes[slot].as_mut().unwrap()[index]
            .memory
            .bytes_mut();
        if index == 0 {
            let pitch = gfx6::color_pitch(info.width) as usize;
            for (y, row) in data.chunks_exact(w * 4).enumerate() {
                bytes[y * pitch..y * pitch + w * 4].copy_from_slice(row);
            }
        } else {
            let pitch = gfx6::depth_pitch(info.width);
            for (y, row) in data.chunks_exact(w * 4).enumerate() {
                for (x, px) in row.chunks_exact(4).enumerate() {
                    let a = depth_at(x as u32, y as u32, pitch, swizzle);
                    bytes[a..a + 4].copy_from_slice(px);
                }
            }
        }
        Ok(())
    }

    /// Release everything `owner` holds, for process exit.
    pub fn retire(
        &mut self,
        hw: &mut impl Registers,
        pool: &mut impl Pool<B>,
        owner: u32,
    ) -> Outcome<()> {
        while let Some((_, id, _)) = self.surfaces.first(owner) {
            self.release_surface(hw, pool, owner, id)?;
        }
        while let Some((_, id, _)) = self.textures.first(owner) {
            self.release_texture(hw, pool, owner, id)?;
        }
        Ok(())
    }
}

fn map<B: Memory>(hw: &mut impl Registers, r: &Resident<B>) -> Result<(), &'static str> {
    for page in 0..r.pages {
        let pte = entry(r.memory.page(page as usize)).ok_or("frame page above 1 TiB")?;
        hw.write(GTT_ALIAS + (GTT_FIRST + r.first + page) * 4, pte);
    }
    Ok(())
}

/// Make new translations visible to the engine (SNB GFX_FLSH_CNTL).
fn flush_gtt(hw: &mut impl Registers) {
    hw.write(GTT_FLUSH, 1);
    let _ = hw.read(GTT_FLUSH);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swizzled_depth_offsets_flip_bit_six_with_bit_nine() {
        let pitch = gfx6::depth_pitch(256);
        assert_eq!(depth_at(1, 0, pitch, false), 4);
        assert_eq!(depth_at(0, 1, pitch, false), 16);
        // Pixel 4 starts the second 16-byte column of the tile: bit 9.
        assert_eq!(depth_at(4, 0, pitch, false), 512);
        assert_eq!(depth_at(4, 0, pitch, true), 512 ^ 64);
        assert_eq!(depth_at(0, 4, pitch, true), 64);
    }

    extern crate std;
    use core::cell::Cell;
    use std::{collections::BTreeMap, vec, vec::Vec};

    /// An awake GT whose command streamer consumes the ring at once but
    /// never writes memory.
    #[derive(Default)]
    struct Gt {
        regs: BTreeMap<u32, u32>,
        clock: Cell<u64>,
    }

    impl Registers for Gt {
        fn read(&self, reg: u32) -> u32 {
            let value = self.regs.get(&reg).copied().unwrap_or(0);
            match reg {
                0x12_0008 => 127,
                ring::MODE => value | 1 << 9,
                _ => value,
            }
        }
        fn write(&mut self, reg: u32, value: u32) {
            let old = self.regs.get(&reg).copied().unwrap_or(0);
            let stored = match reg {
                // Masked registers. The sync flush completes immediately.
                ring::MODE | ARB_MODE => old & !(value >> 16) | value & value >> 16,
                ring::INSTPM => (old & !(value >> 16) | value & value >> 16) & !(1 << 5),
                _ => value,
            };
            self.regs.insert(reg, stored);
            if reg == ring::TAIL && self.read(ring::CONTROL) & 1 != 0 {
                self.regs.insert(ring::HEAD, value);
            }
        }
        fn ticks(&self) -> u64 {
            self.clock.set(self.clock.get() + 1);
            self.clock.get()
        }
    }

    /// Pages with separate byte and word views; this model never needs
    /// both views of one page to agree.
    struct Ram {
        bytes: Vec<u8>,
        words: Vec<u32>,
        physical: u64,
    }

    impl Memory for Ram {
        fn bytes(&self) -> &[u8] {
            &self.bytes
        }
        fn bytes_mut(&mut self) -> &mut [u8] {
            &mut self.bytes
        }
        fn words_mut(&mut self) -> &mut [u32] {
            &mut self.words
        }
        fn load(&self, word: usize) -> u32 {
            self.words[word]
        }
        fn page(&self, index: usize) -> u64 {
            self.physical + index as u64 * 4096
        }
    }

    struct Machine {
        next: u64,
        loans: usize,
    }

    impl Pool<Ram> for Machine {
        fn reserve(&mut self, pages: usize) -> Option<Ram> {
            let physical = self.next;
            self.next += pages as u64 * 4096;
            self.loans += 1;
            Some(Ram {
                bytes: vec![0; pages * 4096],
                words: vec![0; pages * 1024],
                physical,
            })
        }
        fn release(&mut self, _: Ram) {
            self.loans -= 1;
        }
    }

    #[test]
    fn parking_returns_the_ring_to_its_previous_user() {
        let previous = [0x1000_0000, 0x40, 0x40, 0x1000_1000];
        let mut gt = Gt::default();
        for (reg, value) in [ring::START, ring::HEAD, ring::TAIL, ring::STATUS_PAGE]
            .into_iter()
            .zip(previous)
        {
            gt.regs.insert(reg, value);
        }
        gt.regs.insert(ARB_MODE, ARB_SWIZZLE);
        let mut pool = Machine {
            next: 1 << 20,
            loans: 0,
        };
        let mut slots = vec![Slot::default(); TEXTURES];
        let mut texels: Vec<Option<Resident<Ram>>> = (0..TEXTURES).map(|_| None).collect();
        let config = Config {
            swizzle: false,
            timeout: 1000,
        };
        let Ok(mut backend) = Backend::start(&mut gt, &mut pool, config, &mut slots, &mut texels)
        else {
            panic!("start");
        };
        // Starting claims translations and the swizzle mode, not the ring.
        assert!(!backend.active());
        assert_eq!(gt.read(ARB_MODE), 0);
        assert_eq!(Ring::snapshot(&gt), previous);
        assert!(backend.resume(&mut gt).is_ok());
        assert!(backend.active());
        let ring_address = (GTT_FIRST + 2) * 4096;
        assert_eq!(gt.read(ring::START), ring_address);
        assert_eq!(gt.read(ring::CONTROL), (RING_PAGES as u32 - 1) * 4096 | 1);
        assert!(backend.resume(&mut gt).is_ok());
        assert!(backend.finish(&gt).is_ok());
        assert!(backend.active());
        assert!(backend.park(&mut gt).is_ok());
        assert!(backend.finish(&gt).is_ok());
        assert!(!backend.active());
        assert_eq!(gt.read(ring::CONTROL), 0);
        assert_eq!(Ring::snapshot(&gt), previous);
        assert!(backend.park(&mut gt).is_ok());
        assert!(backend.resume(&mut gt).is_ok());
        assert!(backend.shutdown(&mut gt, &mut pool).is_ok());
        assert_eq!(Ring::snapshot(&gt), previous);
        assert_eq!(pool.loans, 0);
    }

    #[test]
    fn presents_refuse_destinations_before_touching_the_engine() {
        let mut gt = Gt::default();
        let mut pool = Machine {
            next: 1 << 20,
            loans: 0,
        };
        let mut slots = vec![Slot::default(); TEXTURES];
        let mut texels: Vec<Option<Resident<Ram>>> = (0..TEXTURES).map(|_| None).collect();
        let config = Config {
            swizzle: false,
            timeout: 1000,
        };
        let Ok(mut backend) = Backend::start(&mut gt, &mut pool, config, &mut slots, &mut texels)
        else {
            panic!("start");
        };
        let surface = backend
            .create_surface(&mut gt, &mut pool, 7, 64, 48)
            .unwrap_or_else(|_| panic!("surface"));
        let loans = pool.loans;
        let refused = |r: Outcome<()>, e: Error| matches!(r, Err(Fault::Request(x)) if x == e);
        let pitch = 5504;
        let limit = GTT_FIRST * 4096;
        // The last pixel of the last row may end exactly at the range.
        let last = limit - 47 * pitch - 64 * 4;
        for (owner, id, address, pitch, error) in [
            (8, surface, 0, pitch, Error::InvalidHandle),
            (7, surface + 1, 0, pitch, Error::InvalidHandle),
            (7, surface, 2, pitch, Error::InvalidParameter),
            (7, surface, 0, 64 * 4 - 4, Error::InvalidParameter),
            (7, surface, 0, 6 + pitch, Error::InvalidParameter),
            (7, surface, 0, (1 << 17) + 4, Error::InvalidParameter),
            (7, surface, last + 4, pitch, Error::InvalidParameter),
            (7, surface, limit, pitch, Error::InvalidParameter),
            (7, surface, u32::MAX - 3, pitch, Error::InvalidParameter),
        ] {
            let r = backend.present(&mut gt, &mut pool, owner, id, address, pitch);
            assert!(refused(r, error), "{address:#x} {pitch}");
        }
        // Nothing was placed, queued or resumed, and nothing was shown.
        assert_eq!(pool.loans, loans);
        assert!(!backend.active());
        assert!(matches!(
            backend.presented(&gt),
            Err(Fault::Request(Error::InvalidParameter))
        ));
        assert!(backend.shutdown(&mut gt, &mut pool).is_ok());
        assert_eq!(pool.loans, 0);
    }
}
