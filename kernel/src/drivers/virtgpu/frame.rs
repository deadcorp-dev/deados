//! Process-owned retained surfaces and textures (deados_abi::graphics::frame).
//! Client bytes reach the device only through the private staging copy or
//! a surface's own backing. A device fault ends every frame resource.
use super::{Pages, PhysicalMemory, Queue};
use compute::stream::{self, Access};
use deados_abi::graphics::frame as f;
use deados_kernel::graphics::virtio::virgl::frame::compute;
use deados_kernel::graphics::{
    device::Error,
    frame::{Admission, Budget, Command, Decoder, Slot, Table, copy_fits},
    memory::{Pool, gpu::Backing},
    virtio::virgl::frame::{self as vf, Control, Encoder, Out, SURFACES, TEXTURES, UPLOAD_WORDS},
};

const PACKET: usize = stream::PACKET_BYTES;
const STAGING: usize = f::MAX_WORDS * 4;
const _: () = assert!(STAGING >= 2 * deados_abi::graphics::STREAM_WORDS as usize * 4);
const SURFACE_QUOTA: usize = SURFACES / 2;
const TEXTURE_QUOTA: usize = TEXTURES - 64;

#[derive(Clone, Copy)]
pub(super) enum Allocation {
    Surface(u32),
    Texture(u32),
}

pub(crate) enum Fault {
    Device(&'static str),
    Request(Error),
}

impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        Self::Request(e)
    }
}

impl From<&'static str> for Fault {
    fn from(reason: &'static str) -> Self {
        Self::Device(reason)
    }
}

type Outcome<T> = Result<T, Fault>;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub(crate) struct TextureInfo {
    width: u16,
    height: u16,
    // Number of uploadable mip levels. Zero for immutable snapshots
    // and stream images. Only stream images have zero upload stride.
    levels: u16,
    words_per_texel: u8,
    format: u8,
}

const _: () = assert!(size_of::<TextureInfo>() == 8);

impl TextureInfo {
    fn bytes(self) -> usize {
        let mut bytes = 0;
        for level in 0..self.levels.max(1) {
            bytes += usize::from((self.width >> level).max(1))
                * usize::from((self.height >> level).max(1))
                * usize::from(self.words_per_texel.max(1))
                * 4;
        }
        bytes
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SurfaceInfo {
    width: u32,
    height: u32,
    kind: f::DepthFormat,
}

impl SurfaceInfo {
    fn bytes(self) -> usize {
        (self.depth_offset() + self.plane(true)).next_multiple_of(4096)
    }
    fn stride(self, depth: bool) -> u32 {
        self.width * if depth { self.kind.bytes() } else { 4 }
    }
    fn plane(self, depth: bool) -> usize {
        (self.stride(depth) * self.height) as usize
    }
    fn depth_offset(self) -> usize {
        self.plane(false).next_multiple_of(4096)
    }
}

const TABLE_BYTES: usize = (TEXTURES * size_of::<Slot<TextureInfo>>()).next_multiple_of(4096);

struct TexturePages(Pages);

impl AsRef<[Slot<TextureInfo>]> for TexturePages {
    fn as_ref(&self) -> &[Slot<TextureInfo>] {
        // SAFETY: private zeroed pages, sized for TEXTURES slots. Every bit
        // pattern of the plain integer fields is valid.
        unsafe { core::slice::from_raw_parts(self.0.as_ref().as_ptr().cast(), TEXTURES) }
    }
}

impl AsMut<[Slot<TextureInfo>]> for TexturePages {
    fn as_mut(&mut self) -> &mut [Slot<TextureInfo>] {
        // SAFETY: as above, with the exclusive loan of the pages.
        unsafe { core::slice::from_raw_parts_mut(self.0.as_mut().as_mut_ptr().cast(), TEXTURES) }
    }
}

struct DisplayFence {
    queued: super::profile::Start,
    flush: super::profile::Start,
    batch: u64,
    dst: super::Region,
    masked: bool,
    screen: super::Region,
}

#[derive(Default)]
pub(super) struct StreamQueue {
    display: Option<DisplayFence>,
    pub(super) desktop: Option<(super::Region, super::Transfers)>,
    pub(super) after_display: u64,
    pub(super) earlier_reads: u64,
    pub(super) idle_hints: u64,
    pub(super) scene_overlaps: u64,
    pub(super) shared_flushes: u64,
    pub(super) saved_flushes: u64,
    pub(super) displayed: u64,
    pub(super) schedule: stream::Schedule,
    pub(super) deferred_jobs: u64,
    pub(super) waits: u64,
    pub(super) blits: u64,
    pub(super) peak_words: usize,
    pub(super) backlog: stream::Backlog<Pages>,
    deferred: Option<Pages>,
    queued_words: usize,
    tail: Option<stream::Tail>,
}

impl StreamQueue {
    // Neither DMA chain ever lends the writable tail. Dependent bodies
    // stay in order after the previous body's memory barrier.
    pub(super) fn can_defer(&self, payload_bytes: usize) -> bool {
        self.display.is_none()
            && self.schedule.pending()
            && stream::packet_fits(self.queued_words, payload_bytes)
    }

    fn seal(&mut self, memory: &mut PhysicalMemory<'_>) -> bool {
        let sealed = self
            .backlog
            .seal(&mut self.deferred, &mut self.queued_words, || {
                Pool::reserve(memory, PACKET / 4096)
            });
        if sealed {
            // Sealed packets take the conservative path in FIFO order.
            self.tail = None;
        }
        sealed
    }

    /// An independent compute body may be recorded behind the display
    /// fence. Seal the blit first so later work cannot delay its FLUSH.
    pub(super) fn prepare_compute(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        bytes: usize,
        controls: usize,
    ) -> bool {
        let Some(display) = self.display.as_ref() else {
            return self.prepare(memory, bytes, controls);
        };
        if controls != 0 || self.deferred.is_none() || !stream::packet_fits(0, bytes) {
            return false;
        }
        if self.queued_words != 0
            && (display.batch == self.fence() || !stream::packet_fits(self.queued_words, bytes))
        {
            return self.seal(memory);
        }
        true
    }

    pub(super) fn prepare(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        bytes: usize,
        controls: usize,
    ) -> bool {
        self.display.is_none()
            && self.schedule.pending()
            && self.schedule.fits(controls)
            && (stream::packet_fits(self.queued_words, bytes)
                || stream::packet_fits(0, bytes) && self.seal(memory))
    }

    pub(super) fn fence(&self) -> u64 {
        self.schedule.fence(self.queued_words != 0) + self.backlog.sealed() as u64
    }

    pub(super) fn can_publish(&self) -> bool {
        self.deferred.is_some() && self.desktop.is_none()
    }

    // One captured scene can wait behind a read or a scanout. Never
    // reuse the backing while queued, including before its first transfer.
    pub(super) fn start_scene(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        if self.presenting() || !self.schedule.can_publish() {
            return Ok(());
        }
        let Some((screen, transfers)) = self.desktop.as_mut() else {
            return Ok(());
        };
        let command = transfers.advance(None).ok_or("missing scene transfer")?;
        let parallel = self.schedule.independent_transfer();
        self.schedule.publish()?;
        queue.submit_send(1, command, screen.width, screen.height)?;
        self.scene_overlaps += u64::from(parallel);
        Ok(())
    }

    pub(super) fn presenting(&self) -> bool {
        self.display.is_some()
    }

    /// FLUSH depends on the blit and any outstanding desktop damage.
    /// Once posted on chain one, the screen is independent of subsequent
    /// compute and readback on chain zero.
    fn start_flush(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        if let Some(display) = self.display.as_mut()
            && self.schedule.can_publish()
            && self.schedule.completed(display.batch)
        {
            self.schedule.flush(display.batch)?;
            // TRANSFER_TO_HOST and the disjoint blit have both retired.
            // FLUSH exposes the host resource, never the gap in guest RAM.
            let visible = self
                .desktop
                .as_ref()
                .map_or(display.dst, |(_, scene)| scene.flush_region(display.dst));
            queue
                .profile
                .record(super::profile::Stage::BlitToFlush, display.queued);
            display.flush = super::profile::Start::now();
            queue.submit_send(
                1,
                super::Command::Flush(visible),
                display.screen.width,
                display.screen.height,
            )?;
        }
        Ok(())
    }

    fn reserve(&mut self, memory: &mut PhysicalMemory<'_>) -> Outcome<()> {
        if self.deferred.is_none() {
            self.deferred = Some(Pool::reserve(memory, PACKET / 4096).ok_or(Error::NoMemory)?);
        }
        Ok(())
    }

    fn allocate(&mut self, queue: &mut Queue, commands: &[Control]) -> Outcome<()> {
        if let Some(first) = self.schedule.allocate(commands)? {
            queue.allocate_resource(first)?;
        }
        Ok(())
    }

    pub(super) fn advance(
        &mut self,
        queue: &mut Queue,
        packet: &mut Pages,
        chain: usize,
    ) -> Result<(), &'static str> {
        // The ordinary device pump and a split frame under packet
        // pressure both retire responses here. A transfer response
        // cannot release the scene before its final flush.
        if chain == 1 && self.schedule.publishing() {
            let (screen, transfers) = self.desktop.as_mut().ok_or("missing desktop loan")?;
            let display = self
                .display
                .as_ref()
                .filter(|d| d.screen == *screen)
                .map(|d| d.dst);
            if let Some(command) = transfers.advance(display) {
                return queue.submit_send(1, command, screen.width, screen.height);
            }
            // Relinquish chain one so the normal blit dependencies
            // can retire, but keep the compositor loan until visibility.
            if transfers.joined() == 0 {
                self.desktop = None;
            }
        } else if chain == 1
            && self.schedule.flushing()
            && let Some((_, scene)) = &self.desktop
            && scene.joined() != 0
        {
            self.shared_flushes += 1;
            self.saved_flushes += scene.joined() as u64;
            self.desktop = None;
        }
        if chain == 1 && self.schedule.paired_active() {
            self.backlog.retire_peer();
        }
        let next = self.schedule.complete(chain)?;
        self.start_flush(queue)?;
        if let Some(next) = next.or_else(|| self.schedule.ready_read()) {
            queue.allocate_resource(next)?;
        }
        self.start_next(queue, packet)
    }

    fn start_next(&mut self, queue: &mut Queue, packet: &mut Pages) -> Result<(), &'static str> {
        // The writable tail after the sealed blit can only contain
        // separate compute. Keep it behind the submission of FLUSH.
        if !self.schedule.flushing()
            && self
                .display
                .as_ref()
                .is_some_and(|d| self.schedule.completed(d.batch))
        {
            return Ok(());
        }
        let disjoint = self.display.as_ref().is_none_or(|d| {
            self.desktop
                .as_ref()
                .is_none_or(|(_, damage)| damage.disjoint(d.dst))
        });
        if self.schedule.runnable(disjoint)
            && (self.queued_words != 0 || self.backlog.sealed() != 0)
        {
            let (n, access) = if let Some(n) = self.backlog.activate(packet) {
                (n, Access::Both)
            } else {
                core::mem::swap(packet, self.deferred.as_mut().unwrap());
                (
                    core::mem::take(&mut self.queued_words),
                    self.tail.take().ok_or("missing packet access")?.access,
                )
            };
            self.schedule.submit(disjoint, access)?;
            queue.enqueue_words(0, packet, |ticket, packet| {
                Some(vf::submit_header(ticket, packet, n))
            })?;
        }
        self.start_scene(queue)
    }

    /// At a read or presentation boundary the tail is complete.
    /// Submit it early only when all earlier work except its disjoint
    /// predecessor has retired. Allocation failure leaves the FIFO intact.
    fn pair_tail(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<(), &'static str> {
        let Some(stream::Tail { access, .. }) = self.tail else {
            return Ok(());
        };
        if self.desktop.is_some() || !self.schedule.can_pair(access) {
            return Ok(());
        }
        let Some(peer) = self.backlog.lend(&mut self.deferred, || {
            // Follow the cache's one-sixteenth limit for optional pages.
            if memory.statistics().free_pages / 16 < PACKET / 4096 {
                return None;
            }
            Pool::reserve(memory, PACKET / 4096)
        }) else {
            return Ok(());
        };
        let n = self.queued_words;
        self.schedule.pair(access)?;
        queue.enqueue_words(1, peer, |ticket, words| {
            Some(vf::submit_header(ticket, words, n))
        })?;
        self.queued_words = 0;
        self.tail = None;
        Ok(())
    }

    fn enqueue(
        &mut self,
        queue: &mut Queue,
        packet: &mut Pages,
        access: Access,
        encode: impl FnOnce(&mut Out<'_>) -> Option<()>,
    ) -> Outcome<()> {
        if self.schedule.pending() || self.presenting() {
            let bytes = self.deferred.as_mut().unwrap().as_mut();
            // SAFETY: private page-aligned packet, never the active DMA loan.
            let words = unsafe {
                core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<u32>(), bytes.len() / 4)
            };
            let mut out =
                Out::resume(&mut words[8..], self.queued_words).ok_or("stream packet offset")?;
            encode(&mut out).ok_or("stream packet bounds")?;
            self.queued_words = out.used();
            self.tail = Some(stream::Tail::push(self.tail, access));
            self.deferred_jobs += 1;
            self.after_display += u64::from(self.presenting());
            self.peak_words = self.peak_words.max(self.queued_words);
        } else {
            queue.enqueue_words(0, packet, |ticket, words| {
                let mut out = Out::new(&mut words[8..]);
                encode(&mut out)?;
                let n = out.used();
                Some(vf::submit_header(ticket, words, n))
            })?;
            self.schedule.submit(false, access)?;
        }
        Ok(())
    }
}

// Include the guest backing and logical host planes in the surface
// charge. Texture charges cover logical texels, not host driver overhead.
const CACHE_LIMIT: usize = 16 << 20;
// Global admission limit on logical planes and their private backing,
// independent of host VRAM size. The reuse pool is a subset of this.
const FRAME_LIMIT: usize = 1 << 30;
#[derive(Default)]
pub(super) struct Reuse {
    pub(super) bytes: usize,
    pub(super) peak: usize,
    pub(super) hits: u64,
    pub(super) evicted: u64,
    pub(super) parked: u64,
    images: usize,
    surfaces: usize,
}

impl Reuse {
    fn add(&mut self, n: usize) {
        self.bytes += n;
        self.peak = self.peak.max(self.bytes);
        self.parked += 1;
    }
}

pub(super) struct Frames {
    pub(super) reuse: Reuse,
    pub(super) budget: Budget,
    streams: stream::Streams,
    pub(super) arena: Option<Pages>,
    pub(super) jobs: StreamQueue,
    encoder: Encoder,
    compute: compute::Encoder,
    pub(super) compute_ready: Option<bool>,
    compute_buffer: Option<Pages>,
    reported_reuse: Option<u32>,
    packet: Pages,
    // Stream capture needs shared access to the caller's address
    // space while filling only these CPU-owned pages. Keep the
    // renderer, caches and outstanding DMA buffers in place.
    staging: core::cell::RefCell<Pages>,
    textures: Table<TextureInfo, TexturePages>,
    surfaces: Table<SurfaceInfo, [Slot<SurfaceInfo>; SURFACES]>,
    backings: [Option<Pages>; SURFACES],
    pub(super) surface_sampling: bool,
    pub(super) submits: u64,
    pub(super) packets: u64,
    pub(super) reads: u64,
    pub(super) uploads: u64,
    pub(super) writes: u64,
    pub(super) clears: u64,
    copies: u64,
}

fn words(pages: &Pages, count: usize) -> &[u32] {
    let bytes = pages.as_ref();
    // SAFETY: page-aligned private storage containing whole words.
    unsafe { core::slice::from_raw_parts(bytes.as_ptr().cast(), count.min(bytes.len() / 4)) }
}

/// Encode one body between entering and leaving the sub-context.
fn body(
    queue: &mut Queue,
    packet: &mut Pages,
    encoder: &mut Encoder,
    build: impl FnOnce(&mut Encoder, &mut Out<'_>) -> Option<()>,
) -> Result<(), &'static str> {
    queue.render_words(packet, |ticket, words| {
        let n = {
            let mut out = Out::new(&mut words[8..]);
            Encoder::enter(&mut out)?;
            build(encoder, &mut out)?;
            encoder.end(&mut out)?;
            out.used()
        };
        Some(vf::submit_header(ticket, words, n))
    })
}

impl Frames {
    pub(super) fn allocate(memory: &mut PhysicalMemory<'_>) -> Option<Self> {
        let packet = Pool::reserve(memory, PACKET / 4096)?;
        let Some(staging) = Pool::reserve(memory, STAGING / 4096) else {
            Pool::release(memory, packet);
            return None;
        };
        let Some(table) = Pool::reserve(memory, TABLE_BYTES / 4096) else {
            Pool::release(memory, staging);
            Pool::release(memory, packet);
            return None;
        };
        Some(Self {
            reuse: Default::default(),
            budget: Budget::new(FRAME_LIMIT),
            streams: stream::Streams::default(),
            arena: None,
            jobs: Default::default(),
            encoder: Encoder::default(),
            compute: Default::default(),
            compute_ready: None,
            compute_buffer: None,
            reported_reuse: None,
            packet,
            staging: core::cell::RefCell::new(staging),
            textures: Table::new(TexturePages(table)),
            surfaces: Table::new([Slot::default(); SURFACES]),
            backings: Default::default(),
            surface_sampling: false,
            submits: 0,
            packets: 0,
            reads: 0,
            uploads: 0,
            writes: 0,
            clears: 0,
            copies: 0,
        })
    }

    /// Guest storage outside the surface/texture admission budget.
    /// The packet FIFO retains one spare per high-water slot until reset.
    /// Use allocation sizes without borrowing any device-owned bytes.
    pub(super) fn auxiliary_bytes(&self) -> usize {
        let packets = 1 + usize::from(self.jobs.deferred.is_some()) + self.jobs.backlog.allocated();
        packets * PACKET
            + STAGING
            + TABLE_BYTES
            + usize::from(self.arena.is_some()) * stream::BYTES as usize
            + usize::from(self.compute_buffer.is_some()) * 4096
    }

    pub(super) fn last_handle(&self) -> u32 {
        self.surfaces
            .last_handle()
            .max(self.textures.last_handle())
            .max(self.streams.last_handle())
    }

    pub(super) fn resume_after(&mut self, serial: u32, batch: u64, display: u64) {
        self.surfaces.resume_after(serial);
        self.textures.resume_after(serial);
        self.streams.resume_after(serial);
        self.jobs.schedule.batches = batch;
        self.jobs.displayed = display;
        self.jobs.blits = display;
    }

    /// The device has been reset or all resources were freed.
    pub(super) fn release(self, memory: &mut PhysicalMemory<'_>) {
        for packet in self.jobs.backlog.storage() {
            Pool::release(memory, packet);
        }
        if let Some(packet) = self.jobs.deferred {
            Pool::release(memory, packet);
        }
        if let Some(arena) = self.arena {
            Pool::release(memory, arena);
        }
        for backing in self.backings.into_iter().flatten() {
            Pool::release(memory, backing);
        }
        if let Some(buffer) = self.compute_buffer {
            Pool::release(memory, buffer);
        }
        Pool::release(memory, self.textures.into_slots().0);
        Pool::release(memory, self.staging.into_inner());
        Pool::release(memory, self.packet);
    }

    fn control(&mut self, queue: &mut Queue, c: Control) -> Result<(), &'static str> {
        queue.render_words(&mut self.packet, |ticket, words| c.encode(ticket, words))
    }

    pub(super) fn compute_ready(&mut self, queue: &mut Queue) -> Outcome<bool> {
        if let Some(ok) = self.compute_ready {
            return Ok(ok);
        }
        let ok = queue.compute()?;
        self.compute_ready = Some(ok);
        Ok(ok)
    }

    pub(super) fn advance_stream(
        &mut self,
        queue: &mut Queue,
        chain: usize,
        renderer: Option<&mut super::render::Renderer>,
    ) -> Result<(), &'static str> {
        if chain == 1 && self.jobs.schedule.flushing() {
            let display = self.jobs.display.take().ok_or("missing scanout loan")?;
            queue
                .profile
                .record(super::profile::Stage::FrameFlush, display.flush);
            renderer
                .ok_or("missing scanout renderer")?
                .displayed_frame(display.masked);
            self.jobs.displayed += 1;
        }
        self.jobs.advance(queue, &mut self.packet, chain)
    }

    pub(super) fn run_stream(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        job: stream::Job,
    ) -> Outcome<u32> {
        if !self.compute_ready(queue)? {
            return Err(Error::Unsupported.into());
        }
        self.jobs.reserve(memory)?;
        if self.arena.is_none() {
            let pages =
                Pool::reserve(memory, stream::BYTES as usize / 4096).ok_or(Error::NoMemory)?;
            let address = pages.physical();
            // The host can own the backing even if a later setup step fails.
            self.arena = Some(pages);
            self.jobs.allocate(
                queue,
                &[stream::create(), stream::attach(address), stream::link()],
            )?;
        }
        let dispatch = self
            .streams
            .reserve(owner, &job)
            .ok_or(Error::InvalidParameter)?;
        let upload = words(self.staging.get_mut(), job.upload_words());
        let groups_x = queue.compute_groups_x();
        // Only the last body needs to be a dispatch. An earlier draw or
        // image store still prevents pairing the whole packet.
        let continuing = self.jobs.tail.is_some_and(|tail| tail.dispatch);
        let result = self
            .jobs
            .enqueue(queue, &mut self.packet, dispatch.access, |out| {
                if continuing {
                    self.streams.append(out, &dispatch, upload, groups_x)
                } else {
                    self.streams.encode(out, &dispatch, upload, groups_x)
                }
            });
        if let Err(reason) = result {
            self.streams.release(owner, dispatch.id);
            return Err(reason);
        }
        self.streams
            .submitted(&dispatch, self.jobs.fence())
            .ok_or(Fault::Device("untracked stream generation"))?;
        Ok(dispatch.id)
    }

    pub(super) fn release_stream(&mut self, owner: u32, id: u32) -> Result<(), Error> {
        self.streams.release(owner, id).ok_or(Error::InvalidHandle)
    }

    pub(super) fn read_stream(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        read: super::StreamRead,
    ) -> Outcome<Option<core::ops::Range<usize>>> {
        let command = self
            .streams
            .read(owner, read.id, read.first, read.count)
            .ok_or(Error::InvalidHandle)?;
        let Control::ReadBuffer { start, bytes, .. } = command else {
            return Err(Error::InvalidParameter.into());
        };
        let id = read.id;
        let range = start as usize..(start + bytes) as usize;
        if !read.submitted {
            // Later packets cannot modify this live generation. Let the
            // read take chain zero once its producer retires. It still
            // excludes shader submissions through transfer completion.
            let after = self
                .streams
                .producer(owner, id)
                .ok_or(Error::InvalidHandle)?;
            let tail = self.jobs.fence();
            if after > tail {
                return Err(Fault::Device("unreachable stream fence"));
            }
            self.arena.as_mut().unwrap().as_mut()[range].fill(0);
            if after == tail && after > self.jobs.schedule.batches {
                self.jobs.pair_tail(queue, memory)?;
            }
            self.jobs.schedule.read(after, command)?;
            // Exclude already submitted batches. Only count work that
            // was still queued and would previously delay the reader.
            self.jobs.earlier_reads += u64::from(after.max(self.jobs.schedule.fence(false)) < tail);
            if let Some(ready) = self.jobs.schedule.ready_read() {
                queue.allocate_resource(ready)?;
            } else if self.jobs.schedule.publishing() || self.jobs.schedule.flushing() {
                // A waiting reader makes its producer batch runnable now.
                self.jobs.start_next(queue, &mut self.packet)?;
            }
            return Ok(None);
        }
        // Ownership and extent were checked again above. A released
        // generation cannot expose its replacement to a sleeping reader.
        let start = range.start;
        let data = &mut self.arena.as_mut().unwrap().as_mut()[range];
        let bytes =
            stream::compact_read(data, id).ok_or(Fault::Device("incomplete stream transfer"))?;
        Ok(Some(start..start + bytes))
    }

    pub(super) fn stream_image(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        first: u32,
        [w, h]: [u32; 2],
        target: u32,
        origin: Option<[u32; 2]>,
        layout: u32,
    ) -> Outcome<u32> {
        if !queue.image_store() || self.arena.is_none() {
            return Err(Error::Unsupported.into());
        }
        if w > f::MAX_SIDE || h > f::MAX_SIDE || (origin.is_some() && target == 0) {
            return Err(Error::InvalidParameter.into());
        }
        let image = self
            .streams
            .image(owner, id, first, w, h, layout)
            .ok_or(Error::InvalidParameter)?;
        self.jobs.reserve(memory)?;
        let (handle, slot, overwrite) = if target == 0 {
            self.start(queue)?;
            let info = TextureInfo {
                width: w as u16,
                height: h as u16,
                levels: 0,
                words_per_texel: 0,
                format: 0,
            };
            if let Some((handle, slot)) = self.reuse_texture(owner, info) {
                (handle, slot, true)
            } else {
                let (handle, slot) = self.reserve_texture(owner, info)?;
                let format = f::TextureFormat::Rgba8;
                self.jobs.allocate(
                    queue,
                    &[
                        Control::texture(slot, w, h, 1, format),
                        Control::Link(vf::texture_resource(slot)),
                    ],
                )?;
                self.record(queue, |e, out| e.create_view(out, slot, 1, format))?;
                (handle, slot, false)
            }
        } else {
            let (slot, info) = self
                .textures
                .find(owner, target)
                .ok_or(Error::InvalidHandle)?;
            let extent = [u32::from(info.width), u32::from(info.height)];
            let fits = match origin {
                Some([x, y]) => copy_fits(extent, [x, y, w, h]),
                None => extent == [w, h],
            };
            if info.words_per_texel != 0 || info.levels != 0 || !fits {
                return Err(Error::InvalidParameter.into());
            }
            (target, slot, true)
        };
        let groups = queue.compute_groups_x();
        self.jobs
            .enqueue(queue, &mut self.packet, Access::Both, |out| {
                self.streams.store_image(
                    out,
                    image,
                    slot,
                    overwrite,
                    origin.unwrap_or_default(),
                    groups,
                )
            })?;
        self.submits += 1;
        self.packets += 1;
        Ok(handle)
    }

    pub(super) fn draw_stream(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        id: u32,
        first: u32,
        n: u32,
        state_words: usize,
        source: Option<stream::Source>,
    ) -> Outcome<(bool, u32)> {
        let (slot, info) = self
            .surfaces
            .find(owner, surface)
            .ok_or(Error::InvalidHandle)?;
        let (w, h) = (info.width, info.height);
        let header = words(self.staging.get_mut(), state_words);
        let mut decoder = Decoder::for_surface(header, w, h, info.kind);
        let Some(Ok(Command::State(state))) = decoder.next() else {
            return Err(Error::InvalidParameter.into());
        };
        if state.second_texture != 0 || state.flags & f::FOG != 0 || decoder.next().is_some() {
            return Err(Error::InvalidParameter.into());
        }
        let texture = match state.combine() {
            f::COMBINE_COLOR if state.texture == 0 => None,
            f::COMBINE_REPLACE if source.is_some() && queue.vertex_storage() => Some(
                self.textures
                    .sampled_slot(
                        owner,
                        state.texture,
                        &self.surfaces,
                        slot,
                        self.surface_sampling,
                    )
                    .ok_or(Error::InvalidHandle)?,
            ),
            _ => return Err(Error::Unsupported.into()),
        };
        let fetch = if let Some(source) = source.filter(|_| queue.vertex_storage()) {
            Some(
                self.streams
                    .vertex_fetch(owner, id, first, n, source, texture)
                    .ok_or(Error::InvalidHandle)?,
            )
        } else {
            None
        };
        let copied = if fetch.is_some() {
            None
        } else {
            let colors = self
                .streams
                .colors(owner, id, first, n)
                .ok_or(Error::InvalidHandle)?;
            let positions = if let Some(source) = source {
                if source.indices.is_some() {
                    return Err(Error::Unsupported.into());
                }
                let range = self
                    .streams
                    .positions(owner, source.id, source.first_word, n)
                    .ok_or(Error::InvalidHandle)?;
                vf::Positions::Resident(range, source.clip)
            } else {
                let data =
                    &words(self.staging.get_mut(), state_words + n as usize * 4)[state_words..];
                if data.iter().any(|b| b & 0x7f800000 == 0x7f800000) {
                    return Err(Error::InvalidParameter.into());
                }
                vf::Positions::Inline(data)
            };
            Some((positions, colors))
        };
        let access = self
            .streams
            .draw_access(owner, id, source)
            .ok_or(Error::InvalidHandle)?;
        self.jobs.reserve(memory)?;
        self.jobs.enqueue(queue, &mut self.packet, access, |out| {
            self.encoder.begin(out, slot, w, h)?;
            if let Some(fetch) = &fetch {
                self.encoder.pull_vertices(out, &state, fetch)?;
            } else {
                let (positions, colors) = copied?;
                self.encoder
                    .stream_colors(out, &state, positions, &colors)?;
            }
            self.encoder.end(out)
        })?;
        self.submits += 1;
        self.packets += 1;
        Ok((fetch.is_some(), state.texture))
    }

    pub(super) fn transform(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        tile: &compute::Tile<'_>,
        output: &mut [u32; 256],
    ) -> Outcome<u32> {
        if !self.compute_ready(queue)? {
            return Err(Error::Unsupported.into());
        }
        if self.compute_buffer.is_none() {
            let buffer: Pages = Pool::reserve(memory, 1).ok_or(Error::NoMemory)?;
            let address = buffer.physical();
            // The queue may already own the page on an error path. Retain
            // it with all other backings until a confirmed device reset.
            self.compute_buffer = Some(buffer);
            self.control(queue, compute::create())?;
            self.control(queue, compute::attach(address))?;
            self.control(queue, compute::link())?;
        }
        let bytes = compute::RESULT_BYTES as usize;
        let previous = words(self.compute_buffer.as_ref().unwrap(), bytes / 4);
        let mut reuse = 0;
        queue.render_words(&mut self.packet, |ticket, words| {
            let mut out = Out::new(&mut words[8..]);
            reuse = self.compute.dispatch(&mut out, tile, owner, previous)?;
            let n = out.used();
            Some(vf::submit_header(ticket, words, n))
        })?;
        // The shader has finished reading its inputs. Invalidate the
        // old guest mirror before requesting a fresh fenced transfer.
        self.compute_buffer.as_mut().unwrap().as_mut()[..bytes].fill(0);
        self.control(queue, compute::read())?;
        let data = words(self.compute_buffer.as_ref().unwrap(), bytes / 4);
        let Some(sequence) = self.compute.finish(owner, data, output) else {
            self.compute_ready = Some(false);
            return Err(Error::Lost.into());
        };
        if reuse == 3 && self.reported_reuse != Some(owner) {
            use core::fmt::Write;
            self.reported_reuse = Some(owner);
            let _ = writeln!(
                super::Serial::emergency(),
                "deados: VirGL compute resident pair pid={owner} sequence={sequence}"
            );
        }
        Ok(sequence)
    }

    fn start(&mut self, queue: &mut Queue) -> Outcome<()> {
        if !self.encoder.started() {
            self.jobs
                .allocate(queue, &[Control::vbo(), Control::Link(vf::VBO)])?;
            self.jobs
                .enqueue(queue, &mut self.packet, Access::Frame(0), |out| {
                    self.encoder.start(out)
                })?;
        }
        Ok(())
    }

    fn record(
        &mut self,
        queue: &mut Queue,
        build: impl FnOnce(&mut Encoder, &mut Out<'_>) -> Option<()>,
    ) -> Outcome<()> {
        self.jobs
            .enqueue(queue, &mut self.packet, Access::Frame(0), |out| {
                Encoder::enter(out)?;
                build(&mut self.encoder, out)?;
                self.encoder.end(out)
            })
    }

    pub(super) fn stream_usage(&self) -> &stream::Usage {
        &self.streams.usage
    }

    pub(super) fn cache_target(&self, memory: &PhysicalMemory<'_>) -> usize {
        self.budget
            .cache_target(CACHE_LIMIT, memory.statistics().free_pages)
    }

    pub(super) fn park_surface(
        &mut self,
        owner: u32,
        id: u32,
        memory: &PhysicalMemory<'_>,
    ) -> bool {
        let Some((_, info)) = self.surfaces.find(owner, id) else {
            return false;
        };
        let charge = info.bytes() * 2;
        if self.reuse.surfaces >= SURFACES / 4
            || self.reuse.bytes + charge > self.cache_target(memory)
        {
            return false;
        }
        self.surfaces.park(owner, id);
        self.reuse.surfaces += 1;
        self.reuse.add(charge);
        true
    }

    pub(super) fn park_texture(
        &mut self,
        owner: u32,
        id: u32,
        memory: &PhysicalMemory<'_>,
    ) -> bool {
        let Some((_, info)) = self.textures.find(owner, id) else {
            return false;
        };
        if self.reuse.images >= 16 || self.reuse.bytes + info.bytes() > self.cache_target(memory) {
            return false;
        }
        self.textures.park(owner, id);
        self.reuse.images += 1;
        self.reuse.add(info.bytes());
        true
    }

    fn reserve_texture(&mut self, owner: u32, info: TextureInfo) -> Outcome<(u32, usize)> {
        self.budget
            .reserve(info.bytes(), || {
                self.textures.insert(owner, info, TEXTURE_QUOTA)
            })
            .ok_or(Error::NoMemory.into())
    }

    fn reuse_texture(&mut self, owner: u32, info: TextureInfo) -> Option<(u32, usize)> {
        if self.reuse.images == 0 {
            return None;
        }
        let result = self.textures.revive(owner, info)?;
        self.reuse.bytes -= info.bytes();
        self.reuse.images -= 1;
        self.reuse.hits += 1;
        Some(result)
    }

    pub(super) fn admission(&self, request: Allocation) -> Admission {
        match request {
            Allocation::Surface(owner) => self.surfaces.admission(owner, SURFACE_QUOTA),
            Allocation::Texture(owner) => self.textures.admission(owner, TEXTURE_QUOTA),
        }
    }

    /// The caller drained both chains. Slots stay occupied until no
    /// queued packet can still name their views. On device error the
    /// backing remains pinned through reset.
    pub(super) fn evict(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        request: Allocation,
        slot: usize,
    ) -> Outcome<()> {
        let bytes = match request {
            Allocation::Texture(_) => {
                let info = self
                    .textures
                    .discard_parked(slot)
                    .ok_or(Error::InvalidHandle)?;
                self.destroy_texture(queue, slot)?;
                self.reuse.images -= 1;
                info.bytes()
            }
            Allocation::Surface(_) => {
                let info = self
                    .surfaces
                    .discard_parked(slot)
                    .ok_or(Error::InvalidHandle)?;
                self.destroy_surface(queue, memory, slot)?;
                self.reuse.surfaces -= 1;
                info.bytes() * 2
            }
        };
        self.reuse.bytes -= bytes;
        self.reuse.evicted += 1;
        self.budget.release(bytes);
        Ok(())
    }

    pub(super) fn trim(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: Option<u32>,
        target: usize,
    ) -> Outcome<()> {
        while self.reuse.bytes > target
            && self.reuse.images != 0
            && let Some((slot, pid, _)) = self.textures.parked(owner)
        {
            self.evict(queue, memory, Allocation::Texture(pid), slot)?;
        }
        while self.reuse.bytes > target
            && self.reuse.surfaces != 0
            && let Some((slot, pid, _)) = self.surfaces.parked(owner)
        {
            self.evict(queue, memory, Allocation::Surface(pid), slot)?;
        }
        Ok(())
    }

    pub(super) fn staging(&mut self) -> &mut [u8] {
        self.staging.get_mut().as_mut()
    }

    pub(super) fn capture_stream(
        &self,
        fill: impl FnOnce(&mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut staging = self.staging.try_borrow_mut().map_err(|_| Error::Retry)?;
        fill(staging.as_mut())
    }

    pub(super) fn create_surface(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        width: u32,
        height: u32,
        kind: f::DepthFormat,
    ) -> Outcome<u32> {
        if !(1..=f::MAX_SIDE).contains(&width) || !(1..=f::MAX_SIDE).contains(&height) {
            return Err(Error::InvalidParameter.into());
        }
        let formats = queue.formats()?;
        let supported = match kind {
            f::DepthFormat::Float32 => true,
            f::DepthFormat::Unorm16 => formats.depth16(),
            f::DepthFormat::Unorm24Stencil8 => formats.stencil8(),
        };
        if !supported {
            return Err(Error::Unsupported.into());
        }
        self.jobs.reserve(memory)?;
        let info = SurfaceInfo {
            width,
            height,
            kind,
        };
        if self.reuse.surfaces != 0
            && let Some((id, _)) = self.surfaces.revive(owner, info)
        {
            self.reuse.surfaces -= 1;
            self.reuse.bytes -= info.bytes() * 2;
            self.reuse.hits += 1;
            return Ok(id);
        }
        let bytes = info.bytes();
        let backing: Pages = Pool::reserve(memory, bytes.div_ceil(4096)).ok_or(Error::NoMemory)?;
        let Some((id, slot)) = self.budget.reserve(bytes * 2, || {
            self.surfaces.insert(owner, info, SURFACE_QUOTA)
        }) else {
            Pool::release(memory, backing);
            return Err(Error::NoMemory.into());
        };
        let address = backing.physical();
        self.backings[slot] = Some(backing);
        self.start(queue)?;
        for depth in [false, true] {
            let resource = vf::surface_resource(slot, depth);
            let at = if depth { info.depth_offset() } else { 0 };
            self.jobs.allocate(
                queue,
                &[
                    Control::surface(slot, depth, width, height, kind),
                    Control::Attach {
                        id: resource,
                        address: address + at as u64,
                        bytes: info.plane(depth) as u32,
                    },
                    Control::Link(resource),
                ],
            )?;
        }
        self.surface_sampling = formats.samples_bgra();
        let sample = self.surface_sampling;
        self.record(queue, |e, out| e.create_surface(out, slot, kind, sample))?;
        Ok(id)
    }

    pub(super) fn append_present(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        slot: usize,
        dst: super::Region,
        screen: super::Region,
        mask: Option<&super::CursorMask>,
    ) -> Outcome<u64> {
        let ticket = self.jobs.displayed.checked_add(1).ok_or(Error::Lost)?;
        if self.jobs.presenting() {
            return Err(Error::Retry.into());
        }
        let queued = super::profile::Start::now();
        let mut cursor = queue.cursor;
        self.jobs
            .enqueue(queue, &mut self.packet, Access::Frame(0), |out| {
                out.present(slot, dst, screen, mask, &mut cursor)
            })?;
        queue.cursor = cursor;
        self.jobs.blits += 1;
        self.jobs.display = Some(DisplayFence {
            queued,
            flush: Default::default(),
            batch: self.jobs.fence(),
            dst,
            masked: mask.is_some(),
            screen,
        });
        self.jobs.pair_tail(queue, memory)?;
        if self.jobs.schedule.publishing() {
            self.jobs.start_next(queue, &mut self.packet)?;
        }
        Ok(ticket)
    }

    /// Only a live surface of the caller with exactly the client extent
    /// may supply a scanout copy. Wire resource names stay private.
    pub(super) fn present_slot(
        &self,
        owner: u32,
        id: u32,
        size: (u32, u32),
    ) -> Result<usize, Error> {
        let (slot, info) = self.surfaces.find(owner, id).ok_or(Error::InvalidHandle)?;
        if size != (info.width, info.height) {
            return Err(Error::Busy);
        }
        Ok(slot)
    }

    pub(super) fn release_surface(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Outcome<()> {
        let (slot, info) = self
            .surfaces
            .remove(owner, id)
            .ok_or(Error::InvalidHandle)?;
        self.destroy_surface(queue, memory, slot)?;
        self.budget.release(info.bytes() * 2);
        Ok(())
    }

    fn destroy_surface(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        slot: usize,
    ) -> Outcome<()> {
        body(queue, &mut self.packet, &mut self.encoder, |e, out| {
            e.release_surface(out, slot, self.surface_sampling)
        })?;
        for depth in [false, true] {
            let r = vf::surface_resource(slot, depth);
            for c in [Control::Unlink(r), Control::Detach(r), Control::Free(r)] {
                self.control(queue, c)?;
            }
        }
        // On any failure leave the backing pinned through device reset.
        if let Some(backing) = self.backings[slot].take() {
            Pool::release(memory, backing);
        }
        Ok(())
    }

    pub(super) fn copy_color(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        source: u32,
        rect: [u32; 4],
        destination: Option<[u32; 3]>,
    ) -> Outcome<u32> {
        let (src, from) = self
            .surfaces
            .find(owner, source)
            .ok_or(Error::InvalidHandle)?;
        if !copy_fits([from.width, from.height], rect) {
            return Err(Error::InvalidParameter.into());
        }
        let [_, _, w, h] = rect;
        if let Some([id, x, y]) = destination {
            let (dst, to) = self.surfaces.find(owner, id).ok_or(Error::InvalidHandle)?;
            if src == dst || !copy_fits([to.width, to.height], [x, y, w, h]) {
                return Err(Error::InvalidParameter.into());
            }
            self.record(queue, |_, out| {
                Encoder::copy_color(out, src, rect, vf::CopyTarget::Surface(dst, x, y))
            })?;
            self.copies += 1;
            if self.copies <= 32 {
                use core::fmt::Write;
                let [left, top, _, _] = rect;
                let _ = writeln!(
                    super::Serial::emergency(),
                    "deados: VirGL surface copy pid={owner} source={source} from={left},{top} size={w}x{h} surface={id} at={x},{y} reads={} writes={}",
                    self.reads,
                    self.writes,
                );
            }
            return Ok(0);
        }

        // Test the sampler bit before reserving a slot or issuing any copy.
        if !queue.formats()?.samples_bgra() {
            return Err(Error::Unsupported.into());
        }
        let info = TextureInfo {
            width: w as u16,
            height: h as u16,
            levels: 0,
            words_per_texel: 1,
            format: 0,
        };
        let (id, target) = if let Some((id, slot)) = self.reuse_texture(owner, info) {
            (id, vf::CopyTarget::ExistingTexture(slot))
        } else {
            let (id, slot) = self.reserve_texture(owner, info)?;
            self.jobs.allocate(
                queue,
                &[
                    Control::snapshot(slot, w, h),
                    Control::Link(vf::texture_resource(slot)),
                ],
            )?;
            (id, vf::CopyTarget::Texture(slot))
        };
        self.record(queue, |_, out| Encoder::copy_color(out, src, rect, target))?;
        Ok(id)
    }

    pub(super) fn create_texture(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        width: u32,
        height: u32,
        levels: u32,
        format: f::TextureFormat,
    ) -> Outcome<u32> {
        let side = 1..=f::MAX_SIDE;
        if !side.contains(&width)
            || !side.contains(&height)
            || !(1..=width.max(height).ilog2() + 1).contains(&levels)
        {
            return Err(Error::InvalidParameter.into());
        }
        // RGBA8 is the baseline. Optional views require the same
        // sampler bit as their resource, before allocating a slot.
        if format != f::TextureFormat::Rgba8 && !queue.formats()?.samples(format) {
            return Err(Error::Unsupported.into());
        }
        let mip_filter = levels > 1 && queue.formats()?.texture_query_lod;
        self.jobs.reserve(memory)?;
        let info = TextureInfo {
            width: width as u16,
            height: height as u16,
            levels: levels as u16,
            words_per_texel: format.words() as u8,
            format: format as u8,
        };
        if let Some((id, _)) = self.reuse_texture(owner, info) {
            return Ok(id);
        }
        let (id, slot) = self.reserve_texture(owner, info)?;
        self.start(queue)?;
        self.jobs.allocate(
            queue,
            &[
                Control::texture(slot, width, height, levels, format),
                Control::Link(vf::texture_resource(slot)),
            ],
        )?;
        self.record(queue, |e, out| {
            if mip_filter {
                e.enable_mip_filter(out)?;
            }
            e.create_view(out, slot, levels, format)
        })?;
        Ok(id)
    }

    /// Row size in words, height in texels and rows per staged chunk.
    pub(super) fn texture_level(
        &self,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Outcome<(u32, u32, u32)> {
        let (_, t) = self.textures.find(owner, id).ok_or(Error::InvalidHandle)?;
        if level >= u32::from(t.levels) {
            return Err(Error::InvalidParameter.into());
        }
        let w = (u32::from(t.width) >> level).max(1);
        let h = (u32::from(t.height) >> level).max(1);
        // The smallest mip still contains a complete texel. Shift the
        // width before scaling to words. Three writes fit the staging area.
        let stride = w * u32::from(t.words_per_texel);
        let rows = (UPLOAD_WORDS as u32 / stride) * 3;
        Ok((stride, h, rows.min(h)))
    }

    /// Write rows already captured into staging.
    pub(super) fn upload_rows(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        id: u32,
        level: u32,
        y: u32,
        rows: u32,
    ) -> Outcome<()> {
        let (slot, t) = self.textures.find(owner, id).ok_or(Error::InvalidHandle)?;
        let (stride, h, limit) = self.texture_level(owner, id, level)?;
        let width = stride / u32::from(t.words_per_texel);
        if rows == 0 || rows > limit || y.checked_add(rows).is_none_or(|end| end > h) {
            return Err(Error::InvalidParameter.into());
        }
        let per_write = UPLOAD_WORDS as u32 / stride;
        let data = words(self.staging.get_mut(), (stride * rows) as usize);
        self.jobs
            .enqueue(queue, &mut self.packet, Access::Frame(0), |out| {
                let mut row = 0;
                for chunk in data.chunks((per_write * stride) as usize) {
                    Encoder::upload(out, slot, level, width, stride, y + row, chunk)?;
                    row += chunk.len() as u32 / stride;
                }
                Some(())
            })?;
        self.uploads += 1;
        Ok(())
    }

    pub(super) fn release_texture(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        id: u32,
    ) -> Outcome<()> {
        let (slot, info) = self
            .textures
            .remove(owner, id)
            .ok_or(Error::InvalidHandle)?;
        self.destroy_texture(queue, slot)?;
        self.budget.release(info.bytes());
        Ok(())
    }

    fn destroy_texture(&mut self, queue: &mut Queue, slot: usize) -> Outcome<()> {
        body(queue, &mut self.packet, &mut self.encoder, |e, out| {
            e.release_view(out, slot)
        })?;
        let r = vf::texture_resource(slot);
        self.control(queue, Control::Unlink(r))?;
        self.control(queue, Control::Free(r))?;
        Ok(())
    }

    /// Execute `count` words already captured into staging.
    pub(super) fn submit(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        count: usize,
    ) -> Outcome<()> {
        let (slot, info) = self
            .surfaces
            .find(owner, surface)
            .ok_or(Error::InvalidHandle)?;
        if count > f::MAX_WORDS {
            return Err(Error::InvalidParameter.into());
        }
        let (w, h) = (info.width, info.height);
        let stream = words(self.staging.get_mut(), count);
        let lookup = |id| {
            self.textures
                .sampled_slot(owner, id, &self.surfaces, slot, self.surface_sampling)
        };
        // Reject the whole stream before the device sees any of it.
        let mut clears = 0;
        for command in Decoder::for_surface(stream, w, h, info.kind).with_directional() {
            let command = command?;
            clears += u64::from(matches!(command, Command::Clear { .. }));
            if let Command::State(s) = command
                && s.texture != 0
            {
                for handle in [s.texture, s.second_texture] {
                    if handle != 0 {
                        lookup(handle).ok_or(Error::InvalidHandle)?;
                    }
                }
            }
        }
        let mut commands = Decoder::for_surface(stream, w, h, info.kind)
            .with_directional()
            .map_while(Result::ok);
        let mut pending: Option<Command<'_>> = None;
        let capture = Decoder::for_surface(stream, w, h, info.kind).surface_triangle();
        let encoder = &mut self.encoder;
        loop {
            let mut done = false;
            let mut stuck = false;
            self.jobs
                .enqueue(queue, &mut self.packet, Access::Frame(0), |out| {
                    encoder.begin(out, slot, w, h)?;
                    let mut progress = false;
                    loop {
                        let Some(command) = pending.take().or_else(|| commands.next()) else {
                            done = true;
                            break;
                        };
                        let view = match command {
                            Command::State(s) if s.texture != 0 => {
                                Some((lookup(s.texture)?, lookup(s.second_texture)))
                            }
                            _ => None,
                        };
                        match encoder.command(out, &command, view) {
                            Some(n) => {
                                progress = true;
                                pending = match command {
                                    Command::Triangles(color, data) if n < data.len() => {
                                        Some(Command::Triangles(color, &data[n..]))
                                    }
                                    Command::Directional(lights, data) if n < data.len() => {
                                        Some(Command::Directional(lights, &data[n..]))
                                    }
                                    _ => None,
                                };
                                if pending.is_some() {
                                    break;
                                }
                            }
                            None => {
                                stuck = !progress;
                                pending = Some(command);
                                break;
                            }
                        }
                    }
                    encoder.end(out)
                })?;
            self.packets += 1;
            if stuck {
                return Err(Fault::Device("frame command exceeds packet"));
            }
            if done {
                break;
            }
            // A split batch needs a fresh packet. The old one may be
            // queued behind independent allocations or another draw.
            while self.jobs.queued_words != 0 && !self.jobs.seal(memory) {
                let chain = if let Some(chain) = queue.poll()? {
                    chain
                } else {
                    self.jobs.waits += 1;
                    queue.finish()?
                };
                self.jobs.advance(queue, &mut self.packet, chain)?;
            }
        }
        if let Some((s, _)) = capture {
            use core::fmt::Write;
            let source = s.texture ^ f::SURFACE_VIEW;
            let _ = writeln!(
                super::Serial::emergency(),
                "@vg3s{}",
                super::TraceFields(&[
                    owner.into(),
                    source.into(),
                    surface.into(),
                    w.into(),
                    h.into(),
                    self.reads
                ]),
            );
        }
        self.submits += 1;
        self.clears += clears;
        Ok(())
    }

    fn plane(&self, owner: u32, surface: u32, plane: u32) -> Outcome<(usize, SurfaceInfo, usize)> {
        let (slot, info) = self
            .surfaces
            .find(owner, surface)
            .ok_or(Error::InvalidHandle)?;
        let offset = match plane {
            f::COLOR => 0,
            f::DEPTH => info.depth_offset(),
            _ => return Err(Error::InvalidParameter.into()),
        };
        Ok((slot, info, offset))
    }

    /// Read one whole plane back into the surface's private backing.
    pub(super) fn read(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Outcome<()> {
        let (slot, info, _) = self.plane(owner, surface, plane)?;
        let transfer = Control::Transfer {
            id: vf::surface_resource(slot, plane == f::DEPTH),
            width: info.width,
            height: info.height,
            stride: info.stride(plane == f::DEPTH),
            to_host: false,
        };
        self.control(queue, transfer)?;
        self.reads += 1;
        Ok(())
    }

    /// The private backing that `commit_write` sends to the device.
    pub(super) fn write_target(
        &mut self,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Outcome<&mut [u8]> {
        let (slot, info, offset) = self.plane(owner, surface, plane)?;
        let backing = self.backings[slot].as_mut().ok_or(Error::Lost)?;
        Ok(&mut backing.as_mut()[offset..offset + info.plane(plane == f::DEPTH)])
    }

    pub(super) fn commit_write(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Outcome<()> {
        let (slot, info, _) = self.plane(owner, surface, plane)?;
        let transfer = Control::Transfer {
            id: vf::surface_resource(slot, plane == f::DEPTH),
            width: info.width,
            height: info.height,
            stride: info.stride(plane == f::DEPTH),
            to_host: true,
        };
        self.control(queue, transfer)?;
        self.writes += 1;
        Ok(())
    }

    /// Compute names use the shared arena. Revoking a name does not free
    /// its backing, and reuse stays ordered behind every earlier packet.
    /// Only separately allocated slots need the device teardown path.
    pub(super) fn retire_names(&mut self, owner: u32) -> bool {
        self.compute.retire(owner);
        self.streams.retire(owner);
        if self.reported_reuse == Some(owner) {
            self.reported_reuse = None;
        }
        self.textures.owns_storage(owner) || self.surfaces.owns_storage(owner)
    }

    /// Reclaim cached and live resources after the last packet fence.
    pub(super) fn retire(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
    ) -> Outcome<usize> {
        self.trim(queue, memory, Some(owner), 0)?;
        let mut count = 0;
        while let Some((_, id, _)) = self.textures.first(owner) {
            self.release_texture(queue, owner, id)?;
            count += 1;
        }
        while let Some((_, id, _)) = self.surfaces.first(owner) {
            self.release_surface(queue, memory, owner, id)?;
            count += 1;
        }
        Ok(count)
    }
}
