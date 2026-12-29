//! QEMU virtio-vga. Keep the firmware VGA plane until the first desktop
//! clear, then drive a persistent host 2D resource backed by guest RAM.
mod frame;
pub(crate) mod profile;
mod queue;
mod render;
use super::{
    hal::{BootMmio, Pages},
    pci,
    serial::Serial,
};
use core::fmt::Write;
use deados_bootinfo::{BootInfo, Framebuffer};
use deados_kernel::{
    graphics::{
        device::Error,
        frame::Admission,
        memory::gpu::{Kind, ResourceSet},
        present::CursorMask,
        virtio::{
            BAR_BYTES, Command, Region, Registers, TraceFields, Transfers,
            frames::Frame,
            virgl::{Readback, Texture},
        },
    },
    memory::PhysicalMemory,
};
use queue::Queue;

// Serialized as the scheduling field in a packed stream image event.
#[repr(u8)]
pub(crate) enum ImageSchedule {
    Deferred = 0,
    Idle = 1,
    Drained = 2,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StreamRead {
    pub id: u32,
    pub first: Option<u32>,
    pub count: u32,
    pub submitted: bool,
}

pub(crate) enum ReadSource {
    Draw(usize),
    Target { owner: u32, ticket: u32 },
}

#[derive(Clone, Copy)]
pub(crate) struct Candidate {
    pub pci: pci::Record,
    pub base: u64,
    bar: pci::Bar,
    function: pci::Function,
}

impl Candidate {
    pub(crate) fn probe(inventory: &pci::Inventory, mode: Framebuffer) -> Option<Self> {
        let pci = inventory.find(0x1af4, 0x1050, 0x0300)?;
        let pci::Bar::Memory { base: aperture, .. } = pci.bars[0]? else {
            return None;
        };
        let bar = pci.bars[2]?;
        let pci::Bar::Memory {
            base, wide: true, ..
        } = bar
        else {
            return None;
        };
        if aperture != mode.address
            || mode.rgb
            || mode.width.checked_mul(4)? != mode.pitch
            || mode.pitch.checked_mul(mode.height)? > 16 << 20
            || base == 0
            || base % BAR_BYTES != 0
            || inventory.function(pci).command() & 2 == 0
            || pci.capabilities.malformed
        {
            return None;
        }
        base.checked_add(BAR_BYTES)?;
        Some(Self {
            pci,
            base,
            bar,
            function: inventory.function(pci),
        })
    }

    /// SAFETY: PnP owns the framebuffer and BAR 2 on the stopped boot lane.
    pub(crate) unsafe fn start(
        self,
        boot: &BootInfo<'_>,
        mapper: &mut BootMmio,
        mode: Framebuffer,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Gpu, &'static str> {
        let registers = Registers::parse(|at| self.function.read(at)).ok_or("PCI capabilities")?;
        let mapping = unsafe { mapper.map_bar(boot, self.bar, BAR_BYTES) }?;
        let (width, height) = (mode.width, mode.height);
        let mut resources = ResourceSet::new(32 << 20, 16 << 20);
        let id = resources
            .create(memory, OWNER, Kind::Color { width, height })
            .map_err(|_| "scanout allocation")?;
        let queue = match Queue::new(self.function, mapping, registers, memory) {
            Ok(queue) => queue,
            Err(reason) => {
                resources.terminate(memory, OWNER);
                return Err(reason);
            }
        };
        let Ok(ticket) = resources.pin(OWNER, &[id]) else {
            queue.release(memory);
            resources.terminate(memory, OWNER);
            return Err("scanout pin");
        };
        let address = resources
            .pinned_physical(OWNER, id, ticket)
            .expect("live scanout ticket");
        let mut gpu = Gpu {
            queue,
            renderer: None,
            resources,
            ticket,
            full: Region::full(width, height),
            damage: None,
            screen: crate::arch::physical::window::<u8>(address) as u64,
            bound: false,
            partial: false,
            failed: false,
            backing: address,
            attempted: false,
            serial: 0,
            lost_batches: 0,
            lost_displays: 0,
            desktop_transfers: 0,
            desktop_async: 0,
            scene: Transfers::default(),
            collecting: false,
            overflow: false,
            desktop_overlaps: 0,
            desktop_waits: 0,
            frames: None,
        };
        let result = gpu.initialize(memory, true, 0);
        if let Err(reason) = result {
            // Device reset discards even partially constructed resources.
            // Never hand the aperture or guest frames to a second owner
            // while command completion remains uncertain.
            assert!(gpu.queue.reset(), "VirtIO-GPU startup reset failed");
            gpu.release(memory);
            return Err(reason);
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirtIO-GPU attached {width}x{height} backing={address:#x}"
        );
        Ok(gpu)
    }
}

// Private resource set, distinct from all process-owned handle tables.
const OWNER: u32 = 1;
pub(crate) struct Gpu {
    queue: Queue,
    renderer: Option<render::Renderer>,
    resources: ResourceSet<Pages, 2>,
    ticket: u64,
    full: Region,
    damage: Option<Region>,
    pub(super) screen: u64,
    bound: bool,
    partial: bool,
    failed: bool,
    backing: u64,
    attempted: bool,
    serial: u32,
    lost_batches: u64,
    lost_displays: u64,
    desktop_transfers: u64,
    desktop_async: u64,
    scene: Transfers,
    collecting: bool,
    overflow: bool,
    desktop_overlaps: u64,
    desktop_waits: u64,
    frames: Option<frame::Frames>,
}

impl Gpu {
    fn initialize(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        boot: bool,
        serial: u32,
    ) -> Result<(), &'static str> {
        let gpu = self;
        let virgl = if boot {
            gpu.queue.start(true)?
        } else {
            gpu.queue.restart(true)?
        };
        let address = gpu.backing;
        let setup_screen = |gpu: &mut Gpu| {
            for command in [
                Command::DisplayInfo,
                Command::Create,
                Command::Attach(address),
            ] {
                gpu.send(command)?;
            }
            Ok(())
        };
        if virgl {
            gpu.renderer = render::Renderer::allocate(memory);
            let check = gpu
                .renderer
                .as_mut()
                .ok_or("renderer allocation")
                .and_then(|renderer| renderer.start(&mut gpu.queue))
                .and_then(|()| setup_screen(gpu))
                .and_then(|()| {
                    gpu.renderer
                        .as_mut()
                        .unwrap()
                        .link_screen(&mut gpu.queue, gpu.full)
                });
            if let Err(reason) = check {
                let _ = writeln!(Serial::emergency(), "deados: VirGL skipped: {reason}");
                if boot {
                    gpu.queue.start(false)?;
                } else {
                    if !gpu.queue.reset() {
                        return Err("fallback reset");
                    }
                    gpu.queue.restart(false)?;
                }
                if let Some(renderer) = gpu.renderer.take() {
                    renderer.release(memory);
                }
            } else {
                gpu.renderer.as_mut().unwrap().resume_after(serial);
                return Ok(());
            }
        }
        setup_screen(gpu)
    }

    /// Rebuild once after loss. A failed reset leaves every DMA loan
    /// intact. Only the pinned scanout and transport survive a restart.
    /// CPU-side owners can then rebuild from retained data on demand.
    #[cold]
    pub(crate) fn recover(&mut self, memory: &mut PhysicalMemory<'_>) -> bool {
        if !self.failed || self.attempted {
            return false;
        }
        self.attempted = true;
        if !self.queue.reset() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirtIO-GPU recovery reset unconfirmed"
            );
            return false;
        }
        self.scene = Transfers::default();
        self.collecting = false;
        self.drop_frames(memory);
        if let Some(renderer) = self.renderer.take() {
            self.serial = self.serial.max(renderer.last_handle());
            renderer.release(memory);
        }
        self.bound = false;
        self.partial = false;
        self.damage = None;
        let result = self
            .initialize(memory, false, self.serial)
            .and_then(|()| self.present(self.full));
        if let Err(reason) = result {
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirtIO-GPU recovery failed: {reason}, reset={reset}"
            );
            return false;
        }
        self.failed = false;
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirtIO-GPU recovered virgl={} discarded_handles={} discarded_batches={} discarded_displays={}",
            self.renderer.is_some(),
            self.serial,
            self.lost_batches,
            self.lost_displays
        );
        true
    }

    /// Caller has confirmed device reset. Include unsubmitted packets
    /// whose tickets may have escaped to user mode.
    fn drop_frames(&mut self, memory: &mut PhysicalMemory<'_>) {
        if let Some(frames) = self.frames.take() {
            self.serial = self.serial.max(frames.last_handle());
            self.lost_batches = frames.jobs.fence();
            self.lost_displays = frames.jobs.blits;
            frames.release(memory);
        }
    }

    #[cfg(feature = "virgl-profile")]
    pub(crate) fn cadence(&mut self) -> &mut deados_kernel::graphics::virtio::cadence::Cadence {
        &mut self.queue.profile.cadence
    }

    pub(crate) fn record(&mut self, stage: profile::Stage, start: profile::Start) {
        self.queue.profile.record(stage, start);
    }

    /// Drain both slots before changing resident resources or touching
    /// the scanout from the CPU. CPU staging uses separate storage.
    #[track_caller]
    pub(crate) fn service_present(&mut self, drain: bool) -> bool {
        if self.failed {
            return false;
        }
        while let Some(frames) = self.frames.as_mut()
            && frames.jobs.schedule.pending()
        {
            let result = match self.queue.poll() {
                Ok(None) if drain => {
                    #[cfg(feature = "virgl-profile")]
                    if frames.jobs.waits < 12
                        || frames.jobs.displayed != 0 && frames.jobs.waits.is_power_of_two()
                    {
                        let site = core::panic::Location::caller();
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: VirGL stream drain {}:{}",
                            site.file(),
                            site.line()
                        );
                    }
                    if frames.jobs.schedule.publishing() {
                        self.desktop_waits += 1;
                    }
                    frames.jobs.waits += 1;
                    self.queue.finish().map(Some)
                }
                ready => ready,
            };
            let reason = match result {
                Ok(None) => return true,
                Ok(Some(slot)) => {
                    match frames.advance_stream(&mut self.queue, slot, self.renderer.as_mut()) {
                        Ok(()) => continue,
                        Err(reason) => reason,
                    }
                }
                Err(reason) => reason,
            };
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL stream fence failed: {reason}, reset={reset}"
            );
            return false;
        }
        if let Some(renderer) = self.renderer.as_mut()
            && let Err(reason) = renderer.service(&mut self.queue, drain)
        {
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL async present failed: {reason}, reset={reset}"
            );
            return false;
        }
        // The lab injects a context loss with a live user generation
        // after its device fence. Complete transport teardown first to
        // avoid resetting a host with in-flight hardware work.
        #[cfg(feature = "virgl-reset-test")]
        if !self.attempted
            && self.queue.idle()
            && self.frames.as_ref().is_some_and(|f| {
                f.arena.is_some()
                    && f.jobs.schedule.batches != 0
                    && f.jobs.schedule.completed(f.jobs.fence())
                    && !f.jobs.schedule.pending()
                    && !f.jobs.schedule.reading()
                    && !f.jobs.presenting()
                    && f.jobs.desktop.is_none()
            })
            && let Some(renderer) = self.renderer.as_mut()
            && renderer.idle()
        {
            let detached = renderer.service(&mut self.queue, true).is_ok()
                && renderer.stop(&mut self.queue).is_ok()
                && (!self.bound || self.send(Command::Disable).is_ok())
                && self.send(Command::Detach).is_ok()
                && self.send(Command::Unref).is_ok();
            self.failed = true;
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL injected loss after stream retirement detached={detached}"
            );
            return false;
        }
        true
    }

    pub(crate) fn supports_triangles(&self) -> bool {
        !self.failed && self.renderer.is_some()
    }

    pub(crate) fn surface_sampling(&self) -> bool {
        self.supports_triangles() && self.frames.as_ref().is_some_and(|f| f.surface_sampling)
    }

    pub(crate) fn can_register(&self, owner: u32) -> bool {
        self.renderer
            .as_ref()
            .is_some_and(|r| r.can_register(owner))
    }

    pub(crate) fn geometry_input(
        &mut self,
        count: usize,
        textured: bool,
    ) -> Option<(&mut [u8], &mut [u8])> {
        if self.failed {
            return None;
        }
        self.renderer.as_mut()?.geometry_input(count, textured)
    }

    pub(crate) fn register_geometry(
        &mut self,
        owner: u32,
        count: usize,
        textured: bool,
    ) -> Option<u32> {
        if !self.service_present(true) {
            return None;
        }
        match self
            .renderer
            .as_mut()?
            .register(&mut self.queue, owner, count, textured)
        {
            Ok(handle) => handle,
            Err(reason) => {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL geometry failed: {reason}, reset={reset}"
                );
                None
            }
        }
    }

    // Legacy images and geometry belong to the renderer. Their name
    // tables have no aliases in stream packets or compositor transfers.
    // Preserve the wait for an outstanding legacy draw or cursor move.
    fn names_ready(&mut self) -> bool {
        !self.failed
            && (self.renderer.as_ref().is_some_and(|r| r.idle()) || self.service_present(true))
    }

    pub(crate) fn release_geometry(&mut self, owner: u32, id: Option<u32>) -> usize {
        if !self.names_ready() {
            return 0;
        }
        self.renderer
            .as_mut()
            .map_or(0, |r| r.release_geometry(owner, id))
    }

    pub(crate) fn image_input(&mut self, owner: u32, t: Texture) -> Option<&mut [u8]> {
        if self.failed {
            return None;
        }
        self.renderer.as_mut()?.image_input(owner, t)
    }

    pub(crate) fn register_image(&mut self, owner: u32, t: Texture) -> Option<u32> {
        if !self.service_present(true) {
            return None;
        }
        match self
            .renderer
            .as_mut()?
            .register_image(&mut self.queue, owner, t)
        {
            Ok(id) => Some(id),
            Err(reason) => {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL image failed: {reason}, reset={reset}"
                );
                None
            }
        }
    }

    pub(crate) fn release_image(&mut self, owner: u32, id: Option<u32>) -> usize {
        if !self.names_ready() {
            return 0;
        }
        self.renderer
            .as_mut()
            .map_or(0, |r| r.release_image(owner, id))
    }

    pub(crate) fn input(
        &mut self,
        count: usize,
        texture: Option<Texture>,
        groups: usize,
        buffer: Option<(u32, u32)>,
        image: Option<(u32, u32)>,
    ) -> Option<(&mut [u8], &mut [u8], &mut [u8], &mut [u8])> {
        if self.failed {
            return None;
        }
        self.renderer
            .as_mut()?
            .input(count, texture, groups, buffer, image)
    }

    pub(crate) fn valid(&self, count: usize) -> bool {
        self.renderer
            .as_ref()
            .is_some_and(|renderer| renderer.valid(count))
    }

    pub(crate) fn retire_target(&mut self, owner: u32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.target.retire(owner);
        }
    }

    pub(crate) fn discard_target(&mut self, owner: u32, ticket: u32) -> bool {
        self.renderer
            .as_mut()
            .is_some_and(|r| r.target.discard(owner, ticket))
    }

    pub(crate) fn stage(
        &mut self,
        owner: u32,
        previous: u32,
        count: usize,
        rect: Readback,
        background: [u32; 3],
        client: Option<(Region, Option<CursorMask>)>,
    ) -> Result<u32, Error> {
        if !self.supports_triangles() || !self.service_present(true) {
            return Err(Error::Lost);
        }
        let renderer = self.renderer.as_mut().ok_or(Error::Unsupported)?;
        let frame = client.map(|(dst, mask)| Frame {
            count,
            dst,
            screen: self.full,
            mask,
        });
        match renderer.stage(
            &mut self.queue,
            owner,
            previous,
            count,
            rect,
            background,
            frame.as_ref(),
        ) {
            Ok(ticket) => ticket.ok_or(Error::InvalidHandle),
            Err(reason) => {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL stage failed: {reason}, reset={reset}"
                );
                Err(Error::Lost)
            }
        }
    }

    pub(crate) fn draw(&mut self, rect: Readback, source: ReadSource) -> Result<[&[u8]; 2], Error> {
        if !self.supports_triangles() || !self.service_present(true) {
            return Err(Error::Lost);
        }
        let renderer = self.renderer.as_mut().ok_or(Error::Unsupported)?;
        let draw = match source {
            ReadSource::Target { owner, ticket } => {
                if !renderer.target.take(owner, ticket, rect) {
                    return Err(Error::InvalidHandle);
                }
                None
            }
            ReadSource::Draw(count) => Some(count),
        };
        match renderer.draw(&mut self.queue, draw, rect) {
            Ok(data) => Ok(data),
            Err(reason) => {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL offline: {reason}, reset={reset}"
                );
                Err(Error::Lost)
            }
        }
    }

    pub(crate) fn direct_ready(&self) -> bool {
        self.supports_triangles() && self.bound && self.damage.is_none()
    }

    pub(crate) fn publish_target(
        &mut self,
        owner: u32,
        ticket: u32,
        dst: Region,
        mask: Option<CursorMask>,
    ) -> Result<(), Error> {
        let rect = Readback::new(dst.width, dst.height).ok_or(Error::InvalidParameter)?;
        if !self.direct_ready() || !self.service_present(true) {
            return Err(Error::Lost);
        }
        let renderer = self.renderer.as_mut().ok_or(Error::Unsupported)?;
        if !renderer.target.matches(owner, ticket, rect) {
            return Err(Error::InvalidHandle);
        }
        if let Err(reason) = renderer.publish(&mut self.queue, dst, self.full, mask) {
            renderer.target.invalidate();
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL publish failed: {reason}, reset={reset}"
            );
            return Err(Error::Lost);
        }
        Ok(())
    }

    pub(crate) fn publish_frame(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        dst: Region,
        mask: Option<CursorMask>,
    ) -> Result<Option<u64>, Error> {
        let slot = self
            .frames
            .as_ref()
            .ok_or(Error::InvalidHandle)?
            .present_slot(owner, surface, (dst.width, dst.height))?;
        if !self.direct_ready() {
            return Err(Error::Lost);
        }
        if self.frames.as_ref().is_some_and(|f| f.jobs.presenting()) {
            return Err(Error::Retry);
        }
        let inline = self.frames.as_ref().is_some_and(|f| f.jobs.can_defer(0));
        if !inline && !self.service_present(true) {
            return Err(Error::Lost);
        }
        if self
            .renderer
            .as_ref()
            .is_some_and(|r| r.frame_color_ready(dst))
        {
            let screen = self.full;
            let ticket = self.issue_frame(memory, |f, q, m| {
                f.append_present(q, m, slot, dst, screen, mask.as_ref())
            })?;
            return Ok(Some(ticket));
        }
        // Large clients can require a new restoration backing on first use.
        if !self.service_present(true) {
            return Err(Error::Lost);
        }
        let renderer = self.renderer.as_mut().ok_or(Error::Unsupported)?;
        let snapshot = renderer.reserve_snapshot(memory, dst, self.full)?;
        let result = renderer.publish_frame(&mut self.queue, slot, dst, self.full, mask, snapshot);
        if let Err(reason) = result {
            renderer.target.invalidate();
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL frame present failed: {reason}, reset={reset}"
            );
            return Err(Error::Lost);
        }
        Ok(None)
    }

    pub(crate) fn frame_status(&self, ticket: u64) -> Result<bool, Error> {
        let frames = self.frames.as_ref().ok_or(Error::Lost)?;
        if ticket <= self.lost_displays {
            return Err(Error::Lost);
        }
        if frames.jobs.displayed >= ticket {
            return Ok(true);
        }
        if self.failed || !frames.jobs.presenting() {
            return Err(Error::Lost);
        }
        Ok(false)
    }

    pub(crate) fn present_client(
        &mut self,
        count: usize,
        dst: Region,
        mask: Option<CursorMask>,
    ) -> bool {
        if !self.direct_ready() || !self.drain_stream() {
            return false;
        }
        let renderer = self.renderer.as_mut().unwrap();
        if let Err(reason) = renderer.present(&mut self.queue, count, dst, self.full, mask) {
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL present failed: {reason}, reset={reset}"
            );
            return false;
        }
        true
    }

    pub(crate) fn move_cursor(
        &mut self,
        dst: Region,
        old: Option<&CursorMask>,
        new: Option<&CursorMask>,
    ) -> bool {
        if !self.direct_ready() || !self.drain_stream() {
            return false;
        }
        if old == new {
            return true;
        }
        let renderer = self.renderer.as_mut().unwrap();
        if let Err(reason) = renderer.move_cursor(&mut self.queue, dst, self.full, old, new) {
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL cursor failed: {reason}, reset={reset}"
            );
            return false;
        }
        true
    }

    pub(super) fn restore_client(&mut self, dst: Region, staged: Option<usize>) -> Option<&[u8]> {
        if !self.service_present(true) {
            return None;
        }
        match self
            .renderer
            .as_mut()?
            .restore(&mut self.queue, dst, staged)
        {
            Ok(data) => Some(data),
            Err(reason) => {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL restore failed: {reason}, reset={reset}"
                );
                None
            }
        }
    }

    /// Only pending frame DMA can shorten a BSP halt. The completion
    /// pump on the BSP owns all checks and all response buffers.
    pub(crate) fn idle_period(
        &mut self,
        poll: &mut deados_kernel::graphics::virtio::virgl::frame::compute::stream::IdlePoll,
        requested: u32,
    ) -> Option<u32> {
        let jobs = &mut self.frames.as_mut()?.jobs;
        if self.failed || !jobs.schedule.pending() {
            return None;
        }
        let period = poll.shorten(
            self.queue.retired(),
            requested,
            jobs.presenting(),
            jobs.schedule.reading(),
        )?;
        jobs.idle_hints += 1;
        Some(period)
    }

    pub(crate) fn stream_fence(&mut self) -> Result<Option<u64>, Error> {
        if !self.service_present(false) {
            return Err(Error::Lost);
        }
        let Some(f) = self.frames.as_ref() else {
            return Ok(None);
        };
        let ticket = f.jobs.fence();
        Ok((!f.jobs.schedule.completed(ticket)).then_some(ticket))
    }

    pub(crate) fn valid_fence(&self, ticket: u64) -> bool {
        self.frames
            .as_ref()
            .is_some_and(|f| ticket > self.lost_batches && ticket <= f.jobs.fence())
    }

    pub(crate) fn stream_completed(&self, ticket: u64) -> Result<bool, Error> {
        if self.failed || ticket <= self.lost_batches {
            return Err(Error::Lost);
        }
        let f = self.frames.as_ref().ok_or(Error::Lost)?;
        Ok(f.jobs.schedule.completed(ticket))
    }

    pub(crate) fn drain_stream(&mut self) -> bool {
        if self.failed {
            return false;
        }
        !self
            .frames
            .as_ref()
            .is_some_and(|f| f.jobs.schedule.pending() || f.jobs.presenting())
            || self.service_present(true)
    }

    #[track_caller]
    fn frames_ready(&mut self, memory: &mut PhysicalMemory<'_>) -> Result<(), Error> {
        if !self.supports_triangles() || !self.service_present(true) {
            return Err(Error::Unsupported);
        }
        if self.frames.is_none() {
            let mut f = frame::Frames::allocate(memory).ok_or(Error::NoMemory)?;
            f.resume_after(self.serial, self.lost_batches, self.lost_displays);
            self.frames = Some(f);
        }
        Ok(())
    }

    /// A device fault resets the device. Every frame handle then fails.
    #[track_caller]
    fn run_frame<T>(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        request: impl FnOnce(
            &mut frame::Frames,
            &mut Queue,
            &mut PhysicalMemory<'_>,
        ) -> Result<T, frame::Fault>,
    ) -> Result<T, Error> {
        self.frames_ready(memory)?;
        self.issue_frame(memory, request)
    }

    fn issue_frame<T>(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        request: impl FnOnce(
            &mut frame::Frames,
            &mut Queue,
            &mut PhysicalMemory<'_>,
        ) -> Result<T, frame::Fault>,
    ) -> Result<T, Error> {
        let frames = self.frames.as_mut().unwrap();
        match request(frames, &mut self.queue, memory) {
            Ok(value) => Ok(value),
            Err(frame::Fault::Request(error)) => Err(error),
            Err(frame::Fault::Device(reason)) => {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL frame failed: {reason}, reset={reset}"
                );
                Err(Error::Lost)
            }
        }
    }

    pub(crate) fn compute_ready(&mut self, memory: &mut PhysicalMemory<'_>) -> Result<bool, Error> {
        if !self.failed
            && let Some(ok) = self.frames.as_ref().and_then(|f| f.compute_ready)
        {
            return Ok(ok);
        }
        self.run_frame(memory, |frames, queue, _| frames.compute_ready(queue))
    }

    pub(crate) fn run_stream(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        job: deados_kernel::graphics::virtio::virgl::frame::compute::stream::Job,
    ) -> Result<u32, Error> {
        if !self.failed
            && self.frames.as_mut().is_some_and(|f| {
                f.compute_ready == Some(true)
                    && f.jobs.prepare_compute(
                        memory,
                        job.payload_bytes(),
                        if f.arena.is_some() { 0 } else { 3 },
                    )
            })
        {
            return self.issue_frame(memory, |f, q, m| f.run_stream(q, m, owner, job));
        }
        self.run_frame(memory, |f, q, m| f.run_stream(q, m, owner, job))
    }

    pub(crate) fn release_stream(&mut self, owner: u32, id: u32) -> Result<(), Error> {
        // Retire only the name. Subsequent slot reuse is ordered behind
        // earlier readers by the stream queue and the device barriers.
        self.frames
            .as_mut()
            .ok_or(Error::InvalidHandle)?
            .release_stream(owner, id)
    }

    /// The regular pump checked deadlines at entry. Storage and input
    /// work may have run since then. Reap any newly published frame
    /// responses once for the whole waiter sweep.
    pub(crate) fn late_frame_response(&mut self) -> bool {
        if self.failed
            || !self
                .frames
                .as_ref()
                .is_some_and(|f| f.jobs.schedule.pending())
        {
            return false;
        }
        let visible = self.queue.response_visible();
        #[cfg(feature = "virgl-profile")]
        {
            self.queue.profile.waiter_checks += 1;
            self.queue.profile.late_replies += u64::from(visible);
        }
        visible
    }

    /// A new request can arrive outside a waiter sweep. Pump then,
    /// including any separate renderer still occupying the queue.
    pub(crate) fn stream_transfer_ready(&mut self, submitted: bool) -> Result<bool, Error> {
        if self.failed || (!submitted && !self.service_present(false)) {
            return Err(Error::Lost);
        }
        let frames = self.frames.as_ref().ok_or(Error::InvalidHandle)?;
        let pending = frames.jobs.schedule.reading();
        #[cfg(feature = "virgl-profile")]
        {
            self.queue.profile.blocked_reads += u64::from(submitted && pending);
        }
        Ok(!pending)
    }

    pub(crate) fn read_stream(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        read: &mut StreamRead,
        expired: bool,
    ) -> Result<Option<&[u8]>, Error> {
        if self.failed {
            return Err(Error::Lost);
        }
        let frames = self.frames.as_ref().ok_or(Error::InvalidHandle)?;
        // The entire backing is loaned while a transfer is active.
        // Completed reads may return during later unrelated draws.
        if frames.jobs.schedule.reading() {
            return Ok(None);
        }
        // The desktop admits pending readers in order. A competing
        // read never forces a drain, even if its producer is delayed.
        // The separate triangle renderer still owns both chains.
        if !read.submitted && !self.renderer.as_ref().is_some_and(|r| r.idle()) {
            if !expired {
                return Ok(None);
            }
            self.frames_ready(memory)?;
        }
        let Some(range) = self.issue_frame(memory, |f, q, m| f.read_stream(q, m, owner, *read))?
        else {
            read.submitted = true;
            return Ok(None);
        };
        // The returned slice borrows the GPU through the copy to the
        // caller. No new transfer can reclaim the backing meanwhile.
        let arena = self.frames.as_ref().unwrap().arena.as_ref().unwrap();
        Ok(Some(&arena.as_ref()[range]))
    }

    pub(crate) fn stream_image(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        first: u32,
        size: [u32; 2],
        target: u32,
        origin: Option<[u32; 2]>,
        layout: u32,
    ) -> Result<(u32, ImageSchedule), Error> {
        let defer = !self.failed
            && self
                .frames
                .as_ref()
                .is_some_and(|f| f.jobs.can_defer(0) && (target != 0 || f.jobs.schedule.fits(4)));
        let scheduling = if defer {
            ImageSchedule::Deferred
        } else {
            let pending = self
                .frames
                .as_ref()
                .is_some_and(|f| f.jobs.schedule.pending());
            self.frames_ready(memory)?;
            if pending {
                ImageSchedule::Drained
            } else {
                ImageSchedule::Idle
            }
        };
        let slot = (target == 0).then_some(frame::Allocation::Texture(owner));
        self.allocate_frame(memory, slot, |f, q, m| {
            f.stream_image(q, m, owner, id, first, size, target, origin, layout)
        })
        .map(|texture| (texture, scheduling))
    }

    pub(crate) fn draw_stream(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        id: u32,
        first: u32,
        count: u32,
        header: usize,
        positions: Option<deados_kernel::graphics::virtio::virgl::frame::compute::stream::Source>,
    ) -> Result<(bool, u32), Error> {
        // The stream staging call reserved the queue for this operation.
        self.issue_frame(memory, |f, q, m| {
            f.draw_stream(q, m, owner, surface, id, first, count, header, positions)
        })
    }

    pub(crate) fn compute_words(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        tile: &deados_kernel::graphics::virtio::virgl::frame::compute::Tile<'_>,
        output: &mut [u32; 256],
    ) -> Result<u32, Error> {
        self.run_frame(memory, |frames, queue, memory| {
            frames.transform(queue, memory, owner, tile, output)
        })
    }

    pub(crate) fn prepare_stream_draw(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        payload_bytes: usize,
    ) -> Result<(), Error> {
        self.batch_ready(memory, payload_bytes, 0)
    }

    pub(crate) fn capture_stream(
        &self,
        fill: impl FnOnce(&mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.frames
            .as_ref()
            .ok_or(Error::InvalidHandle)?
            .capture_stream(fill)
    }

    /// Only start a packet on an idle transport or append to one owned
    /// by this scheduler. The renderer may independently own both chains.
    fn batch_ready(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        bytes: usize,
        controls: usize,
    ) -> Result<(), Error> {
        if !self.failed
            && self
                .frames
                .as_mut()
                .is_some_and(|f| f.jobs.prepare(memory, bytes, controls))
        {
            return Ok(());
        }
        self.frames_ready(memory)
    }

    fn allocate_frame<T>(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        slot: Option<frame::Allocation>,
        mut request: impl FnMut(
            &mut frame::Frames,
            &mut Queue,
            &mut PhysicalMemory<'_>,
        ) -> Result<T, frame::Fault>,
    ) -> Result<T, Error> {
        // A quota miss cannot be fixed by throwing away other caches.
        // On a byte shortage preserve part of the working set first.
        // Retry only after reclaiming storage.
        for divisor in [2, 1] {
            let result = self.issue_frame(memory, &mut request);
            let f = self.frames.as_ref().unwrap();
            if !matches!(result, Err(Error::NoMemory)) || f.reuse.bytes == 0 {
                return result;
            }
            if let Some(request) = slot {
                match f.admission(request) {
                    Admission::Blocked => return result,
                    Admission::Evict(i) => {
                        self.run_frame(memory, |f, q, m| f.evict(q, m, request, i))?;
                        continue;
                    }
                    Admission::Vacant(_) => {}
                }
            }
            let target = if divisor == 2 {
                (f.reuse.bytes / 2).min(f.cache_target(memory))
            } else {
                0
            };
            self.run_frame(memory, |f, q, m| f.trim(q, m, None, target))?;
        }
        self.issue_frame(memory, request)
    }

    pub(crate) fn frame_staging(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<&mut [u8], Error> {
        // CPU staging never aliases a packet loaned to the device.
        if self.failed || self.frames.is_none() {
            self.frames_ready(memory)?;
        }
        Ok(self.frames.as_mut().unwrap().staging())
    }

    pub(crate) fn frame_create_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        width: u32,
        height: u32,
        depth: deados_abi::graphics::frame::DepthFormat,
    ) -> Result<u32, Error> {
        if self.queue.formats_known() {
            self.batch_ready(memory, 0, 8)?;
        } else {
            self.frames_ready(memory)?;
        }
        self.allocate_frame(
            memory,
            Some(frame::Allocation::Surface(owner)),
            |f, q, m| f.create_surface(q, m, owner, width, height, depth),
        )
    }

    pub(crate) fn frame_release_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<(), Error> {
        if !self.failed
            && self
                .frames
                .as_mut()
                .is_some_and(|f| f.park_surface(owner, id, memory))
        {
            return Ok(());
        }
        self.run_frame(memory, |f, q, m| f.release_surface(q, m, owner, id))
    }

    pub(crate) fn report_frame(
        &self,
        owner: u32,
        now: u64,
        restores: u64,
        retries: u64,
        blocked: u64,
        protected_swaps: u64,
        pending_swaps: u64,
        free_pages: usize,
    ) {
        let Some(f) = self.frames.as_ref() else {
            return;
        };
        let jobs = &f.jobs;
        let reuse = &f.reuse;
        let streams = f.stream_usage();
        let (resident, peak_resident) = f.budget.usage();
        // A UART write per byte can dominate a short frame. Send each
        // counter once, in the order of PIPELINE_V2 in verify_compositor.py.
        // Changes to the field order require a new version.
        macro_rules! pipeline_v2 {
            ($($name:ident = $value:expr,)+) => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL pipeline pid={owner} v3 {}",
                    TraceFields(&[$(($value) as u64),+])
                );
            }
        }
        pipeline_v2! {
            ms = now,
            queued = jobs.blits,
            displayed = jobs.displayed,
            batches = jobs.schedule.batches,
            deferred = jobs.deferred_jobs,
            chains = jobs.schedule.peak,
            peak_words = jobs.peak_words,
            waits = jobs.waits,
            allocated = jobs.schedule.allocations,
            parked = reuse.parked,
            reused = reuse.hits,
            trimmed = reuse.evicted,
            cached = reuse.bytes,
            peak_cached = reuse.peak,
            uploads = f.uploads,
            restores = restores,
            retries = retries,
            blocked = blocked,
            resident = resident,
            peak_resident = peak_resident,
            peak_sealed = jobs.backlog.peak,
            desktop_transfers = self.desktop_transfers,
            desktop_overlaps = self.desktop_overlaps + jobs.scene_overlaps,
            desktop_waits = self.desktop_waits,
            desktop_async = self.desktop_async,
            async_reads = jobs.schedule.reads,
            earlier_reads = jobs.earlier_reads,
            paired = jobs.schedule.paired,
            vertex_pairs = jobs.schedule.vertex_pairs,
            paired_retired = jobs.schedule.paired_retired,
            reversed = jobs.schedule.reversed,
            shared_flushes = jobs.shared_flushes,
            saved_flushes = jobs.saved_flushes,
            scene_reads = jobs.schedule.scene_reads,
            scene_batches = jobs.schedule.scene_batches,
            flush_batches = jobs.schedule.flush_batches,
            flush_reads = jobs.schedule.flush_reads,
            idle_hints = jobs.idle_hints,
            writes = f.writes,
            clears = f.clears,
            after_display = jobs.after_display,
            protected_swaps = protected_swaps,
            pending_swaps = pending_swaps,
            auxiliary = f.auxiliary_bytes(),
            free_pages = free_pages,
            peak_streams = streams.peak_slots,
            peak_stream_bytes = streams.peak_bytes,
            stream_hits = streams.hits,
            stream_zeroed = streams.cleared_bytes,
            stream_denied = streams.denied,
            dispatches = streams.dispatches,
            grouped = streams.grouped,
        }
    }

    pub(crate) fn frame_reads(&self) -> u64 {
        self.frames.as_ref().map_or(0, |f| f.reads)
    }

    pub(crate) fn frame_copy_color(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        source: u32,
        rect: [u32; 4],
        destination: Option<[u32; 3]>,
    ) -> Result<u32, Error> {
        // The source is already live, so format negotiation and frame
        // encoder setup have completed. A new snapshot needs two controls.
        self.batch_ready(memory, 0, if destination.is_some() { 0 } else { 2 })?;
        let slot = destination
            .is_none()
            .then_some(frame::Allocation::Texture(owner));
        let id = self.allocate_frame(memory, slot, |f, q, _| {
            f.copy_color(q, owner, source, rect, destination)
        })?;
        if destination.is_none() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL snapshot pid={owner} surface={source} texture={id} size={}x{} reads={}",
                rect[2],
                rect[3],
                self.frame_reads()
            );
        }
        Ok(id)
    }

    pub(crate) fn frame_create_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        size: [u32; 3],
        format: deados_abi::graphics::frame::TextureFormat,
    ) -> Result<u32, Error> {
        let [w, h, levels] = size;
        if self.queue.formats_known()
            || (format == deados_abi::graphics::frame::TextureFormat::Rgba8 && levels == 1)
        {
            self.batch_ready(memory, 0, 4)?;
        } else {
            self.frames_ready(memory)?;
        }
        self.allocate_frame(
            memory,
            Some(frame::Allocation::Texture(owner)),
            |f, q, m| f.create_texture(q, m, owner, w, h, levels, format),
        )
    }

    /// Words per row, height and staged rows per chunk of one level.
    pub(crate) fn frame_texture_level(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Result<(u32, u32, u32), Error> {
        if self.failed || self.frames.is_none() {
            self.frames_ready(memory)?;
        }
        self.issue_frame(memory, |f, _, _| f.texture_level(owner, id, level))
    }

    pub(crate) fn frame_upload_rows(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
        rows: [u32; 2],
    ) -> Result<(), Error> {
        let [y, n] = rows;
        let (stride, _, _) = self.frame_texture_level(memory, owner, id, level)?;
        self.batch_ready(memory, stride as usize * n as usize * 4, 0)?;
        self.issue_frame(memory, |f, q, _| f.upload_rows(q, owner, id, level, y, n))
    }

    pub(crate) fn frame_release_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<(), Error> {
        if !self.failed
            && self
                .frames
                .as_mut()
                .is_some_and(|f| f.park_texture(owner, id, memory))
        {
            return Ok(());
        }
        self.run_frame(memory, |f, q, _| f.release_texture(q, owner, id))
    }

    pub(crate) fn frame_submit(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        count: usize,
    ) -> Result<(), Error> {
        self.batch_ready(memory, 0, 0)?;
        self.issue_frame(memory, |f, q, m| f.submit(q, m, owner, surface, count))
    }

    /// The plane's private backing, without device access.
    pub(crate) fn frame_plane(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Result<&mut [u8], Error> {
        self.frames_ready(memory)?;
        match self
            .frames
            .as_mut()
            .unwrap()
            .write_target(owner, surface, plane)
        {
            Ok(bytes) => Ok(bytes),
            Err(frame::Fault::Request(error)) => Err(error),
            Err(frame::Fault::Device(_)) => Err(Error::Lost),
        }
    }

    /// Transfer between the device and the plane's private backing.
    pub(crate) fn frame_transfer(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
        to_device: bool,
    ) -> Result<(), Error> {
        self.run_frame(memory, |f, q, _| {
            if to_device {
                f.commit_write(q, owner, surface, plane)
            } else {
                f.read(q, owner, surface, plane)
            }
        })
    }

    pub(crate) fn retire_frames(&mut self, memory: &mut PhysicalMemory<'_>, owner: u32) {
        let Some(frames) = self.frames.as_mut() else {
            return;
        };
        if !frames.retire_names(owner) && !self.failed {
            return;
        }
        let before = frames.reuse.evicted;
        let result = if self.service_present(true) {
            self.frames
                .as_mut()
                .unwrap()
                .retire(&mut self.queue, memory, owner)
        } else {
            Err(frame::Fault::Device("offline"))
        };
        let count = match result {
            Ok(count) => count,
            Err(error) => {
                self.failed = true;
                // All owners lose the device together. A failed reset
                // does not revoke DMA, so keep every loan until a later
                // reset succeeds, including orphaned surface backings.
                let reset = self.queue.reset();
                if reset {
                    self.drop_frames(memory);
                }
                let reason = match error {
                    frame::Fault::Device(reason) => reason,
                    frame::Fault::Request(_) => "frame ownership",
                };
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL frame retire failed: {reason}, reset={reset}"
                );
                return;
            }
        };
        let reuse = &self.frames.as_ref().unwrap().reuse;
        let reclaimed = reuse.evicted - before;
        if reclaimed != 0 {
            #[cfg(feature = "virgl-profile")]
            {
                self.queue.report_streams(owner);
                // Arena totals cover all clients through reclamation, including
                // reservations released after an unsuccessful packet encode.
                let a = self.frames.as_ref().unwrap().stream_usage();
                let _ = writeln!(
                    Serial::emergency(),
                    concat!(
                        "deados: VirGL arena pid={} reservations={} hits={} growths={} reclaims={}",
                        " revoked_bytes={} denied={} exhausted={} fragmented={}",
                        " peak_bytes={} peak_padding={} live_slots={} live_bytes={}!"
                    ),
                    owner,
                    a.reservations,
                    a.hits,
                    a.growths,
                    a.reclaims,
                    a.revoked_bytes,
                    a.denied,
                    a.exhausted,
                    a.fragmented,
                    a.peak_bytes,
                    a.peak_padding,
                    a.live_slots,
                    a.live_bytes
                );
            }
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL pool exit pid={owner} reclaimed={reclaimed} cached={} resident={}",
                reuse.bytes,
                self.frames.as_ref().unwrap().budget.usage().0
            );
        }
        if count != 0 {
            let f = self.frames.as_ref().unwrap();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL frame exit pid={owner} released={count} submits={} packets={} reads={} uploads={}",
                f.submits,
                f.packets,
                f.reads,
                f.uploads
            );
        }
    }

    fn send(&mut self, command: Command) -> Result<(), &'static str> {
        self.queue.send(command, self.full.width, self.full.height)
    }

    /// Capture disjoint damage before lending the screen backing to
    /// chain one. The compositor owns a single scene until its fence.
    pub(crate) fn begin_scene(&mut self) {
        self.collecting = self.bound
            && self.damage.is_none()
            && self.service_present(false)
            && self.renderer.as_ref().is_some_and(|r| r.idle())
            && self.frames.as_ref().is_some_and(|f| f.jobs.can_publish());
        if self.collecting {
            self.overflow = false;
            self.scene = Transfers::default();
        }
    }

    /// Observe the result of the common completion pass. A lost
    /// publication must invalidate the captured desktop.
    pub(crate) fn scene_pending(&self) -> Result<bool, Error> {
        if self.failed {
            Err(Error::Lost)
        } else {
            Ok(self.publishing())
        }
    }

    fn publishing(&self) -> bool {
        self.frames
            .as_ref()
            .is_some_and(|f| f.jobs.desktop.is_some())
    }

    pub(crate) fn end_scene(&mut self, captured: bool) -> Result<bool, ()> {
        let collected = core::mem::take(&mut self.collecting);
        if !captured || self.failed || (collected && self.overflow) {
            return Err(());
        }
        if !collected {
            return Ok(false);
        }
        let n = self.scene.rectangles() as u64;
        if n == 0 {
            return Ok(false);
        }
        let jobs = &mut self.frames.as_mut().unwrap().jobs;
        jobs.desktop = Some((self.full, core::mem::take(&mut self.scene)));
        let result = jobs.start_scene(&mut self.queue);
        if let Err(reason) = result {
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirtIO-GPU scene failed: {reason}, reset={reset}"
            );
            return Err(());
        }
        self.desktop_transfers += n;
        self.desktop_async += n;
        Ok(true)
    }

    pub(super) fn damage(&mut self, region: Option<Region>) {
        // Scanout writes announce their span before changing the backing.
        if self.publishing() {
            self.service_present(true);
        }
        let r = region.unwrap_or(self.full);
        self.damage = Some(self.damage.map_or(r, |prev| prev.include(r)));
    }

    fn independent_transfer(&self) -> bool {
        self.bound
            && self
                .frames
                .as_ref()
                .is_some_and(|f| !f.jobs.presenting() && f.jobs.schedule.independent_transfer())
    }

    /// The active packet can only access offscreen resources. Chain one
    /// reads the desktop backing. Keep that backing private until its
    /// transfer fence and require the flush response before reporting
    /// visibility. Neither operation waits for a later 3D packet.
    fn desktop_command(&mut self, command: Command) -> Result<(), &'static str> {
        let parallel = self.independent_transfer();
        let slot = usize::from(parallel);
        if parallel {
            self.frames.as_mut().unwrap().jobs.schedule.peak = 2;
            self.desktop_overlaps += 1;
        }
        self.queue
            .submit_desktop(parallel, command, self.full.width, self.full.height)?;
        let mut retired = false;
        loop {
            let chain = match self.queue.poll()? {
                Some(i) => i,
                None => {
                    self.desktop_waits += 1;
                    self.queue.finish()?
                }
            };
            if chain == slot {
                break;
            }
            if chain != 0 || !parallel || retired {
                return Err("unexpected desktop transfer chain");
            }
            // enqueue_words needs an idle ring. Delay advancing the
            // packet queue until the independent response has arrived.
            retired = true;
        }
        if retired {
            self.frames.as_mut().unwrap().advance_stream(
                &mut self.queue,
                0,
                self.renderer.as_mut(),
            )?;
        }
        Ok(())
    }

    fn present(&mut self, r: Region) -> Result<(), &'static str> {
        self.desktop_transfers += 1;
        self.desktop_command(Command::Transfer(r))?;
        if !self.bound {
            self.send(Command::Bind)?;
        }
        self.desktop_command(Command::Flush(r))?;
        if !self.bound || (!self.partial && r != self.full) {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirtIO-GPU fenced {} {}x{} at {},{}",
                if self.bound { "damage" } else { "scanout" },
                r.width,
                r.height,
                r.x,
                r.y
            );
            self.partial |= r != self.full;
        }
        self.bound = true;
        Ok(())
    }

    pub(super) fn online(&self) -> bool {
        !self.failed
    }

    pub(super) fn flush(&mut self) {
        if self.failed {
            return;
        }
        if let Some(region) = self.damage.take() {
            if self.collecting {
                self.overflow |= !self.scene.push(region);
                return;
            }
            if !self.independent_transfer() && !self.service_present(true) {
                return;
            }
            let region = if self.bound { region } else { self.full };
            if let Err(reason) = self.present(region) {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirtIO-GPU offline: {reason}, reset={reset}"
                );
            }
        }
    }

    fn release(self, memory: &mut PhysicalMemory<'_>) {
        if let Some(renderer) = self.renderer {
            renderer.release(memory);
        }
        if let Some(frames) = self.frames {
            frames.release(memory);
        }
        let mut resources = self.resources;
        let before = memory.statistics().free_pages;
        self.queue.release(memory);
        resources.terminate(memory, OWNER);
        resources
            .retire(memory, OWNER, self.ticket)
            .expect("exclusive scanout");
        let bytes = self.full.width as usize * self.full.height as usize * 4;
        assert_eq!(
            memory.statistics().free_pages - before,
            bytes.div_ceil(4096) + 1,
            "VirtIO-GPU queue and backing"
        );
    }

    pub(super) fn stop(mut self, memory: &mut PhysicalMemory<'_>) -> bool {
        let detached = self.service_present(true)
            && self
                .renderer
                .as_mut()
                .is_none_or(|renderer| renderer.stop(&mut self.queue).is_ok())
            && (!self.bound || self.send(Command::Disable).is_ok())
            && self.send(Command::Detach).is_ok()
            && self.send(Command::Unref).is_ok();
        if !self.queue.reset() {
            return false;
        }
        self.release(memory);
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirtIO-GPU detached={detached} reset, backing released"
        );
        true
    }
}
