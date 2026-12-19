//! Process-owned retained surfaces and textures (deados_abi::graphics::frame).
//! Client bytes reach the device only through the private staging copy or
//! a surface's own backing. A device fault ends every frame resource.
use super::{Pages, PhysicalMemory, Queue};
use deados_abi::graphics::frame as f;
use deados_kernel::graphics::{
    device::Error,
    frame::{Command, Decoder, Slot, Table},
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
    levels: u32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct SurfaceInfo {
    width: u32,
    height: u32,
}

impl SurfaceInfo {
    fn plane(self) -> usize {
        (self.width * self.height * 4) as usize
    }
    fn depth_offset(self) -> usize {
        self.plane().next_multiple_of(4096)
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
        Pool::release(memory, self.textures.into_slots().0);
        Pool::release(memory, self.staging);
        Pool::release(memory, self.packet);
    }

    fn control(&mut self, queue: &mut Queue, c: Control) -> Result<(), &'static str> {
        queue.render_words(&mut self.packet, |ticket, words| c.encode(ticket, words))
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
    ) -> Outcome<u32> {
        if !(1..=f::MAX_SIDE).contains(&width) || !(1..=f::MAX_SIDE).contains(&height) {
            return Err(Error::InvalidParameter.into());
        }
        self.start(queue)?;
        let info = SurfaceInfo { width, height };
        let bytes = info.depth_offset() + info.plane();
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
            self.control(queue, Control::surface(slot, depth, width, height))?;
            self.control(
                queue,
                Control::Attach {
                    id,
                    address: address + at as u64,
                    bytes: info.plane() as u32,
                },
            )?;
            self.control(queue, Control::Link(id))?;
        }
        body(queue, &mut self.packet, &mut self.encoder, |e, out| {
            e.create_surface(out, slot)
        })?;
        Ok(id)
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

    pub(super) fn create_texture(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        width: u32,
        height: u32,
        levels: u32,
    ) -> Outcome<u32> {
        let side = 1..=f::MAX_SIDE;
        if !side.contains(&width)
            || !side.contains(&height)
            || !(1..=width.max(height).ilog2() + 1).contains(&levels)
        {
            return Err(Error::InvalidParameter.into());
        }
        self.start(queue)?;
        let info = TextureInfo {
            width: width as u16,
            height: height as u16,
            levels,
        };
        let (id, slot) = self
            .textures
            .insert(owner, info, TEXTURES - 64)
            .ok_or(Error::NoMemory)?;
        let r = vf::texture_resource(slot);
        let created = (|| {
            self.control(queue, Control::texture(slot, width, height, levels))?;
            self.control(queue, Control::Link(r))?;
            body(queue, &mut self.packet, &mut self.encoder, |e, out| {
                e.create_view(out, slot, levels)
            })
        })();
        created?;
        Ok(id)
    }

    /// Size of one level in texels and the number of rows per staged chunk.
    pub(super) fn texture_level(
        &self,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Outcome<(u32, u32, u32)> {
        let (_, t) = self.textures.find(owner, id).ok_or(Error::InvalidHandle)?;
        if level >= t.levels {
            return Err(Error::InvalidParameter.into());
        }
        let w = (u32::from(t.width) >> level).max(1);
        let h = (u32::from(t.height) >> level).max(1);
        // Three inline writes per packet, each under the command limit.
        let rows = (UPLOAD_WORDS as u32 / w).max(1) * 3;
        Ok((w, h, rows.min(h)))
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
        let (slot, _) = self.textures.find(owner, id).ok_or(Error::InvalidHandle)?;
        let (w, h, _) = self.texture_level(owner, id, level)?;
        if y.checked_add(rows).is_none_or(|end| end > h) {
            return Err(Error::InvalidParameter.into());
        }
        let per_write = (UPLOAD_WORDS as u32 / w).max(1);
        let data = words(&self.staging, (w * rows) as usize);
        queue.render_words(&mut self.packet, |ticket, words| {
            let n = {
                let mut out = Out::new(&mut words[8..]);
                let mut row = 0;
                for chunk in data.chunks((per_write * w) as usize) {
                    Encoder::upload(&mut out, slot, level, w, y + row, chunk)?;
                    row += chunk.len() as u32 / w;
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
        for command in Decoder::new(stream, w, h) {
            if let Command::State(s) = command?
                && s.texture != 0
            {
                self.textures
                    .find(owner, s.texture)
                    .ok_or(Error::InvalidHandle)?;
            }
        }
        let mut commands = Decoder::new(stream, w, h).map_while(Result::ok);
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
                                textures.find(owner, s.texture).map(|(slot, _)| slot)
                            }
                            _ => None,
                        };
                        match encoder.command(&mut out, &command, view) {
                            Some(n) => {
                                progress = true;
                                if let Command::Triangles(data) = command
                                    && n < data.len()
                                {
                                    pending = Some(Command::Triangles(&data[n..]));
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
        Ok(&mut backing.as_mut()[offset..offset + info.plane()])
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
