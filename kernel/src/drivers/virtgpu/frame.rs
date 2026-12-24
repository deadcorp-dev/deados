//! Process-owned retained surfaces and textures (deados_abi::graphics::frame).
//! Client bytes reach the device only through the private staging copy or
//! a surface's own backing. A device fault ends every frame resource.
use super::{Pages, PhysicalMemory, Queue};
use deados_abi::graphics::frame as f;
use deados_kernel::graphics::virtio::virgl::frame::compute;
use deados_kernel::graphics::{
    device::Error,
    frame::{Command, Decoder, Slot, Table, copy_fits},
    memory::{Pool, gpu::Backing},
    virtio::virgl::frame::{self as vf, Control, Encoder, Out, SURFACES, TEXTURES, UPLOAD_WORDS},
};

const PACKET: usize = 1 << 20;
const STAGING: usize = f::MAX_WORDS * 4;
const SURFACE_QUOTA: usize = SURFACES / 2;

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

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct TextureInfo {
    width: u16,
    height: u16,
    // Number of uploadable mip levels. Color snapshots are immutable.
    levels: u16,
    words_per_texel: u16,
}

const _: () = assert!(size_of::<TextureInfo>() == 8);

#[derive(Clone, Copy, Default)]
pub(crate) struct SurfaceInfo {
    width: u32,
    height: u32,
    kind: f::DepthFormat,
}

impl SurfaceInfo {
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

pub(super) struct Frames {
    encoder: Encoder,
    compute: compute::Encoder,
    compute_ready: Option<bool>,
    compute_buffer: Option<Pages>,
    packet: Pages,
    staging: Pages,
    textures: Table<TextureInfo, TexturePages>,
    surfaces: Table<SurfaceInfo, [Slot<SurfaceInfo>; SURFACES]>,
    backings: [Option<Pages>; SURFACES],
    pub(super) submits: u64,
    pub(super) packets: u64,
    pub(super) reads: u64,
    pub(super) uploads: u64,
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
            encoder: Encoder::default(),
            compute: Default::default(),
            compute_ready: None,
            compute_buffer: None,
            packet,
            staging,
            textures: Table::new(TexturePages(table)),
            surfaces: Table::new([Slot::default(); SURFACES]),
            backings: Default::default(),
            submits: 0,
            packets: 0,
            reads: 0,
            uploads: 0,
        })
    }

    /// The device has been reset or all resources were freed.
    pub(super) fn release(self, memory: &mut PhysicalMemory<'_>) {
        for backing in self.backings.into_iter().flatten() {
            Pool::release(memory, backing);
        }
        if let Some(buffer) = self.compute_buffer {
            Pool::release(memory, buffer);
        }
        Pool::release(memory, self.textures.into_slots().0);
        Pool::release(memory, self.staging);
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

    pub(super) fn transform(
        &mut self,
        queue: &mut Queue,
        memory: &mut PhysicalMemory<'_>,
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
        queue.render_words(&mut self.packet, |ticket, words| {
            let mut out = Out::new(&mut words[8..]);
            self.compute.dispatch(&mut out, tile)?;
            let n = out.used();
            Some(vf::submit_header(ticket, words, n))
        })?;
        // Never accept bytes left by a previous transfer. Only the
        // host's device buffer contains inputs at this point.
        self.compute_buffer.as_mut().unwrap().as_mut().fill(0);
        self.control(queue, compute::read())?;
        let data = words(self.compute_buffer.as_ref().unwrap(), 1024);
        let Some(sequence) = self.compute.finish(data, output) else {
            self.compute_ready = Some(false);
            return Err(Error::Lost.into());
        };
        Ok(sequence)
    }

    fn start(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        if self.encoder.started() {
            return Ok(());
        }
        self.control(queue, Control::vbo())?;
        self.control(queue, Control::Link(vf::VBO))?;
        queue.render_words(&mut self.packet, |ticket, words| {
            let n = {
                let mut out = Out::new(&mut words[8..]);
                self.encoder.start(&mut out)?;
                out.used()
            };
            Some(vf::submit_header(ticket, words, n))
        })
    }

    pub(super) fn staging(&mut self) -> &mut [u8] {
        self.staging.as_mut()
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
        let supported = match kind {
            f::DepthFormat::Float32 => true,
            f::DepthFormat::Unorm16 => queue.formats()?.depth16(),
            f::DepthFormat::Unorm24Stencil8 => queue.formats()?.stencil8(),
        };
        if !supported {
            return Err(Error::Unsupported.into());
        }
        self.start(queue)?;
        let info = SurfaceInfo {
            width,
            height,
            kind,
        };
        let bytes = info.depth_offset() + info.plane(true);
        let backing: Pages = Pool::reserve(memory, bytes.div_ceil(4096)).ok_or(Error::NoMemory)?;
        let Some((id, slot)) = self.surfaces.insert(owner, info, SURFACE_QUOTA) else {
            Pool::release(memory, backing);
            return Err(Error::NoMemory.into());
        };
        let address = backing.physical();
        self.backings[slot] = Some(backing);
        for depth in [false, true] {
            let id = vf::surface_resource(slot, depth);
            let at = if depth { info.depth_offset() } else { 0 };
            self.control(queue, Control::surface(slot, depth, width, height, kind))?;
            self.control(
                queue,
                Control::Attach {
                    id,
                    address: address + at as u64,
                    bytes: info.plane(depth) as u32,
                },
            )?;
            self.control(queue, Control::Link(id))?;
        }
        body(queue, &mut self.packet, &mut self.encoder, |e, out| {
            e.create_surface(out, slot, kind)
        })?;
        Ok(id)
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
        queue: Option<&mut Queue>,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Outcome<()> {
        let (slot, _) = self
            .surfaces
            .remove(owner, id)
            .ok_or(Error::InvalidHandle)?;
        let result = match queue {
            Some(queue) => (|| {
                body(queue, &mut self.packet, &mut self.encoder, |e, out| {
                    e.release_surface(out, slot)
                })?;
                for depth in [false, true] {
                    let r = vf::surface_resource(slot, depth);
                    for c in [Control::Unlink(r), Control::Detach(r), Control::Free(r)] {
                        self.control(queue, c)?;
                    }
                }
                Ok(())
            })(),
            None => Ok(()),
        };
        // A device fault resets the device before any backing is returned.
        if result.is_ok() {
            if let Some(backing) = self.backings[slot].take() {
                Pool::release(memory, backing);
            }
        }
        result.map_err(Fault::Device)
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
            body(queue, &mut self.packet, &mut self.encoder, |_, out| {
                Encoder::copy_color(out, src, rect, vf::CopyTarget::Surface(dst, x, y))
            })?;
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
        };
        let (id, slot) = self
            .textures
            .insert(owner, info, TEXTURES - 64)
            .ok_or(Error::NoMemory)?;
        let created = (|| {
            self.control(queue, Control::snapshot(slot, w, h))?;
            self.control(queue, Control::Link(vf::texture_resource(slot)))?;
            body(queue, &mut self.packet, &mut self.encoder, |_, out| {
                Encoder::copy_color(out, src, rect, vf::CopyTarget::Texture(slot))
            })
        })();
        if let Err(reason) = created {
            // run_frame resets all host resources on a device fault.
            self.textures.remove(owner, id);
            return Err(Fault::Device(reason));
        }
        Ok(id)
    }

    pub(super) fn create_texture(
        &mut self,
        queue: &mut Queue,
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
        self.start(queue)?;
        let info = TextureInfo {
            width: width as u16,
            height: height as u16,
            levels: levels as u16,
            words_per_texel: format.words() as u16,
        };
        let (id, slot) = self
            .textures
            .insert(owner, info, TEXTURES - 64)
            .ok_or(Error::NoMemory)?;
        let r = vf::texture_resource(slot);
        let created = (|| {
            self.control(queue, Control::texture(slot, width, height, levels, format))?;
            self.control(queue, Control::Link(r))?;
            body(queue, &mut self.packet, &mut self.encoder, |e, out| {
                if mip_filter {
                    e.enable_mip_filter(out)?;
                }
                e.create_view(out, slot, levels, format)
            })
        })();
        created?;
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
        let data = words(&self.staging, (stride * rows) as usize);
        queue.render_words(&mut self.packet, |ticket, words| {
            let n = {
                let mut out = Out::new(&mut words[8..]);
                let mut row = 0;
                for chunk in data.chunks((per_write * stride) as usize) {
                    Encoder::upload(&mut out, slot, level, width, stride, y + row, chunk)?;
                    row += chunk.len() as u32 / stride;
                }
                out.used()
            };
            Some(vf::submit_header(ticket, words, n))
        })?;
        self.uploads += 1;
        Ok(())
    }

    pub(super) fn release_texture(
        &mut self,
        queue: Option<&mut Queue>,
        owner: u32,
        id: u32,
    ) -> Outcome<()> {
        let (slot, _) = self
            .textures
            .remove(owner, id)
            .ok_or(Error::InvalidHandle)?;
        let Some(queue) = queue else {
            return Ok(());
        };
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
        let stream = words(&self.staging, count);
        // Reject the whole stream before the device sees any of it.
        for command in Decoder::for_surface(stream, w, h, info.kind).with_directional() {
            if let Command::State(s) = command?
                && s.texture != 0
            {
                for handle in [s.texture, s.second_texture] {
                    if handle != 0 {
                        self.textures
                            .find(owner, handle)
                            .ok_or(Error::InvalidHandle)?;
                    }
                }
            }
        }
        let mut commands = Decoder::for_surface(stream, w, h, info.kind)
            .with_directional()
            .map_while(Result::ok);
        let mut pending: Option<Command<'_>> = None;
        let textures = &self.textures;
        let encoder = &mut self.encoder;
        loop {
            let mut done = false;
            let mut stuck = false;
            queue.render_words(&mut self.packet, |ticket, words| {
                let n = {
                    let mut out = Out::new(&mut words[8..]);
                    encoder.begin(&mut out, slot, w, h)?;
                    let mut progress = false;
                    loop {
                        let Some(command) = pending.take().or_else(|| commands.next()) else {
                            done = true;
                            break;
                        };
                        let view = match command {
                            Command::State(s) if s.texture != 0 => {
                                let slot = |id| textures.find(owner, id).map(|(slot, _)| slot);
                                Some((slot(s.texture)?, slot(s.second_texture)))
                            }
                            _ => None,
                        };
                        match encoder.command(&mut out, &command, view) {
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
                    encoder.end(&mut out)?;
                    out.used()
                };
                Some(vf::submit_header(ticket, words, n))
            })?;
            self.packets += 1;
            if stuck {
                return Err(Fault::Device("frame command exceeds packet"));
            }
            if done {
                break;
            }
        }
        self.submits += 1;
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
        Ok(())
    }

    /// Release everything the owner holds. Without a queue the device has
    /// already been reset, so only guest memory remains to return.
    pub(super) fn retire(
        &mut self,
        mut queue: Option<&mut Queue>,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
    ) -> Result<usize, &'static str> {
        let mut count = 0;
        while let Some((_, id, _)) = self.textures.first(owner) {
            match self.release_texture(queue.as_deref_mut(), owner, id) {
                Err(Fault::Device(reason)) => return Err(reason),
                _ => count += 1,
            }
        }
        while let Some((_, id, _)) = self.surfaces.first(owner) {
            match self.release_surface(queue.as_deref_mut(), memory, owner, id) {
                Err(Fault::Device(reason)) => return Err(reason),
                _ => count += 1,
            }
        }
        Ok(count)
    }

    /// After a reset, return backings whose handles a failed release removed.
    pub(super) fn sweep(&mut self, memory: &mut PhysicalMemory<'_>) {
        for (slot, backing) in self.backings.iter_mut().enumerate() {
            if !self.surfaces.occupied(slot)
                && let Some(pages) = backing.take()
            {
                Pool::release(memory, pages);
            }
        }
    }
}
