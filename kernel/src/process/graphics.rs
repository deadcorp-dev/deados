//! The BSP owns the engine, allocator and desktop for the duration of a
//! dispatch. No user pointer or mutable window reference escapes capture.
use super::{Display, PhysicalMemory, Serial, Session, World};
use crate::drivers::hal::Pages;
use crate::drivers::virtgpu::profile::{Stage, Start};
use core::fmt::Write;
use deados_abi::graphics as op;
use deados_kernel::graphics::{
    device::{Error, Graphics, Result},
    memory::{Pool, gpu},
    render::{Blit, RasterOp},
    scheduler::{Command, Presenter},
    surface::{Format, Layout, Rect},
    virtio::{Region, TraceFields},
};

pub(super) type Engine = Graphics<Pages>;
pub(super) type Resources = gpu::Resources<Pages>;

/// One retained-frame device (deados_abi::graphics::frame). Client bytes
/// pass through the device's private staging or a plane's linear copy.
trait FrameDevice {
    fn copy_color(
        &mut self,
        _memory: &mut PhysicalMemory<'_>,
        _owner: u32,
        _source: u32,
        _rect: [u32; 4],
        _destination: Option<[u32; 3]>,
    ) -> Result<u32> {
        Err(Error::Unsupported)
    }
    fn create_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        w: u32,
        h: u32,
        depth: op::frame::DepthFormat,
    ) -> Result<u32>;
    fn release_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()>;
    fn create_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        size: [u32; 3],
        format: op::frame::TextureFormat,
    ) -> Result<u32>;
    /// Words per row, height and staged rows per chunk of one level.
    fn texture_level(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Result<(u32, u32, u32)>;
    fn staging(&mut self, memory: &mut PhysicalMemory<'_>) -> Result<&mut [u8]>;
    fn upload_rows(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
        rows: [u32; 2],
    ) -> Result<()>;
    fn release_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()>;
    fn submit(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        count: usize,
    ) -> Result<()>;
    fn plane(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Result<&mut [u8]>;
    fn transfer(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
        to_device: bool,
    ) -> Result<()>;
}

impl FrameDevice for crate::drivers::virtgpu::Gpu {
    fn create_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        w: u32,
        h: u32,
        depth: op::frame::DepthFormat,
    ) -> Result<u32> {
        self.frame_create_surface(memory, owner, w, h, depth)
    }
    fn release_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()> {
        self.frame_release_surface(memory, owner, id)
    }
    fn copy_color(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        source: u32,
        rect: [u32; 4],
        destination: Option<[u32; 3]>,
    ) -> Result<u32> {
        self.frame_copy_color(memory, owner, source, rect, destination)
    }
    fn create_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        size: [u32; 3],
        format: op::frame::TextureFormat,
    ) -> Result<u32> {
        self.frame_create_texture(memory, owner, size, format)
    }
    fn texture_level(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Result<(u32, u32, u32)> {
        self.frame_texture_level(memory, owner, id, level)
    }
    fn staging(&mut self, memory: &mut PhysicalMemory<'_>) -> Result<&mut [u8]> {
        self.frame_staging(memory)
    }
    fn upload_rows(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
        rows: [u32; 2],
    ) -> Result<()> {
        self.frame_upload_rows(memory, owner, id, level, rows)
    }
    fn release_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()> {
        self.frame_release_texture(memory, owner, id)
    }
    fn submit(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        count: usize,
    ) -> Result<()> {
        self.frame_submit(memory, owner, surface, count)
    }
    fn plane(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Result<&mut [u8]> {
        self.frame_plane(memory, owner, surface, plane)
    }
    fn transfer(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
        to_device: bool,
    ) -> Result<()> {
        self.frame_transfer(memory, owner, surface, plane, to_device)
    }
}

impl FrameDevice for crate::drivers::intel_bcs::Frames {
    fn create_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        w: u32,
        h: u32,
        depth: op::frame::DepthFormat,
    ) -> Result<u32> {
        if depth != op::frame::DepthFormat::Float32 {
            return Err(Error::Unsupported);
        }
        Self::create_surface(self, memory, owner, w, h)
    }
    fn release_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()> {
        Self::release_surface(self, memory, owner, id)
    }
    fn create_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        size: [u32; 3],
        format: op::frame::TextureFormat,
    ) -> Result<u32> {
        if format != op::frame::TextureFormat::Rgba8 {
            return Err(Error::Unsupported);
        }
        Self::create_texture(self, memory, owner, size)
    }
    fn texture_level(
        &mut self,
        _: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Result<(u32, u32, u32)> {
        Self::texture_level(self, owner, id, level)
    }
    fn staging(&mut self, _: &mut PhysicalMemory<'_>) -> Result<&mut [u8]> {
        Ok(Self::staging(self))
    }
    fn upload_rows(
        &mut self,
        _: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
        level: u32,
        rows: [u32; 2],
    ) -> Result<()> {
        Self::upload_rows(self, owner, id, level, rows)
    }
    fn release_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()> {
        Self::release_texture(self, memory, owner, id)
    }
    fn submit(
        &mut self,
        _: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        count: usize,
    ) -> Result<()> {
        Self::submit(self, owner, surface, count)
    }
    fn plane(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Result<&mut [u8]> {
        Self::plane(self, memory, owner, surface, plane)
    }
    fn transfer(
        &mut self,
        _: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
        to_device: bool,
    ) -> Result<()> {
        Self::transfer(self, owner, surface, plane, to_device)
    }
}

/// Checkpoint only. Exercise the real frame allocator without giving the
/// device a table, a user pointer or any of the test pages.
pub(crate) fn check_gpu_memory(memory: &mut PhysicalMemory<'_>) -> Result<()> {
    let before = memory.statistics().free_pages;
    let mut resources = Resources::new(16 * 4096, 4 * 4096);
    let mut pending = None;
    let result = (|| {
        let texture = resources.create(
            memory,
            1,
            gpu::Kind::Texture {
                width: 16,
                height: 16,
                levels: 5,
            },
        )?;
        let indices = resources.create(memory, 1, gpu::Kind::Index16 { count: 3 })?;
        resources.upload(1, texture, 1360, &[1, 2, 3, 4])?;
        let ticket = resources.pin(1, &[texture, indices])?;
        pending = Some(ticket);
        let (_, address, data) = resources.view(1, texture, ticket)?;
        let mut directory = [0; 1024];
        let mut tables: Pages = Pool::reserve(memory, 1).ok_or(Error::NoMemory)?;
        let staged = resources.stage_tables(1, ticket, &mut tables, &mut directory);
        let entries = tables.as_ref();
        let valid = directory[(address >> 22) as usize] & 1 != 0
            && entries[0] & 1 != 0
            && entries[4..8] == [0; 4]
            && entries[8] & 1 != 0
            && entries[..4] != entries[8..12];
        Pool::release(memory, tables);
        if staged? != 1
            || !valid
            || data[1360..] != [1, 2, 3, 4]
            || resources.view(2, texture, ticket).is_ok()
        {
            return Err(Error::Lost);
        }
        resources.destroy(memory, 1, texture)?;
        if memory.statistics().free_pages + 2 != before
            || resources.view(1, texture, ticket).is_ok()
        {
            return Err(Error::Lost);
        }
        Ok(())
    })();
    resources.terminate(memory, 1);
    if let Some(ticket) = pending {
        resources.retire(memory, 1, ticket)?;
    }
    if before != memory.statistics().free_pages {
        return Err(Error::Lost);
    }
    result
}

struct Desktop<'a> {
    gui: &'a mut Session<'static>,
    display: &'a mut Display,
    changed: bool,
}

impl Presenter for Desktop<'_> {
    fn present(
        &mut self,
        owner: u32,
        window: u32,
        bytes: &[u8],
        layout: Layout,
        blit: Blit,
    ) -> Result<()> {
        if !self.display.online() {
            return Err(Error::Lost);
        }
        self.gui
            .present_client(owner, window, bytes, layout, blit)?;
        self.changed = true;
        Ok(())
    }
}

pub(super) fn status(error: Error) -> u32 {
    match error {
        Error::InvalidHandle | Error::InvalidParameter => 0xc000000d,
        Error::NoMemory => 0xc0000017,
        Error::Busy => 0x80000011,
        Error::Retry => 0xc000022d,
        Error::Timeout => 0xc00000b5,
        Error::Lost => 0xc00002b6,
        Error::Unsupported => 0xc00000bb,
        Error::Access => 0xc0000022,
    }
}

fn rect(words: &[u32]) -> Rect {
    Rect {
        left: words[0] as i32,
        top: words[1] as i32,
        right: words[2] as i32,
        bottom: words[3] as i32,
    }
}

fn pair(lo: u32, hi: u32) -> u64 {
    u64::from(lo) | (u64::from(hi) << 32)
}

impl World {
    pub(super) fn service_graphics(&mut self) {
        let mut desktop = Desktop {
            gui: &mut self.gui,
            display: &mut self.display,
            changed: false,
        };
        self.graphics
            .service(&mut self.memory, &mut desktop, self.clock.milliseconds(), 8);
        if desktop.changed {
            self.present_desktop();
        }
    }

    pub(super) fn retire_graphics(&mut self, slot: usize) {
        let owner = self.pids[slot];
        self.display.retire_render_state(owner);
        if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.retire_target(owner);
            gpu.release_geometry(owner, None);
            gpu.release_image(owner, None);
            gpu.retire_frames(&mut self.memory, owner);
        }
        if let Some(frames) = self.display.intel_frames.as_mut() {
            frames.retire(&mut self.memory, owner);
        }
        self.gpu.terminate(&mut self.memory, owner);
        let count = self.graphics.handle_count(owner);
        if count == 0 {
            return;
        }
        self.graphics.terminate(&mut self.memory, owner);
        let usage = self.graphics.usage();
        let _ = writeln!(
            Serial::emergency(),
            "deados: graphics exit pid={owner} retired={count} remaining={} resident={} pins={}",
            self.graphics.handle_count(owner),
            usage.resident,
            usage.pins
        );
    }

    pub(super) fn poll_graphics_fence(&self, ticket: u64, deadline: Option<u64>) -> Option<u64> {
        match self
            .display
            .gpu
            .as_ref()
            .ok_or(Error::Lost)
            .and_then(|gpu| gpu.stream_completed(ticket))
        {
            Ok(false) if deadline.is_some_and(|end| self.clock.performance_count() >= end) => {
                Some(0)
            }
            Ok(false) => None,
            Ok(true) => Some(if deadline.is_some() { 2 } else { 1 }),
            Err(error) => Some(u64::from(status(error)) << 32),
        }
    }

    fn wait_graphics_fence(&mut self, ticket: u64, deadline: Option<u64>) {
        let tid = self.scheduler.current().unwrap();
        self.scheduler.current_context_mut().unwrap().pending =
            Some(super::Pending::GraphicsFence { ticket, deadline });
        self.scheduler.wait_current(u64::from(tid.raw())).unwrap();
    }

    fn graphics_fence(&mut self, words: &[u32]) -> Result<Option<u32>> {
        if let &[op::STREAM_POLL, token, lo, hi] = words {
            let ticket = u64::from(token);
            let timeout = pair(lo, hi);
            let ticks =
                (u128::from(timeout) * u128::from(self.clock.frequency())).div_ceil(1_000_000_000);
            let end = self
                .clock
                .performance_count()
                .saturating_add(u64::try_from(ticks).unwrap_or(u64::MAX));
            let gpu = self.display.gpu.as_mut().ok_or(Error::Lost)?;
            if token == 0 || !gpu.valid_fence(ticket) {
                return Err(Error::InvalidHandle);
            }
            if !gpu.service_present(false) {
                return Err(Error::Lost);
            }
            if gpu.stream_completed(ticket)? {
                return Ok(Some(1));
            }
            if timeout == 0 || self.clock.performance_count() >= end {
                return Ok(Some(0));
            }
            self.wait_graphics_fence(ticket, Some(end));
            return Ok(None);
        }
        let capture = words == [op::STREAM_FENCE];
        if !capture && words != [op::STREAM_WAIT] {
            return Err(Error::InvalidParameter);
        }
        let pending = if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.stream_fence()?
        } else if let Some(frames) = self.display.intel_frames.as_mut() {
            frames.finish()?;
            None
        } else {
            return Err(Error::Unsupported);
        };
        let Some(ticket) = pending else {
            return Ok(Some(u32::from(!capture)));
        };
        if capture {
            // Reserve zero for completed work. Never wrap a live ticket.
            return Ok(Some(u32::try_from(ticket).map_err(|_| Error::Unsupported)?));
        }
        self.wait_graphics_fence(ticket, None);
        Ok(None)
    }

    pub(super) fn poll_stream_read(
        &mut self,
        slot: usize,
        address: u64,
        read: &mut crate::drivers::virtgpu::StreamRead,
        deadline: u64,
    ) -> Option<u64> {
        let start = Start::now();
        let owner = self.pids[slot];
        let expired = !read.submitted && self.clock.milliseconds() >= deadline;
        let result: Result<Option<u32>> = (|| {
            if !self
                .display
                .gpu
                .as_mut()
                .ok_or(Error::Unsupported)?
                .stream_transfer_ready(read.submitted)?
            {
                return Ok(None);
            }
            if read.submitted {
                // Validate again after DMA completion. Mappings can change
                // while the calling thread sleeps. No pointer is retained.
                self.prepare_user_write(slot, address, (read.count * 4).into())
                    .map_err(|_| Error::Access)?;
            }
            let gpu = self.display.gpu.as_mut().ok_or(Error::Unsupported)?;
            let Some(data) = gpu.read_stream(&mut self.memory, owner, read, expired)? else {
                return Ok(None);
            };
            let space = self.runtimes[slot]
                .as_ref()
                .unwrap()
                .space
                .as_ref()
                .unwrap();
            crate::arch::physical::write_user(space, address, data).map_err(|_| Error::Access)?;
            // The hot stream records use @vg3 plus the operation initial.
            // Keep field order in sync with verify_compositor.py.
            let (id, count) = (read.id, read.count);
            if let Some(i) = read.first {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: VirGL stream read pid={owner} id={id} words={count} first={i}"
                );
            } else {
                let _ = writeln!(
                    Serial::emergency(),
                    "@vg3r{}",
                    TraceFields(&[owner.into(), id.into(), count.into()])
                );
            }
            Ok(Some(count))
        })();
        if let Some(gpu) = self.display.gpu.as_mut() {
            gpu.record(Stage::StreamPoll, start);
        }
        match result {
            Ok(value) => value.map(u64::from),
            Err(error) => Some(u64::from(status(error)) << 32),
        }
    }

    pub(crate) fn graphics_call(
        &mut self,
        slot: usize,
        code: u64,
        address: u64,
        size: u64,
    ) -> Option<u64> {
        let mut raw = [0; op::MAX_WORDS * 4];
        if size > raw.len() as u64 || size % 4 != 0 {
            return Some(0xc000000d_00000000);
        }
        let input = &mut raw[..size as usize];
        if size != 0 && self.capture_user(slot, address, input).is_err() {
            return Some(0xc0000005_00000000);
        }
        let mut words = [0; op::MAX_WORDS];
        for (dst, bytes) in words.iter_mut().zip(input.chunks_exact(4)) {
            *dst = u32::from_le_bytes(bytes.try_into().unwrap());
        }
        let words = &words[..input.len() / 4];
        if code == op::WORD_STREAM
            && matches!(
                words.first().copied(),
                Some(op::STREAM_WAIT | op::STREAM_FENCE | op::STREAM_POLL)
            )
        {
            return match self.graphics_fence(words) {
                Ok(value) => value.map(u64::from),
                Err(error) => Some(u64::from(status(error)) << 32),
            };
        }
        if code == op::WORD_STREAM
            && let [
                op::STREAM_READ,
                id,
                count @ 1..=op::STREAM_WORDS,
                lo,
                hi,
                suffix @ ..,
            ] = words
            && suffix.len() <= 1
        {
            let address = pair(*lo, *hi);
            if self
                .prepare_user_write(slot, address, (*count * 4).into())
                .is_err()
            {
                return Some(u64::from(status(Error::Access)) << 32);
            }
            let mut read = crate::drivers::virtgpu::StreamRead {
                id: *id,
                count: *count,
                first: suffix.first().copied(),
                submitted: false,
            };
            let deadline = self.clock.milliseconds().saturating_add(32);
            if !self.has_stream_reader()
                && let Some(result) = self.poll_stream_read(slot, address, &mut read, deadline)
            {
                return Some(result);
            }
            let tid = self.scheduler.current().unwrap();
            self.scheduler.current_context_mut().unwrap().pending =
                Some(super::Pending::StreamRead {
                    address,
                    read,
                    deadline,
                });
            self.scheduler.wait_current(u64::from(tid.raw())).unwrap();
            return None;
        }
        if matches!(code, op::frame::PRESENT | op::PRESENT_TARGET) {
            let present = if code == op::PRESENT_TARGET {
                self.present_target(slot, words)
            } else {
                self.present_frame(slot, words)
            };
            return match present {
                Ok(result) => result.map(u64::from),
                Err(error) => Some(u64::from(status(error)) << 32),
            };
        }
        let result = match code {
            op::CREATE_IMAGE | op::RELEASE_IMAGE => self.image_buffer(slot, code, words),
            op::CREATE_GEOMETRY | op::RELEASE_GEOMETRY => self.geometry_buffer(slot, code, words),
            op::PRESENT_TRIANGLES | op::PRESENT_GEOMETRY => {
                self.stage_scanout(slot, words, code == op::PRESENT_GEOMETRY)
            }
            op::STAGE_TRIANGLES => self.stage_triangles(slot, words, None),
            op::DISCARD_TRIANGLES => match words {
                [ticket] => self
                    .display
                    .gpu
                    .as_mut()
                    .is_some_and(|gpu| gpu.discard_target(self.pids[slot], *ticket))
                    .then_some(0)
                    .ok_or(Error::InvalidHandle),
                _ => Err(Error::InvalidParameter),
            },
            op::DRAW_TRIANGLES | op::DRAW_GEOMETRY | op::READ_TRIANGLES => {
                self.draw_triangles(slot, words, code)
            }
            op::RENDER_TILE => self.render_tile(slot, words),
            op::COMPUTE_WORDS => self.compute_words(slot, words),
            op::WORD_STREAM => {
                let start = Start::now();
                let result = self.word_stream(slot, words);
                if let Some(gpu) = self.display.gpu.as_mut() {
                    gpu.record(Stage::StreamCall, start);
                }
                result
            }
            op::frame::LIMITS..=op::frame::COPY_COLOR => self.frame_call(slot, code, words),
            op::CREATE_TEXTURE_WINDOW | op::RELEASE_TEXTURE_WINDOW | op::RENDER_TEXTURE_WINDOW => {
                self.texture_window(slot, code, words)
            }
            _ => self.request(self.pids[slot], code, words),
        };
        Some(match result {
            Ok(value) => u64::from(value),
            Err(error) => u64::from(status(error)) << 32,
        })
    }

    // The scanout barrier resolves a staged paint before any registration
    // can overwrite capture scratch or any release can unpin a range.
    fn geometry_buffer(&mut self, slot: usize, code: u64, words: &[u32]) -> Result<u32> {
        let owner = self.pids[slot];
        let mut gpu = self.display.gpu.take().ok_or(Error::Unsupported)?;
        let result = (|| {
            if code == op::RELEASE_GEOMETRY {
                let &[id] = words else {
                    return Err(Error::InvalidParameter);
                };
                return (gpu.release_geometry(owner, Some(id)) == 1)
                    .then_some(0)
                    .ok_or(Error::InvalidHandle);
            }
            if !gpu.supports_triangles() {
                return Err(Error::Unsupported);
            }
            let &[lo, hi, count, ref rest @ ..] = words else {
                return Err(Error::InvalidParameter);
            };
            let coords = match *rest {
                [] => None,
                [u, v] => Some(pair(u, v)),
                _ => return Err(Error::InvalidParameter),
            };
            let count = count as usize;
            // The BSP owns the renderer until the handle is published.
            // Check quota before touching either client stream.
            if !gpu.can_register(owner) {
                return Err(Error::NoMemory);
            }
            let start = Start::now();
            let (vertices, uv) = gpu
                .geometry_input(count, coords.is_some())
                .ok_or(Error::InvalidParameter)?;
            self.capture_user(slot, pair(lo, hi), vertices)
                .map_err(|_| Error::Access)?;
            if let Some(ptr) = coords {
                self.capture_user(slot, ptr, uv)
                    .map_err(|_| Error::Access)?;
            }
            let handle = gpu.register_geometry(owner, count, coords.is_some());
            if !gpu.supports_triangles() {
                return Err(Error::Lost);
            }
            let handle = handle.ok_or(Error::InvalidParameter)?;
            gpu.record(Stage::Geometry, start);
            Ok(handle)
        })();
        self.display.gpu = Some(gpu);
        result
    }

    fn image_buffer(&mut self, slot: usize, code: u64, words: &[u32]) -> Result<u32> {
        use deados_kernel::graphics::virtio::virgl::Texture;
        let owner = self.pids[slot];
        let mut gpu = self.display.gpu.take().ok_or(Error::Unsupported)?;
        let result = (|| match (code, words) {
            (op::RELEASE_IMAGE, [id]) => (gpu.release_image(owner, Some(*id)) == 1)
                .then_some(0)
                .ok_or(Error::InvalidHandle),
            (op::CREATE_IMAGE, [lo, hi, flags]) => {
                if !gpu.supports_triangles() {
                    return Err(Error::Unsupported);
                }
                let t = Texture::decode(*flags).ok_or(Error::InvalidParameter)?;
                let start = Start::now();
                let dest = gpu.image_input(owner, t).ok_or(Error::NoMemory)?;
                self.capture_image(slot, t, pair(*lo, *hi), dest)?;
                let id = gpu.register_image(owner, t).ok_or(Error::Lost)?;
                gpu.record(Stage::Image, start);
                Ok(id)
            }
            _ => Err(Error::InvalidParameter),
        })();
        self.display.gpu = Some(gpu);
        result
    }

    fn capture_image(
        &self,
        slot: usize,
        t: deados_kernel::graphics::virtio::virgl::Texture,
        pixels: u64,
        image: &mut [u8],
    ) -> Result<()> {
        // Snapshot the table once, then capture each complete level.
        // No client pointers survive the syscall or reach the device.
        let mut table = [0; op::TRIANGLE_TEXTURE_LEVELS * 8];
        if t.mipmapped() {
            let n = (t.last() as usize + 1) * 8;
            self.capture_user(slot, pixels, &mut table[..n])
                .map_err(|_| Error::Access)?;
        } else {
            table[..8].copy_from_slice(&pixels.to_le_bytes());
        }
        let mut offset = 0;
        for ((w, h), ptr) in t.levels().zip(table.chunks_exact(8)) {
            let end = offset + (w * h * 4) as usize;
            self.capture_user(
                slot,
                u64::from_le_bytes(ptr.try_into().unwrap()),
                &mut image[offset..end],
            )
            .map_err(|_| Error::Access)?;
            offset = end;
        }
        Ok(())
    }

    pub(super) fn capture_triangles(
        &self,
        slot: usize,
        gpu: &mut crate::drivers::virtgpu::Gpu,
        address: u64,
        count: usize,
        suffix: &[u32],
        retained: bool,
    ) -> Result<()> {
        use deados_kernel::graphics::virtio::virgl::Texture;
        let start = Start::now();
        let buffer = if retained {
            Some((
                self.pids[slot],
                u32::try_from(address).map_err(|_| Error::InvalidHandle)?,
            ))
        } else {
            None
        };
        let (suffix, matrices, groups) = match suffix {
            [prefix @ .., lo, hi, n]
                if prefix.is_empty() || prefix.len() == if retained { 3 } else { 5 } =>
            {
                if *n == 0 {
                    return Err(Error::InvalidParameter);
                }
                (prefix, pair(*lo, *hi), *n as usize)
            }
            _ if retained => return Err(Error::InvalidParameter),
            _ => (suffix, 0, 0),
        };
        let (flags, coords, pixels) = match *suffix {
            [] => (None, 0, 0),
            [lo, hi, flags] if retained => (Some(flags), 0, pair(lo, hi)),
            [u, v, lo, hi, flags] if !retained => (Some(flags), pair(u, v), pair(lo, hi)),
            _ => return Err(Error::InvalidParameter),
        };
        let mut handle = None;
        let texture = if let Some(flags) = flags {
            if flags & op::TEXTURE_HANDLE != 0 {
                let id = u32::try_from(pixels).map_err(|_| Error::InvalidHandle)?;
                handle = Some((self.pids[slot], id));
            }
            Some(Texture::decode(flags & !op::TEXTURE_HANDLE).ok_or(Error::InvalidParameter)?)
        } else {
            None
        };
        let (vertices, uv, constants, image) = gpu
            .input(count, texture, groups, buffer, handle)
            .ok_or(Error::InvalidParameter)?;
        for (src, dst) in [(address, vertices), (coords, uv), (matrices, constants)] {
            if !dst.is_empty() {
                self.capture_user(slot, src, dst)
                    .map_err(|_| Error::Access)?;
            }
        }
        if let Some(t) = texture
            && handle.is_none()
        {
            self.capture_image(slot, t, pixels, image)?;
        }
        gpu.valid(count)
            .then_some(())
            .ok_or(Error::InvalidParameter)?;
        gpu.record(Stage::Capture, start);
        Ok(())
    }

    pub(super) fn stage_triangles(
        &mut self,
        slot: usize,
        words: &[u32],
        client: Option<Region>,
    ) -> Result<u32> {
        use deados_kernel::graphics::virtio::virgl::Readback;
        let &[lo, hi, count, width, height, previous, ref suffix @ ..] = words else {
            return Err(Error::InvalidParameter);
        };
        let rect = Readback::new(width, height).ok_or(Error::InvalidParameter)?;
        let background = match suffix {
            [] => [0; 3],
            &[r, g, b] if r.max(g).max(b) <= 0x3f800000 => [r, g, b],
            _ => return Err(Error::InvalidParameter),
        };
        let count = count as usize;
        if !(1..=op::TRIANGLE_VERTICES).contains(&count) || count % 3 != 0 {
            return Err(Error::InvalidParameter);
        }
        let mut gpu = self.display.gpu.take().ok_or(Error::Unsupported)?;
        let result = (|| {
            if !gpu.supports_triangles() {
                return Err(Error::Unsupported);
            }
            self.capture_triangles(slot, &mut gpu, pair(lo, hi), count, &[], false)?;
            let target = client.map(|r| (r, self.cursor.mask(r.x, r.y, r.width, r.height)));
            gpu.stage(self.pids[slot], previous, count, rect, background, target)
        })();
        self.display.gpu = Some(gpu);
        result
    }

    fn draw_triangles(&mut self, slot: usize, words: &[u32], code: u64) -> Result<u32> {
        use crate::drivers::virtgpu::ReadSource;
        use deados_kernel::graphics::virtio::virgl::Readback;
        let (source, output) = match (code, words) {
            (op::READ_TRIANGLES, [ticket, output @ ..]) if output.len() == 5 => (
                ReadSource::Target {
                    owner: self.pids[slot],
                    ticket: *ticket,
                },
                output,
            ),
            (op::DRAW_TRIANGLES | op::DRAW_GEOMETRY, [_, _, n, output @ ..])
                if (1..=op::TRIANGLE_VERTICES).contains(&(*n as usize)) && n % 3 == 0 =>
            {
                (ReadSource::Draw(*n as usize), output)
            }
            _ => return Err(Error::InvalidParameter),
        };
        let &[dst, upper, size, width, height, ref suffix @ ..] = output else {
            return Err(Error::InvalidParameter);
        };
        let rect = Readback::new(width, height).ok_or(Error::InvalidParameter)?;
        if size as usize != 2 * rect.plane_bytes() {
            return Err(Error::InvalidParameter);
        }
        // The BSP owns the display until this synchronous dispatch returns.
        // Keep the loan local so the VM helpers can borrow the caller's space.
        let mut gpu = self.display.gpu.take().ok_or(Error::Unsupported)?;
        let result = (|| {
            if !gpu.supports_triangles() {
                return Err(Error::Unsupported);
            }
            if let ReadSource::Draw(count) = source {
                self.capture_triangles(
                    slot,
                    &mut gpu,
                    pair(words[0], words[1]),
                    count,
                    suffix,
                    code == op::DRAW_GEOMETRY,
                )?;
            }
            let address = pair(dst, upper);
            let start = Start::now();
            self.prepare_user_write(slot, address, size.into())
                .map_err(|_| Error::Access)?;
            gpu.record(Stage::Map, start);
            let planes = gpu.draw(rect, source)?;
            let start = Start::now();
            let space = self.task(slot).space.as_ref().unwrap();
            for (index, plane) in planes.into_iter().enumerate() {
                let offset = (index * rect.plane_bytes()) as u64;
                crate::arch::physical::write_user(space, address + offset, plane)
                    .map_err(|_| Error::Access)?;
            }
            gpu.record(Stage::Copy, start);
            Ok(size)
        })();
        self.display.gpu = Some(gpu);
        result
    }

    fn frame_call(&mut self, slot: usize, code: u64, words: &[u32]) -> Result<u32> {
        use op::frame as f;
        if code == f::LIMITS {
            let virgl = self
                .display
                .gpu
                .as_ref()
                .is_some_and(|gpu| gpu.supports_triangles());
            return match words {
                [] if virgl || self.display.intel_frames.is_some() => Ok(f::MAX_SIDE),
                [] => Ok(0),
                [f::SURFACE_SAMPLING] => Ok(u32::from(
                    self.display
                        .gpu
                        .as_ref()
                        .is_some_and(|gpu| gpu.surface_sampling()),
                )),
                [f::COLOR_BORDER]
                | [f::FILTER_PRECISION]
                | [f::COLOR_COPY]
                | [f::DIRECTIONAL_LIGHTS]
                | [f::FLOAT_LIGHTING] => Ok(u32::from(virgl)),
                [f::COLOR_PRODUCT]
                | [f::TEXTURE_PAIR]
                | [f::TINTED_PAIR]
                | [f::SAMPLER_PAIR]
                | [f::MIP_PAIR]
                | [f::FILTERED_PAIR] => Ok(u32::from(virgl || self.display.intel_frames.is_some())),
                [f::ADDRESS_MODES] if virgl => {
                    Ok(f::MIRROR_ONCE | f::LEGACY_CLAMP | f::PAIR_ADDRESS)
                }
                [f::ADDRESS_MODES] if self.display.intel_frames.is_some() => {
                    Ok(f::MIRROR_ONCE | f::PAIR_ADDRESS)
                }
                [f::ADDRESS_MODES] => Ok(0),
                _ => Err(Error::InvalidParameter),
            };
        }
        // The BSP owns the display until this synchronous dispatch returns.
        if let Some(mut gpu) = self.display.gpu.take() {
            let result = self.frame_request(slot, code, words, &mut gpu);
            self.display.gpu = Some(gpu);
            return result;
        }
        let mut frames = self.display.intel_frames.take().ok_or(Error::Unsupported)?;
        let result = self.frame_request(slot, code, words, &mut frames);
        self.display.intel_frames = Some(frames);
        result
    }

    fn frame_request(
        &mut self,
        slot: usize,
        code: u64,
        words: &[u32],
        gpu: &mut impl FrameDevice,
    ) -> Result<u32> {
        use op::frame as f;
        let owner = self.pids[slot];
        match (code, words) {
            (f::COPY_COLOR, &[src, x, y, w, h]) => {
                gpu.copy_color(&mut self.memory, owner, src, [x, y, w, h], None)
            }
            (f::COPY_COLOR, &[src, x, y, w, h, dst, dx, dy]) => gpu.copy_color(
                &mut self.memory,
                owner,
                src,
                [x, y, w, h],
                Some([dst, dx, dy]),
            ),
            (f::CREATE_SURFACE, &[w, h]) => {
                gpu.create_surface(&mut self.memory, owner, w, h, f::DepthFormat::Float32)
            }
            (f::CREATE_SURFACE, &[w, h, f::DEPTH16]) => {
                gpu.create_surface(&mut self.memory, owner, w, h, f::DepthFormat::Unorm16)
            }
            (f::CREATE_SURFACE, &[w, h, f::DEPTH24_STENCIL8]) => gpu.create_surface(
                &mut self.memory,
                owner,
                w,
                h,
                f::DepthFormat::Unorm24Stencil8,
            ),
            (f::RELEASE_SURFACE, &[id]) => {
                gpu.release_surface(&mut self.memory, owner, id).map(|()| 0)
            }
            (f::CREATE_TEXTURE, &[w, h, levels, ref selector @ ..]) => {
                let format = match selector {
                    [] => f::TextureFormat::Rgba8,
                    [f::SRGB] => f::TextureFormat::Srgba8,
                    [f::RG16_UNORM] => f::TextureFormat::Rg16Unorm,
                    [f::RG32_FLOAT] => f::TextureFormat::Rg32Float,
                    [f::RGBA16_UNORM] => f::TextureFormat::Rgba16Unorm,
                    [f::RGBA16_FLOAT] => f::TextureFormat::Rgba16Float,
                    [f::RGB10A2_UNORM] => f::TextureFormat::Rgb10a2Unorm,
                    [f::RG11B10_FLOAT] => f::TextureFormat::Rg11b10Float,
                    _ => return Err(Error::InvalidParameter),
                };
                gpu.create_texture(&mut self.memory, owner, [w, h, levels], format)
            }
            (f::UPLOAD_TEXTURE, &[id, level, lo, hi, ref size @ ..]) => {
                let (stride, h, rows) = gpu.texture_level(&mut self.memory, owner, id, level)?;
                if !size.is_empty() && size != [stride * h] {
                    return Err(Error::InvalidParameter);
                }
                let address = pair(lo, hi);
                let mut y = 0;
                while y < h {
                    let n = rows.min(h - y);
                    let bytes = (stride * n * 4) as usize;
                    let staging = gpu.staging(&mut self.memory)?;
                    let offset = u64::from(y) * u64::from(stride) * 4;
                    let source = address.checked_add(offset).ok_or(Error::Access)?;
                    self.capture_user(slot, source, &mut staging[..bytes])
                        .map_err(|_| Error::Access)?;
                    gpu.upload_rows(&mut self.memory, owner, id, level, [y, n])?;
                    y += n;
                }
                Ok(0)
            }
            (f::RELEASE_TEXTURE, &[id]) => {
                gpu.release_texture(&mut self.memory, owner, id).map(|()| 0)
            }
            (f::SUBMIT, &[surface, lo, hi, count]) => {
                let count = count as usize;
                if !(1..=f::MAX_WORDS).contains(&count) {
                    return Err(Error::InvalidParameter);
                }
                let staging = gpu.staging(&mut self.memory)?;
                self.capture_user(slot, pair(lo, hi), &mut staging[..count * 4])
                    .map_err(|_| Error::Access)?;
                gpu.submit(&mut self.memory, owner, surface, count)
                    .map(|()| 0)
            }
            (f::READ, &[surface, plane, lo, hi, bytes]) => {
                let address = pair(lo, hi);
                if gpu.plane(&mut self.memory, owner, surface, plane)?.len() != bytes as usize {
                    return Err(Error::InvalidParameter);
                }
                self.prepare_user_write(slot, address, bytes.into())
                    .map_err(|_| Error::Access)?;
                gpu.transfer(&mut self.memory, owner, surface, plane, false)?;
                let data = gpu.plane(&mut self.memory, owner, surface, plane)?;
                let space = self.task(slot).space.as_ref().unwrap();
                crate::arch::physical::write_user(space, address, data)
                    .map_err(|_| Error::Access)?;
                Ok(bytes)
            }
            (f::WRITE, &[surface, plane, lo, hi, bytes]) => {
                let target = gpu.plane(&mut self.memory, owner, surface, plane)?;
                if target.len() != bytes as usize {
                    return Err(Error::InvalidParameter);
                }
                self.capture_user(slot, pair(lo, hi), target)
                    .map_err(|_| Error::Access)?;
                gpu.transfer(&mut self.memory, owner, surface, plane, true)
                    .map(|()| bytes)
            }
            _ => Err(Error::InvalidParameter),
        }
    }

    fn texture_window(&mut self, slot: usize, code: u64, words: &[u32]) -> Result<u32> {
        let owner = self.pids[slot];
        let kind = gpu::Kind::Texture {
            width: 16,
            height: 16,
            levels: 1,
        };
        match (code, words) {
            (op::RELEASE_TEXTURE_WINDOW, [id]) => {
                self.gpu.destroy(&mut self.memory, owner, *id)?;
                Ok(0)
            }
            _ if !self.display.tile_renderer() => Err(Error::Unsupported),
            (op::CREATE_TEXTURE_WINDOW, [lo, hi]) => {
                let mut bytes = [0; 1024];
                self.capture_user(slot, pair(*lo, *hi), &mut bytes)
                    .map_err(|_| Error::Access)?;
                let id = self.gpu.create(&mut self.memory, owner, kind)?;
                if let Err(e) = self.gpu.upload(owner, id, 0, &bytes) {
                    self.gpu.destroy(&mut self.memory, owner, id)?;
                    return Err(e);
                }
                Ok(id)
            }
            (op::RENDER_TEXTURE_WINDOW, [args @ .., id]) => {
                let tile = deados_kernel::graphics::tile::Request::texture(args)
                    .ok_or(Error::InvalidParameter)?;
                let ticket = self.gpu.pin(owner, &[*id])?;
                let result = self.render_rgba(slot, tile.address, tile.tag, Some((*id, ticket)));
                // The device sees only the private DMA copy. Even a failed
                // shutdown cannot retain a reference to the system backing.
                self.gpu.retire(&mut self.memory, owner, ticket)?;
                result.map(|n| n as u32).ok_or(Error::InvalidParameter)
            }
            _ => Err(Error::InvalidParameter),
        }
    }

    /// Capture one or two consecutive inputs directly into the CPU
    /// staging area. Reuse the normal VM path for nonresident pages.
    fn capture_stream_inputs(
        &mut self,
        slot: usize,
        bytes: usize,
        inputs: [Option<u64>; 2],
    ) -> Result<()> {
        self.display
            .gpu
            .as_mut()
            .ok_or(Error::Unsupported)?
            .frame_staging(&mut self.memory)?;
        self.display
            .gpu
            .as_ref()
            .unwrap()
            .capture_stream(|staging| {
                let mut at = 0;
                for address in inputs.into_iter().flatten() {
                    let out = staging
                        .get_mut(at..at + bytes)
                        .ok_or(Error::InvalidParameter)?;
                    self.capture_user(slot, address, out)
                        .map_err(|_| Error::Access)?;
                    at += bytes;
                }
                Ok(())
            })
    }

    #[inline(never)]
    fn word_stream(&mut self, slot: usize, words: &[u32]) -> Result<u32> {
        use deados_kernel::graphics::virtio::virgl::frame::compute::stream::{
            Job, Patch, Second, Source,
        };
        let owner = self.pids[slot];
        if self.display.gpu.is_none() {
            return Err(Error::Unsupported);
        }
        let offset = |suffix: &[u32]| match *suffix {
            [] => Ok(None),
            [i] => Ok(Some(i)),
            _ => Err(Error::InvalidParameter),
        };
        match *words {
            [
                op::STREAM_RUN,
                source,
                count,
                lo,
                hi,
                ops_lo,
                ops_hi,
                ref suffix @ ..,
            ] => {
                let ops = self
                    .read(slot, pair(ops_lo, ops_hi))
                    .map_err(|_| Error::Access)?;
                let mut upload = None;
                let (first, mask, second) = match *suffix {
                    [at, len] => (None, Some([at, len]), None),
                    [i, handle, start] => (Some(i), None, Some(Second::View([handle, start]))),
                    [i, 0, lo, hi] => {
                        upload = Some(pair(lo, hi));
                        (Some(i), None, Some(Second::Upload))
                    }
                    [0, 1, 0, 0] => (Some(0), None, Some(Second::Repeat)),
                    _ => (offset(suffix)?, None, None),
                };
                let job = Job {
                    patch: None,
                    count,
                    source,
                    ops,
                    first,
                    mask,
                    second,
                };
                if !job.valid() || (source != 0 && pair(lo, hi) != 0) {
                    return Err(Error::InvalidParameter);
                }
                if source == 0 || upload.is_some() {
                    self.capture_stream_inputs(
                        slot,
                        count as usize * 4,
                        [(source == 0).then_some(pair(lo, hi)), upload],
                    )?;
                }
                let gpu = self.display.gpu.as_mut().unwrap();
                let id = gpu.run_stream(&mut self.memory, owner, job)?;
                let trace = Start::now();
                if let Some(right) = job.second {
                    let [right, start] = match right {
                        Second::View(view) => view,
                        Second::Upload => [0, 0],
                        Second::Repeat => [0, 1],
                    };
                    let first = first.unwrap();
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: VirGL stream queued pid={owner} id={id} source={source} words={count} first={first} second={right}+{start}"
                    );
                } else if let Some([at, len]) = job.mask {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: VirGL stream queued pid={owner} id={id} source={source} words={count} transform={at}+{len}"
                    );
                } else if let Some(first) = job.first {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: VirGL stream queued pid={owner} id={id} source={source} words={count} first={first}"
                    );
                } else {
                    let _ = writeln!(
                        Serial::emergency(),
                        "@vg3q{}",
                        TraceFields(&[owner.into(), id.into(), source.into(), count.into()])
                    );
                }
                gpu.record(Stage::StreamTrace, trace);
                Ok(id)
            }
            [
                code @ (op::STREAM_PATCH | op::STREAM_COPY),
                source,
                first,
                count,
                at,
                len,
                lo,
                hi,
                ref suffix @ ..,
            ] => {
                let donor = (code == op::STREAM_COPY).then_some([lo, hi]);
                let second = match *suffix {
                    [_, _, id, offset] => Some(Second::View([id, offset])),
                    _ => None,
                };
                let ops = match *suffix {
                    [] => [[0; 2]; 8],
                    [a, b] | [a, b, _, _] if donor.is_some() => {
                        let ops: [[u32; 2]; 8] =
                            self.read(slot, pair(a, b)).map_err(|_| Error::Access)?;
                        if ops[0][0] == 0 {
                            return Err(Error::InvalidParameter);
                        }
                        ops
                    }
                    _ => return Err(Error::InvalidParameter),
                };
                let job = Job {
                    source,
                    first: Some(first),
                    count,
                    ops,
                    mask: None,
                    second,
                    patch: Some(Patch { at, len, donor }),
                };
                if !job.valid() {
                    return Err(Error::InvalidParameter);
                }
                if donor.is_none() {
                    self.capture_stream_inputs(
                        slot,
                        job.upload_words() * 4,
                        [Some(pair(lo, hi)), None],
                    )?;
                }
                let gpu = self.display.gpu.as_mut().unwrap();
                let id = gpu.run_stream(&mut self.memory, owner, job)?;
                let trace = Start::now();
                if let (Some([handle, offset]), Some(Second::View([id2, first2]))) = (donor, second)
                {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: VirGL stream queued pid={owner} id={id} source={source} words={count} first={first} copy={at}+{len} donor={handle}+{offset} second={id2}+{first2} transformed"
                    );
                } else if let Some([handle, offset]) = donor {
                    let transform = if suffix.is_empty() {
                        ""
                    } else {
                        " transformed"
                    };
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: VirGL stream queued pid={owner} id={id} source={source} words={count} first={first} copy={at}+{len} donor={handle}+{offset}{transform}"
                    );
                } else {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: VirGL stream queued pid={owner} id={id} source={source} words={count} first={first} patch={at}+{len}"
                    );
                }
                gpu.record(Stage::StreamTrace, trace);
                Ok(id)
            }
            [op::STREAM_IMAGE, id, first, w, h, target, ref suffix @ ..] => {
                let (origin, layout) = match *suffix {
                    [] => (None, w),
                    [layout] => (None, layout),
                    [x, y] => (Some([x, y]), w),
                    [x, y, layout] => (Some([x, y]), layout),
                    _ => return Err(Error::InvalidParameter),
                };
                let gpu = self.display.gpu.as_mut().unwrap();
                let (texture, scheduling) = gpu.stream_image(
                    &mut self.memory,
                    owner,
                    id,
                    first,
                    [w, h],
                    target,
                    origin,
                    layout,
                )?;
                let trace = Start::now();
                let [x, y] = origin.unwrap_or_default();
                let _ = writeln!(
                    Serial::emergency(),
                    "@vg3i{}",
                    TraceFields(&[
                        owner.into(),
                        id.into(),
                        first.into(),
                        w.into(),
                        h.into(),
                        target.into(),
                        texture.into(),
                        scheduling as u64,
                        gpu.frame_reads(),
                        x.into(),
                        y.into(),
                        (layout & !op::STREAM_BGRA).into(),
                        u64::from(layout & op::STREAM_BGRA != 0)
                    ])
                );
                gpu.record(Stage::StreamTrace, trace);
                Ok(texture)
            }
            [op::STREAM_RELEASE, id] => self
                .display
                .gpu
                .as_mut()
                .unwrap()
                .release_stream(owner, id)
                .map(|_| 0),
            [
                op::STREAM_DRAW,
                surface,
                id,
                first,
                count @ 1..=op::STREAM_VERTICES,
                header,
                lo,
                hi,
                ref extra @ ..,
            ] if header as usize <= op::frame::MAX_STATE_WORDS + 1 => {
                let (positions, inline) = match *extra {
                    [] => (None, count * 4),
                    _ => (
                        Some(Source::decode(extra).ok_or(Error::InvalidParameter)?),
                        0,
                    ),
                };
                let bytes = (header + inline) as usize * 4;
                self.display
                    .gpu
                    .as_mut()
                    .unwrap()
                    .prepare_stream_draw(&mut self.memory, bytes)?;
                self.display
                    .gpu
                    .as_ref()
                    .unwrap()
                    .capture_stream(|staging| {
                        self.capture_user(slot, pair(lo, hi), &mut staging[..bytes])
                            .map_err(|_| Error::Access)
                    })?;
                let gpu = self.display.gpu.as_mut().unwrap();
                let (pulled, texture) = gpu.draw_stream(
                    &mut self.memory,
                    owner,
                    surface,
                    id,
                    first,
                    count,
                    header as usize,
                    positions,
                )?;
                let trace = Start::now();
                let position_id = positions.map_or(0, |p| p.id);
                let [index_id, _, width] = positions.and_then(|p| p.indices).unwrap_or_default();
                let storage = u32::from(pulled);
                let _ = writeln!(
                    Serial::emergency(),
                    "@vg3d{}",
                    TraceFields(&[
                        owner.into(),
                        id.into(),
                        count.into(),
                        surface.into(),
                        position_id.into(),
                        index_id.into(),
                        width.into(),
                        storage.into(),
                        texture.into(),
                        gpu.frame_reads()
                    ])
                );
                gpu.record(Stage::StreamTrace, trace);
                Ok(count)
            }
            _ => Err(Error::InvalidParameter),
        }
    }

    fn compute_words(&mut self, slot: usize, words: &[u32]) -> Result<u32> {
        use deados_kernel::graphics::virtio::virgl::frame::compute::Tile;
        // Packet encoding only. The caller must separately select a ready
        // device via COMPUTE_WORDS or RENDER_TILE.
        if words == [deados_abi::WORD_WRITE_SECOND] {
            return Ok(1);
        }
        if words.is_empty() {
            return match self.display.gpu.as_mut() {
                Some(gpu) if gpu.supports_triangles() => {
                    gpu.compute_ready(&mut self.memory).map(u32::from)
                }
                _ => Ok(0),
            };
        }
        let &[lo, hi, out_lo, out_hi, paired @ 0..=1] = words else {
            return Err(Error::InvalidParameter);
        };
        let input = self
            .read::<deados_abi::LabWordPair>(slot, pair(lo, hi))
            .map_err(|_| Error::Access)?;
        let tile = Tile::new(&input, paired != 0).ok_or(Error::InvalidParameter)?;
        let address = pair(out_lo, out_hi);
        let mut result = [0; 256];
        self.prepare_user_write(slot, address, 1024)
            .map_err(|_| Error::Access)?;
        let gpu = self.display.gpu.as_mut().ok_or(Error::Unsupported)?;
        let sequence = gpu.compute_words(&mut self.memory, self.pids[slot], &tile, &mut result)?;
        self.write(slot, address, &result)
            .map_err(|_| Error::Access)?;
        Ok(sequence)
    }

    fn render_tile(&mut self, slot: usize, words: &[u32]) -> Result<u32> {
        use deados_kernel::graphics::tile::Request;
        let tile = Request::decode(words).ok_or(Error::InvalidParameter)?;
        // The BSP owns the display for the whole call. A previous client
        // may have retired the engine since this client queried it.
        if !self.display.tile_renderer() {
            return Err(Error::Unsupported);
        }
        let written = self
            .render_scene(slot, tile.tag, tile.address, tile.bytes)
            .ok_or(Error::InvalidParameter)?;
        Ok(written as u32)
    }

    fn request(&mut self, owner: u32, code: u64, words: &[u32]) -> Result<u32> {
        let g = &mut self.graphics;
        match (code, words) {
            (op::TRIANGLE_LIMIT, []) => {
                return Ok(if self.display.virgl() {
                    op::TRIANGLE_VERTICES as u32
                } else {
                    0
                });
            }
            (op::TILE_VERSION, []) => {
                return Ok(if self.display.tile_renderer() {
                    op::TILE_V1
                } else {
                    0
                });
            }
            (op::COUNT, [1]) => return Ok(self.display.adapters().capacity() as u32),
            (op::COUNT, []) => return Ok(self.display.adapters().enumerate().count() as u32),
            (op::INFO, [i, field]) => {
                let a = self
                    .display
                    .adapters()
                    .enumerate()
                    .nth(*i as usize)
                    .ok_or(Error::InvalidParameter)?;
                return match field {
                    0 => Ok(a.luid() as u32),
                    1 => Ok((a.luid() >> 32) as u32),
                    2 => Ok(u32::from(!a.software_render())),
                    _ => Err(Error::InvalidParameter),
                };
            }
            (op::OPEN, [lo, hi]) => {
                let a = self
                    .display
                    .adapters()
                    .enumerate()
                    .find(|a| a.luid() == pair(*lo, *hi))
                    .ok_or(Error::InvalidParameter)?;
                return g.open(owner, a);
            }
            (op::ADAPTER_TYPE, [a]) => {
                let adapter = g.adapter(owner, *a)?;
                // D3DKMT_ADAPTERTYPE: software render-only or display-only.
                return Ok(if adapter.software_render() { 5 } else { 2 });
            }
            (op::CLOSE, [a]) => g.close(owner, *a)?,
            (op::DEVICE, [a]) => return g.create_device(owner, *a),
            (op::DESTROY_DEVICE, [d]) => g.destroy_device(&mut self.memory, owner, *d)?,
            (op::CONTEXT, [d]) => return g.create_context(owner, *d),
            (op::CONTEXT_INDEX, [c]) => return g.context_index(owner, *c).map(|i| i as u32),
            (op::QUEUED, [c]) => return g.queue_length(owner, *c).map(|n| n as u32),
            (op::DESTROY_CONTEXT, [c]) => g.destroy_context(owner, *c)?,
            (op::ALLOCATE, [d, w, h, pitch, format, alignment]) => {
                let format = match format {
                    0 => Format::Bgrx,
                    1 => Format::Bgra,
                    _ => return Err(Error::InvalidParameter),
                };
                let layout = Layout::new(*w, *h, *pitch as usize, format)
                    .map_err(|_| Error::InvalidParameter)?;
                return g.allocate(&mut self.memory, owner, *d, layout, *alignment as usize);
            }
            (op::DESTROY_ALLOCATION, [d, a]) => {
                g.destroy_allocation(&mut self.memory, owner, *d, *a)?
            }
            (op::FENCE, [d, lo, hi]) => return g.create_fence(owner, *d, pair(*lo, *hi)),
            (op::DESTROY_FENCE, [f]) => g.destroy_fence(owner, *f)?,
            (_, [ctx, args @ ..]) => {
                let command = match (code, args) {
                    (op::WAIT, [f, lo, hi]) => Command::Wait {
                        fence: *f,
                        value: pair(*lo, *hi),
                    },
                    (op::SIGNAL, [f, lo, hi]) => Command::Signal {
                        fence: *f,
                        value: pair(*lo, *hi),
                    },
                    (op::FILL, [dst, color, area @ ..]) if area.len() == 4 => Command::Fill {
                        dst: *dst,
                        color: *color,
                        area: rect(area),
                    },
                    (op::BLIT, [src, dst, op, opacity, areas @ ..]) if areas.len() == 8 => {
                        let op = match (*op, *opacity) {
                            (0, 0) => RasterOp::Copy,
                            (1, 0) => RasterOp::And,
                            (2, 0) => RasterOp::Or,
                            (3, 0) => RasterOp::Xor,
                            (4, 0..=255) => RasterOp::SourceOver {
                                opacity: *opacity as u8,
                            },
                            _ => return Err(Error::InvalidParameter),
                        };
                        Command::Blit {
                            src: *src,
                            dst: *dst,
                            blit: Blit {
                                source: rect(areas),
                                target: rect(&areas[4..]),
                                op,
                            },
                        }
                    }
                    (op::PRESENT, [src, window, areas @ ..]) if areas.len() == 8 => {
                        self.gui
                            .client_rect(owner, *window)
                            .map_err(|_| Error::InvalidHandle)?;
                        Command::Present {
                            src: *src,
                            window: *window,
                            blit: Blit {
                                source: rect(areas),
                                target: rect(&areas[4..]),
                                op: RasterOp::Copy,
                            },
                        }
                    }
                    _ => return Err(Error::InvalidParameter),
                };
                let seq = g.submit(owner, *ctx, command)?;
                self.service_graphics();
                // A parked packet was accepted, not completed. Propagate
                // synchronous faults, including a failed window resolution.
                self.graphics.completed(owner, *ctx, seq)?;
            }
            _ => return Err(Error::InvalidParameter),
        }
        Ok(0)
    }
}
