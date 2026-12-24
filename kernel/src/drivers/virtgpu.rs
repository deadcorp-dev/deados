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
        memory::gpu::{Kind, ResourceSet},
        present::CursorMask,
        virtio::{
            BAR_BYTES, Command, Region, Registers,
            frames::Frame,
            virgl::{Readback, Texture},
        },
    },
    memory::PhysicalMemory,
};
use queue::Queue;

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
            frames: None,
        };
        let result = gpu.queue.start(true).and_then(|virgl| {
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
                    .and_then(|()| setup_screen(&mut gpu))
                    .and_then(|()| {
                        gpu.renderer
                            .as_mut()
                            .unwrap()
                            .link_screen(&mut gpu.queue, gpu.full)
                    });
                if let Err(reason) = check {
                    let _ = writeln!(Serial::emergency(), "deados: VirGL skipped: {reason}");
                    gpu.queue.start(false)?;
                    if let Some(renderer) = gpu.renderer.take() {
                        renderer.release(memory);
                    }
                } else {
                    return Ok(());
                }
            }
            setup_screen(&mut gpu)
        });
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
    frames: Option<frame::Frames>,
}

impl Gpu {
    #[cfg(feature = "virgl-profile")]
    pub(crate) fn cadence(&mut self) -> &mut deados_kernel::graphics::virtio::cadence::Cadence {
        &mut self.queue.profile.cadence
    }

    pub(crate) fn record(&mut self, stage: profile::Stage, start: profile::Start) {
        self.queue.profile.record(stage, start);
    }

    /// Drain both slots before changing resident resources or touching
    /// the scanout from the CPU. CPU staging uses separate storage.
    pub(crate) fn service_present(&mut self, drain: bool) -> bool {
        if self.failed {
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
        true
    }

    pub(crate) fn supports_triangles(&self) -> bool {
        !self.failed && self.renderer.is_some()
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

    pub(crate) fn release_geometry(&mut self, owner: u32, id: Option<u32>) -> usize {
        if !self.service_present(true) {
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
        if !self.service_present(true) {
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
    ) -> Result<(), Error> {
        let slot = self
            .frames
            .as_ref()
            .ok_or(Error::InvalidHandle)?
            .present_slot(owner, surface, (dst.width, dst.height))?;
        if !self.direct_ready() || !self.service_present(true) {
            return Err(Error::Lost);
        }
        let renderer = self.renderer.as_mut().ok_or(Error::Unsupported)?;
        // An unavailable snapshot is a recoverable fallback. Once a command
        // reaches the device, a failed fence requires reset before reuse.
        let snapshot = renderer.reserve_snapshot(memory, dst, self.full)?;
        if let Err(reason) =
            renderer.publish_frame(&mut self.queue, slot, dst, self.full, mask, snapshot)
        {
            renderer.target.invalidate();
            self.failed = true;
            let reset = self.queue.reset();
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL frame present failed: {reason}, reset={reset}"
            );
            return Err(Error::Lost);
        }
        Ok(())
    }

    pub(crate) fn present_client(
        &mut self,
        count: usize,
        dst: Region,
        mask: Option<CursorMask>,
    ) -> bool {
        if !self.direct_ready() {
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
        if !self.direct_ready() {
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

    fn frames_ready(&mut self, memory: &mut PhysicalMemory<'_>) -> Result<(), Error> {
        if !self.supports_triangles() || !self.service_present(true) {
            return Err(Error::Unsupported);
        }
        if self.frames.is_none() {
            self.frames = Some(frame::Frames::allocate(memory).ok_or(Error::NoMemory)?);
        }
        Ok(())
    }

    /// A device fault resets the device. Every frame handle then fails.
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
        self.run_frame(memory, |frames, queue, _| frames.compute_ready(queue))
    }

    pub(crate) fn compute_words(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        tile: &deados_kernel::graphics::virtio::virgl::frame::compute::Tile<'_>,
        output: &mut [u32; 256],
    ) -> Result<u32, Error> {
        self.run_frame(memory, |frames, queue, memory| {
            frames.transform(queue, memory, tile, output)
        })
    }

    pub(crate) fn frame_staging(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<&mut [u8], Error> {
        self.frames_ready(memory)?;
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
        self.run_frame(memory, |f, q, m| {
            f.create_surface(q, m, owner, width, height, depth)
        })
    }

    pub(crate) fn frame_release_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<(), Error> {
        self.run_frame(memory, |f, q, m| f.release_surface(Some(q), m, owner, id))
    }

    pub(crate) fn frame_copy_color(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        source: u32,
        rect: [u32; 4],
        destination: Option<[u32; 3]>,
    ) -> Result<u32, Error> {
        self.run_frame(memory, |f, q, _| {
            f.copy_color(q, owner, source, rect, destination)
        })
    }

    pub(crate) fn frame_create_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        size: [u32; 3],
        format: deados_abi::graphics::frame::TextureFormat,
    ) -> Result<u32, Error> {
        let [w, h, levels] = size;
        self.run_frame(memory, |f, q, _| {
            f.create_texture(q, owner, w, h, levels, format)
        })
    }

    /// Words per row, height and staged rows per chunk of one level.
    pub(crate) fn frame_texture_level(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Result<(u32, u32, u32), Error> {
        self.run_frame(memory, |f, _, _| f.texture_level(owner, id, level))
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
        self.run_frame(memory, |f, q, _| f.upload_rows(q, owner, id, level, y, n))
    }

    pub(crate) fn frame_release_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<(), Error> {
        self.run_frame(memory, |f, q, _| f.release_texture(Some(q), owner, id))
    }

    pub(crate) fn frame_submit(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        count: usize,
    ) -> Result<(), Error> {
        self.run_frame(memory, |f, q, _| f.submit(q, owner, surface, count))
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
        if self.frames.is_none() {
            return;
        }
        let live = self.service_present(true);
        let frames = self.frames.as_mut().unwrap();
        let result = frames.retire(live.then_some(&mut self.queue), memory, owner);
        let count = match result {
            Ok(count) => count,
            Err(reason) => {
                self.failed = true;
                let reset = self.queue.reset();
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL frame retire failed: {reason}, reset={reset}"
                );
                let frames = self.frames.as_mut().unwrap();
                let _ = frames.retire(None, memory, owner);
                frames.sweep(memory);
                return;
            }
        };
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

    pub(super) fn damage(&mut self, region: Option<Region>) {
        let r = region.unwrap_or(self.full);
        self.damage = Some(self.damage.map_or(r, |prev| prev.include(r)));
    }

    fn present(&mut self, r: Region) -> Result<(), &'static str> {
        self.send(Command::Transfer(r))?;
        if !self.bound {
            self.send(Command::Bind)?;
        }
        self.send(Command::Flush(r))?;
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
            if !self.service_present(true) {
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
