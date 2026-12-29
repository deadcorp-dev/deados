//! Private scratch for one VirGL context. Only an idle renderer
//! may expose readback bytes. Reset precedes return of all device loans.
use super::profile::{Stage, Start};
use super::{Error, Pages, PhysicalMemory, Queue, Region, Serial};
use core::fmt::Write;
use deados_kernel::graphics::{
    memory::{Pool, gpu::Backing},
    present::CursorMask,
    virtio::frames::{Action, Frame, Frames, Presentation},
    virtio::virgl::{
        self, Op, PACKET, PLANE, Readback, Resource::*, Snapshot, TEXTURE_BYTES, Texture,
    },
};

// Private CPU pages: vertex/UV streams, captured image and the exact
// contents of the resident texture. No hash or client pointer is trusted.
use deados_abi::graphics::{
    TRIANGLE_GROUP_WORDS, TRIANGLE_GROUPS, TRIANGLE_MULTI_WORDS, TRIANGLE_VERTICES,
    triangle_group_words,
};
const STREAMS: usize =
    (TRIANGLE_VERTICES * 40 + TRIANGLE_GROUPS * TRIANGLE_MULTI_WORDS * 4).next_multiple_of(4096);
const INPUT: usize = (STREAMS + (1 + virgl::SLOTS) * TEXTURE_BYTES).next_multiple_of(4096);

struct GeometryPages(Pages);

impl AsMut<[u32]> for GeometryPages {
    fn as_mut(&mut self) -> &mut [u32] {
        let bytes = self.0.as_mut();
        // SAFETY: a private, page-aligned run of initialized CPU storage.
        // No device references these pages. Every u32 bit pattern is valid.
        unsafe { core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast(), bytes.len() / 4) }
    }
}

#[derive(Default)]
struct Motion {
    queue: virgl::CursorQueue,
    start: Start,
    requests: u64,
    overlaps: u64,
    covered: u64,
    submitted: u64,
    retired: u64,
    waits: u64,
    uploads: u64,
    erased: u64,
}

pub(super) struct Renderer {
    pub(super) target: virgl::Target,
    continued: bool,
    frames: Frames,
    front: usize,
    overlaps: u64,
    submitted: u64,
    retired: u64,
    draw_waits: u64,
    flush_waits: u64,
    packets: [Pages; 2],
    geometry: virgl::Geometry<GeometryPages>,
    output: Pages,
    snapshot: Option<(Snapshot, Pages)>,
    input: Pages,
    draws: u64,
    read_bytes: u64,
    presents: u64,
    masked: u64,
    motion: Motion,
    restores: u64,
    composed: u64,
    texture: Option<Texture>,
    image: Option<(u32, u32)>,
    images: virgl::ImageHandles,
    image_draws: u64,
    captured_pixels: u64,
    sampled_bytes: u64,
    group_words: usize,
    buffer: Option<(u32, u32)>,
    resident: [Option<Texture>; virgl::SLOTS],
    // Most recently used slot first. Each slot has a fixed view and resource ID.
    order: [usize; virgl::SLOTS],
    mip_draws: u64,
    uploads: u64,
    samples: u64,
}

impl Renderer {
    pub(super) fn allocate(memory: &mut PhysicalMemory<'_>) -> Option<Self> {
        let packet = Pool::reserve(memory, PACKET / 4096)?;
        let Some(input) = Pool::reserve(memory, INPUT / 4096) else {
            Pool::release(memory, packet);
            return None;
        };
        let Some(output) = Pool::reserve(memory, PLANE * 3 / 4096) else {
            Pool::release(memory, input);
            Pool::release(memory, packet);
            return None;
        };
        let Some(mirror) = Pool::reserve(memory, virgl::GEOMETRY_BYTES / 4096) else {
            Pool::release(memory, output);
            Pool::release(memory, input);
            Pool::release(memory, packet);
            return None;
        };
        let Some(second) = Pool::reserve(memory, PACKET / 4096) else {
            Pool::release(memory, mirror);
            Pool::release(memory, output);
            Pool::release(memory, input);
            Pool::release(memory, packet);
            return None;
        };
        Some(Self {
            target: virgl::Target::default(),
            continued: false,
            frames: Frames::default(),
            front: 0,
            overlaps: 0,
            submitted: 0,
            retired: 0,
            draw_waits: 0,
            flush_waits: 0,
            packets: [packet, second],
            geometry: virgl::Geometry::new(GeometryPages(mirror)),
            input,
            output,
            snapshot: None,
            draws: 0,
            read_bytes: 0,
            presents: 0,
            masked: 0,
            motion: Motion::default(),
            restores: 0,
            composed: 0,
            texture: None,
            image: None,
            images: Default::default(),
            image_draws: 0,
            captured_pixels: 0,
            sampled_bytes: 0,
            group_words: 0,
            buffer: None,
            resident: [None; virgl::SLOTS],
            order: core::array::from_fn(|i| i),
            mip_draws: 0,
            uploads: 0,
            samples: 0,
        })
    }

    pub(super) fn last_handle(&self) -> u32 {
        self.geometry.last_handle().max(self.images.last_handle())
    }

    pub(super) fn resume_after(&mut self, serial: u32) {
        self.geometry.resume_after(serial);
        self.images.resume_after(serial);
    }

    pub(super) fn release(self, memory: &mut PhysicalMemory<'_>) {
        let before = memory.statistics().free_pages;
        Pool::release(memory, self.geometry.into_storage().0);
        for packet in self.packets {
            Pool::release(memory, packet);
        }
        Pool::release(memory, self.input);
        Pool::release(memory, self.output);
        let mut bytes = 2 * PACKET + INPUT + 3 * PLANE + virgl::GEOMETRY_BYTES;
        if let Some((extent, pages)) = self.snapshot {
            bytes += extent.bytes().next_multiple_of(4096);
            Pool::release(memory, pages);
        }
        assert_eq!(
            memory.statistics().free_pages - before,
            bytes / 4096,
            "VirGL loans"
        );
    }

    pub(super) fn start(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        let addr = self.output.physical();
        for op in [
            Op::Context,
            Op::Create(Color),
            Op::Backing(Color, addr),
            Op::Link(Color),
            Op::Create(Depth),
            Op::Backing(Depth, addr + PLANE as u64),
            Op::Link(Depth),
            Op::Create(SecondColor),
            Op::Backing(SecondColor, addr + 2 * PLANE as u64),
            Op::Link(SecondColor),
            Op::Create(SecondDepth),
            Op::Link(SecondDepth),
            Op::Create(Vertices),
            Op::Link(Vertices),
            Op::Create(CursorVertices),
            Op::Link(CursorVertices),
            Op::Create(Indices),
            Op::Link(Indices),
            Op::Pipeline,
        ] {
            queue.render(op, &mut self.packets)?;
        }
        // A nearer red triangle occludes a later green one. Sampling both
        // sides of the diagonal checks orientation, clear and depth readback.
        const ONE: u32 = 0x3f800000;
        const NEG: u32 = 0xbf800000;
        let mut vertices = [0u32; 48];
        for (i, v) in vertices.chunks_exact_mut(8).enumerate() {
            v[0] = if i % 3 == 1 { ONE } else { NEG };
            v[1] = if i % 3 == 2 { ONE } else { NEG };
            v[2] = if i < 3 { 0 } else { 0x3f000000 };
            v[3] = ONE;
            v[4 + i / 3] = ONE;
            v[7] = ONE;
        }
        self.geometry.draw(&vertices, None, None, |op| {
            queue.render(op, &mut self.packets)
        })?;
        // Verify a packed, non-square transfer before enabling application draws.
        let rect = Readback::new(449, 450).unwrap();
        self.read(queue, rect)?;
        let sample = |x: usize, y: usize| {
            let at = (y * 449 + x) * 4;
            let word = |offset| {
                u32::from_le_bytes(self.output.as_ref()[offset..offset + 4].try_into().unwrap())
            };
            (word(at), word(at + PLANE))
        };
        let inside = sample(64, 64);
        let outside = sample(448, 448);
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL probe inside={inside:x?} outside={outside:x?}"
        );
        if inside != (0xffff0000, 0x3f000000) || outside != (0, ONE) {
            return Err("color/depth mismatch");
        }
        self.probe_indices(queue)?;
        self.probe_lighting(queue)?;
        self.probe_texture(queue, &vertices[..24])?;
        self.geometry.stats = Default::default();
        Ok(())
    }

    fn probe_indices(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        // Sample inside the second triangle. Cycle through more colors
        // than resident vertex ranges, then reuse the last one.
        let mut quad = [0; 48];
        let one = 0x3f800000;
        let neg = 0xbf800000;
        for (v, corner) in quad.chunks_exact_mut(8).zip([0, 1, 2, 0, 2, 3]) {
            v[0] = if matches!(corner, 1 | 2) { one } else { neg };
            v[1] = if corner >= 2 { one } else { neg };
            v[3] = one;
            v[7] = one;
        }
        let rect = Readback::new(1, 3).unwrap();
        for [r, g, b] in [
            [0, 0, 255],
            [0, 255, 0],
            [255, 0, 0],
            [0, 255, 255],
            [255, 0, 255],
            [255, 0, 255],
        ] {
            let color = [r, g, b].map(|c| if c == 255 { one } else { 0 });
            for v in quad.chunks_exact_mut(8) {
                v[4..7].copy_from_slice(&color);
            }
            self.geometry
                .draw(&quad, None, None, |op| queue.render(op, &mut self.packets))?;
            self.output.as_mut()[..12].fill(0);
            queue.render(Op::Read(Color, rect), &mut self.packets)?;
            if self.output.as_ref()[8..12] != [b, g, r, 255] {
                return Err("indexed quad mismatch");
            }
        }
        let stats = self.geometry.stats;
        if stats.indexed != 6 || stats.index_hits != 5 || stats.vertex_hits != 1 {
            return Err("geometry residency");
        }
        Ok(())
    }

    // Two indexed groups share an edge but use opposite corners, different
    // translations and materials. Rotate +X normals to +Z and normalize.
    fn probe_scene() -> ([u32; 48], [u32; 2 * TRIANGLE_GROUP_WORDS]) {
        const ONE: u32 = 0x3f800000;
        const NEG: u32 = 0xbf800000;
        const HALF: u32 = 0x3f000000;
        let mut data = [0; 48];
        for (i, v) in data.chunks_exact_mut(8).enumerate() {
            v[0] = if i % 3 == 1 { ONE } else { NEG };
            v[1] = if i % 3 == 2 { ONE } else { NEG };
            v[3] = ONE;
            if i >= 3 {
                v[0] ^= 1 << 31;
                v[1] ^= 1 << 31;
            }
            v[4] = 0x40000000; // 2.0
        }
        let mut groups = [0; 2 * TRIANGLE_GROUP_WORDS];
        for (i, g) in groups.chunks_exact_mut(TRIANGLE_GROUP_WORDS).enumerate() {
            g[0] = (3 * i + 3) as u32;
            g[1] = HALF;
            g[4] = if i == 0 { 0xbf000000 } else { HALF };
            for j in [6, 11, 16, 22, 25, 31, 36] {
                g[j] = ONE;
            }
            g[19] = NEG;
            g[37 + i] = HALF;
            g[35] = ONE;
        }
        (data, groups)
    }

    fn probe_lighting(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        let (data, groups) = Self::probe_scene();
        let rect = Readback::new(8, 8).unwrap();
        let light = virgl::Lighting {
            groups: &groups,
            rect,
        };
        self.geometry
            .draw_with_lighting(&data, None, None, Some(light), |op| {
                queue.render(op, &mut self.packets)
            })?;
        self.output.as_mut()[..256].fill(0);
        queue.render(Op::Read(Color, rect), &mut self.packets)?;
        let pixel = |x: usize, y: usize| {
            let at = (y * 8 + x) * 4;
            &self.output.as_ref()[at..at + 4]
        };
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL lighting probe left={:?} right={:?} outside={:?}",
            pixel(0, 7),
            pixel(7, 0),
            pixel(4, 7)
        );
        if !matches!(pixel(0, 7), [255, 0, 127..=128, 255])
            || !matches!(pixel(7, 0), [255, 127..=128, 0, 255])
            || pixel(4, 7) != [0; 4]
        {
            return Err("vertex lighting mismatch");
        }
        Ok(())
    }

    // Sample past the right edge, then replace just that texel. Distinct
    // channels catch RGBA/BGRA swaps that a grayscale texture would hide.
    fn probe_texture(&mut self, queue: &mut Queue, triangle: &[u32]) -> Result<(), &'static str> {
        let t = Texture::decode(0x0102 | deados_abi::graphics::TEXTURE_EDGE_S).unwrap();
        let mut data = [0; 30];
        data[..24].copy_from_slice(triangle);
        for v in data[..24].chunks_exact_mut(8) {
            v[4..].fill(0x3f800000);
        }
        for uv in data[24..].chunks_exact_mut(2) {
            uv[0] = 0x3fa00000; // 1.25
        }
        let rect = Readback::new(1, 1).unwrap();
        // Fill four slots, refresh the first, evict the second, then
        // request each again. The first must hit and the second must miss.
        for r in [32, 64, 96, 128, 32, 160, 32, 64] {
            let (g, b) = (48, 192);
            self.input.as_mut()[STREAMS..STREAMS + 8]
                .copy_from_slice(&[0, 0, 0, 255, r, g, b, 255]);
            let placed = self.bind_image(queue, t)?;
            self.geometry.draw(&data, Some(placed), None, |op| {
                queue.render(op, &mut self.packets)
            })?;
            self.output.as_mut()[..4].fill(0);
            queue.render(Op::Read(Color, rect), &mut self.packets)?;
            if self.output.as_ref()[..4] != [b, g, r, 255] {
                return Err("texture mismatch");
            }
        }
        if self.uploads != 6 {
            return Err("texture residency");
        }
        // Replace a two-texel slot with a 2x2 chain. One UV unit per
        // screen pixel forces level one. Changing only that level must
        // invalidate the cached contents even though the base matches.
        let mip = Texture::decode(0x0202 | deados_abi::graphics::TEXTURE_MIP_NEAREST).unwrap();
        data[24..].copy_from_slice(&[0, 0, 0x44000000, 0, 0, 0x44000000]);
        self.input.as_mut()[STREAMS..STREAMS + 16].fill(0);
        for red in [128, 64] {
            self.input.as_mut()[STREAMS + 16..STREAMS + 20].copy_from_slice(&[red, 32, 96, 255]);
            let placed = self.bind_image(queue, mip)?;
            self.geometry.draw(&data, Some(placed), None, |op| {
                queue.render(op, &mut self.packets)
            })?;
            self.output.as_mut()[..4].fill(0);
            queue.render(Op::Read(Color, rect), &mut self.packets)?;
            if self.output.as_ref()[..4] != [96, 32, red, 255] {
                return Err("mip level mismatch");
            }
        }
        // Pin the last mip chain, cycle more pointer uploads than there
        // are slots, then draw from the handle with unrelated input bytes.
        let id = self.register_image(queue, 1, mip)?;
        for red in 1..=virgl::SLOTS + 1 {
            self.input.as_mut()[STREAMS + 16] = red as u8;
            self.bind_image(queue, mip)?;
        }
        let placed = self
            .images
            .resolve(1, id, mip)
            .ok_or("missing mip handle")?;
        self.geometry.draw(&data, Some(placed), None, |op| {
            queue.render(op, &mut self.packets)
        })?;
        self.output.as_mut()[..4].fill(0);
        queue.render(Op::Read(Color, rect), &mut self.packets)?;
        if self.output.as_ref()[..4] != [96, 32, 64, 255] || self.release_image(1, Some(id)) != 1 {
            return Err("retained mip mismatch");
        }
        self.images = Default::default();
        self.captured_pixels = 0;
        self.drop_images(queue)?;
        self.uploads = 0;
        Ok(())
    }

    fn read(&mut self, queue: &mut Queue, rect: Readback) -> Result<(), &'static str> {
        for r in [Color, Depth] {
            let start = Start::now();
            queue.render(Op::Read(r, rect), &mut self.packets)?;
            queue.profile.record(
                if r == Color {
                    Stage::Color
                } else {
                    Stage::Depth
                },
                start,
            );
        }
        Ok(())
    }

    pub(super) fn can_register(&self, owner: u32) -> bool {
        self.geometry.can_register(owner)
    }

    pub(super) fn geometry_input(
        &mut self,
        count: usize,
        textured: bool,
    ) -> Option<(&mut [u8], &mut [u8])> {
        if count == 0 || count % 3 != 0 || count > TRIANGLE_VERTICES {
            return None;
        }
        let (v, rest) = self.input.as_mut().split_at_mut(count * 32);
        Some((v, &mut rest[..if textured { count * 8 } else { 0 }]))
    }

    pub(super) fn register(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        count: usize,
        textured: bool,
    ) -> Result<Option<u32>, &'static str> {
        let (words, _) = Self::words(&self.input, count, textured, 0).ok_or("geometry input")?;
        self.geometry.register(owner, words, textured, |op| {
            queue.render(op, &mut self.packets)
        })
    }

    pub(super) fn release_geometry(&mut self, owner: u32, id: Option<u32>) -> usize {
        self.geometry.release(owner, id)
    }

    pub(super) fn image_input(&mut self, owner: u32, t: Texture) -> Option<&mut [u8]> {
        if !self.images.available(owner) {
            return None;
        }
        Some(&mut self.input.as_mut()[STREAMS..STREAMS + t.bytes()])
    }

    pub(super) fn register_image(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        t: Texture,
    ) -> Result<u32, &'static str> {
        let placed = self.bind_image(queue, t)?;
        let id = self.images.publish(owner, placed).ok_or("image quota")?;
        self.captured_pixels += t.bytes() as u64;
        Ok(id)
    }

    pub(super) fn release_image(&mut self, owner: u32, id: Option<u32>) -> usize {
        self.images.release(owner, id)
    }

    pub(super) fn input(
        &mut self,
        count: usize,
        texture: Option<Texture>,
        groups: usize,
        buffer: Option<(u32, u32)>,
        image: Option<(u32, u32)>,
    ) -> Option<(&mut [u8], &mut [u8], &mut [u8], &mut [u8])> {
        self.group_words = triangle_group_words(groups)?;
        if count == 0 || count % 3 != 0 || count > deados_abi::graphics::TRIANGLE_VERTICES {
            return None;
        }
        if let Some((owner, id)) = buffer
            && (groups == 0 || !self.geometry.contains(owner, id, count, texture.is_some()))
        {
            return None;
        }
        if let Some((owner, id)) = image {
            self.images.resolve(owner, id, texture?)?;
        }
        self.image = image;
        self.buffer = buffer;
        self.texture = texture;
        let count = if buffer.is_some() { 0 } else { count };
        let (streams, images) = self.input.as_mut().split_at_mut(STREAMS);
        let (vertices, rest) = streams.split_at_mut(count * 32);
        let uv = if texture.is_some() { count * 8 } else { 0 };
        let (uv, rest) = rest.split_at_mut(uv);
        Some((
            vertices,
            uv,
            &mut rest[..self.group_words * 4],
            &mut images[..if image.is_some() {
                0
            } else {
                texture.map_or(0, Texture::bytes)
            }],
        ))
    }

    fn words(
        input: &Pages,
        count: usize,
        textured: bool,
        group_words: usize,
    ) -> Option<(&[u32], &[u32])> {
        let n = count.checked_mul(if textured { 40 } else { 32 })?;
        let data = input.as_ref()[..STREAMS].get(..n.checked_add(group_words * 4)?)?;
        // SAFETY: private page-aligned storage containing complete words.
        let words: &[u32] =
            unsafe { core::slice::from_raw_parts(data.as_ptr().cast(), data.len() / 4) };
        Some(words.split_at(n / 4))
    }

    pub(super) fn valid(&self, count: usize) -> bool {
        if self.buffer.is_some() {
            return Self::words(&self.input, 0, false, self.group_words)
                .is_some_and(|(_, groups)| virgl::valid_groups(count, groups));
        }
        Self::words(&self.input, count, self.texture.is_some(), self.group_words).is_some_and(
            |(words, groups)| {
                let (vertices, uv) = words.split_at(count * 8);
                virgl::valid_uv(uv)
                    && if groups.is_empty() {
                        virgl::valid(vertices)
                    } else {
                        virgl::valid_objects(vertices, groups)
                    }
            },
        )
    }

    fn drop_image(&mut self, queue: &mut Queue, slot: usize) -> Result<(), &'static str> {
        if let Some(t) = self.resident[slot] {
            let r = t.resource();
            for op in [Op::DropView(t), Op::Unlink(r), Op::Free(r)] {
                queue.render(op, &mut self.packets)?;
            }
            self.resident[slot] = None;
        }
        Ok(())
    }

    fn drop_images(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        for slot in 0..virgl::SLOTS {
            self.drop_image(queue, slot)?;
        }
        Ok(())
    }

    fn bind_image(&mut self, queue: &mut Queue, t: Texture) -> Result<Texture, &'static str> {
        let n = t.bytes();
        let (image, copies) = self.input.as_ref()[STREAMS..].split_at(TEXTURE_BYTES);
        let hit = self.order.iter().position(|&slot| {
            let start = slot * TEXTURE_BYTES;
            self.resident[slot].is_some_and(|old| t.same_size(old))
                && image[..n] == copies[start..start + n]
        });
        let index = hit
            .or_else(|| self.images.victim(&self.order))
            .ok_or("no writable image")?;
        let slot = self.order[index];
        let t = t.placed(slot).ok_or("texture slot")?;
        if hit.is_none() {
            if !self.resident[slot].is_some_and(|old| t.same_size(old)) {
                self.drop_image(queue, slot)?;
                for op in [
                    Op::CreateImage(t),
                    Op::Link(t.resource()),
                    Op::CreateView(t),
                ] {
                    queue.render(op, &mut self.packets)?;
                }
            }
            let (image, copies) = self.input.as_mut()[STREAMS..].split_at_mut(TEXTURE_BYTES);
            let mut offset = 0;
            for (level, (width, height)) in t.levels().enumerate() {
                let stride = width as usize * 4;
                let end = offset + stride * height as usize;
                // Inline writes carry whole rows and have a 16-bit word count.
                let chunk = virgl::CHUNK_BYTES / stride * stride;
                let mut y = 0;
                for data in image[offset..end].chunks(chunk) {
                    queue.render(Op::Upload(t, level as u32, y, data), &mut self.packets)?;
                    y += (data.len() / stride) as u32;
                }
                offset = end;
            }
            // Publish only after all level writes have retired. Any queue
            // failure disables submission until the device has been reset.
            let start = slot * TEXTURE_BYTES;
            copies[start..start + n].copy_from_slice(&image[..n]);
            self.resident[slot] = Some(t);
            self.uploads += 1;
        }
        self.order[..=index].rotate_right(1);
        Ok(t)
    }

    fn submit(
        &mut self,
        queue: &mut Queue,
        count: usize,
        rect: Readback,
        target: Option<Frame>,
    ) -> Result<(), &'static str> {
        // Includes ordinary readbacks, direct presentation and composition
        // of a staged paint. All can replace the primary framebuffer.
        self.target.invalidate();
        let texture = if let Some((owner, id)) = self.image {
            Some(
                self.images
                    .resolve(owner, id, self.texture.ok_or("image format")?)
                    .ok_or("image handle")?,
            )
        } else {
            self.texture
                .map(|t| self.bind_image(queue, t))
                .transpose()?
        };
        let n = if self.buffer.is_some() { 0 } else { count };
        let (words, groups) = Self::words(&self.input, n, self.texture.is_some(), self.group_words)
            .ok_or("vertex count")?;
        let lighting = (!groups.is_empty()).then_some(virgl::Lighting { groups, rect });
        if let Some((owner, id)) = self.buffer {
            // Resident streams leave room for every cursor point.
            // Combine the first blit to avoid another fence and poll.
            self.geometry.draw_buffer(
                owner,
                id,
                texture,
                target.as_ref().filter(|_| self.frames.is_empty()),
                lighting.ok_or("missing lighting")?,
                |op| {
                    if let Some(frame) = target {
                        // An overlapping draw cannot blit until its predecessor
                        // has flushed. Only immutable ranges can cross frames.
                        let slot = self.frames.next_slot().ok_or("no frame slot")?;
                        let op = match (slot, op) {
                            (1, Op::Draw(draw)) => Op::SecondDraw(draw),
                            (0, op) => op,
                            _ => return Err("unexpected frame operation"),
                        };
                        queue.submit_render(slot, op, &mut self.packets)?;
                        queue.profile.submitted(slot);
                        self.frames.push(frame)?;
                        if self.frames.cursor_slot().is_some() {
                            self.motion.overlaps += 1;
                        } else {
                            self.overlaps += u64::from(self.frames.len() == 2);
                        }
                        self.submitted += 1;
                        Ok(())
                    } else {
                        queue.render(op, &mut self.packets)
                    }
                },
            )?;
        } else {
            // Inline vertices can fill the packet. Issue masked blits
            // separately after this synchronous draw has retired.
            let combined = target
                .filter(|f| f.mask.is_none())
                .map(|f| (f.dst, f.screen));
            self.geometry
                .draw_with_lighting(words, texture, combined, lighting, |op| {
                    queue.render(op, &mut self.packets)
                })?;
            if let Some(frame) = target
                && frame.mask.is_some()
            {
                queue.render(
                    Op::Blit(Color, frame.dst, frame.screen, frame.mask.as_ref()),
                    &mut self.packets,
                )?;
            }
        }
        if let Some(t) = texture {
            self.sampled_bytes += t.bytes() as u64;
            if self.image.is_some() {
                self.image_draws += 1;
            } else {
                self.captured_pixels += t.bytes() as u64;
            }
            self.samples += 1;
            self.mip_draws += u64::from(t.mipmapped());
        }
        Ok(())
    }

    pub(super) fn stage(
        &mut self,
        queue: &mut Queue,
        owner: u32,
        previous: u32,
        count: usize,
        rect: Readback,
        background: [u32; 3],
        frame: Option<&Frame>,
    ) -> Result<Option<u32>, &'static str> {
        let (words, _) = Self::words(&self.input, count, false, 0).ok_or("vertex count")?;
        let ticket = self.target.stage(owner, previous, rect, |resume| {
            self.geometry
                .stage(words, (!resume).then_some(background), frame, |op| {
                    queue.render(op, &mut self.packets)
                })?;
            if let Some(f) = frame {
                Self::flush_swap(queue, f.dst, f.screen)?;
            }
            Ok(())
        })?;
        if ticket.is_some()
            && let Some(f) = frame
        {
            self.published_swap(f.mask.is_some());
        }
        if previous != 0 && ticket.is_some() && !self.continued {
            self.continued = true;
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL continued vertices={count} color and depth retained"
            );
        }
        Ok(ticket)
    }

    pub(super) fn draw(
        &mut self,
        queue: &mut Queue,
        count: Option<usize>,
        rect: Readback,
    ) -> Result<[&[u8]; 2], &'static str> {
        // No previous client's samples survive a short or missing transfer.
        let bytes = rect.plane_bytes();
        let clear = Start::now();
        let (color, depth) = self.output.as_mut().split_at_mut(PLANE);
        color[..bytes].fill(0);
        depth[..bytes].fill(0xff); // NaN forces software replay on incomplete depth.
        queue.profile.record(Stage::Clear, clear);
        // None reads a previously fenced target after consuming its ticket.
        if let Some(n) = count {
            self.submit(queue, n, rect, None)?;
        }
        self.read(queue, rect)?;
        self.draws += 1;
        self.read_bytes += (bytes * 2) as u64;
        if self.draws == 1
            && let Some(count) = count
        {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL application draw vertices={count} color and depth fenced"
            );
        }
        let (color, depth) = self.output.as_ref().split_at(PLANE);
        Ok([&color[..bytes], &depth[..bytes]])
    }

    pub(super) fn link_screen(
        &mut self,
        queue: &mut Queue,
        screen: Region,
    ) -> Result<(), &'static str> {
        queue.render(Op::Scanout(true), &mut self.packets)?;
        queue.render(Op::CursorSurface(true), &mut self.packets)?;
        // Before the first desktop transfer and scanout bind, exercise
        // both chains without polling between submissions. The third and
        // fourth draws must each wait for just one slot to become free.
        let (data, mut groups) = Self::probe_scene();
        let id = self
            .geometry
            .register(1, &data, false, |op| queue.render(op, &mut self.packets))?
            .ok_or("frame probe geometry")?;
        let dst = Region::full(8, 8);
        for i in 0..4 {
            if i == 2 {
                groups[35] = 0;
            }
            if i == 3 {
                groups.swap(37, 38);
            }
            let (_, _, bytes, _) = self
                .input(6, None, 2, Some((1, id)), None)
                .ok_or("frame probe input")?;
            for (out, word) in bytes.chunks_exact_mut(4).zip(groups) {
                out.copy_from_slice(&word.to_le_bytes());
            }
            self.present(queue, 6, dst, screen, None)?;
        }
        // The last two frames still own their packets. Only the final
        // destination of this pair may be submitted after they retire.
        let mut a = CursorMask::default();
        a.rows[0] = 1;
        let b = CursorMask { x: 2, ..a };
        self.move_cursor(queue, dst, screen, None, Some(&a))?;
        self.move_cursor(queue, dst, screen, Some(&a), Some(&b))?;
        if self.motion.submitted != 0
            || self.motion.queue.is_empty()
            || self.frames.cursor_slot().is_some()
        {
            return Err("cursor passed frame");
        }
        self.service(queue, true)?;
        // Do not poll between moves. The first draw must keep its
        // packet until the flush, with just one pending erase behind it.
        self.move_cursor(queue, dst, screen, Some(&b), Some(&a))?;
        self.move_cursor(queue, dst, screen, Some(&a), Some(&b))?;
        self.move_cursor(queue, dst, screen, Some(&b), None)?;
        if self.motion.submitted != 2
            || self.motion.queue.is_empty()
            || self.frames.cursor_slot() != Some(self.front)
        {
            return Err("cursor packet reuse");
        }
        self.service(queue, true)?;
        let m = &self.motion;
        if m.retired != 3 || m.uploads != 2 || m.erased != 2 || !m.queue.is_empty() {
            return Err("cursor retirement");
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL motion probe requests={} retired={} uploads={} erased={}",
            m.requests,
            m.retired,
            m.uploads,
            m.erased
        );
        // Submit a private draw before polling the cursor, then repeat
        // on the other color after submitting its flush. The full frame
        // supersedes the pending erase and still follows the first move.
        for slot in 0..2 {
            groups.swap(37, 38);
            let (_, _, bytes, _) = self
                .input(6, None, 2, Some((1, id)), None)
                .ok_or("overlap probe input")?;
            for (out, word) in bytes.chunks_exact_mut(4).zip(groups) {
                out.copy_from_slice(&word.to_le_bytes());
            }
            self.move_cursor(queue, dst, screen, None, Some(&a))?;
            if slot == 1 {
                self.advance(queue, true)?;
            }
            self.move_cursor(queue, dst, screen, Some(&a), None)?;
            self.present(queue, 6, dst, screen, None)?;
            if self.frames.cursor_slot() != Some(slot ^ 1)
                || self.frames.flushing(slot ^ 1) != (slot == 1)
                || self.frames.len() != 2
                || !self.motion.queue.is_empty()
            {
                return Err("cursor overlap ordering");
            }
            self.service(queue, true)?;
            if self.front != slot {
                return Err("cursor overlap target");
            }
        }
        let m = &self.motion;
        if m.overlaps != 2 || m.covered != 2 || m.retired != 5 {
            return Err("cursor overlap probe");
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL overlap probe draws={} covered={} retired={}",
            m.overlaps,
            m.covered,
            m.retired
        );
        self.motion = Motion::default();
        queue.cursor = Default::default();
        let rect = Readback::new(8, 8).unwrap();
        let at = 7 * 8 * 4;
        let mut pixels = [[0u8; 4]; 2];
        for (slot, pixel) in pixels.iter_mut().enumerate() {
            pixel.copy_from_slice(&self.read_color(queue, rect, slot)?[at..at + 4]);
        }
        if self.front != 1
            || self.overlaps != 3
            || self.retired != 6
            || !matches!(pixels, [[0, 0, 127..=128, 255], [0, 127..=128, 0, 255]])
            || self.geometry.release(1, Some(id)) != 1
        {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL frame mismatch {pixels:?}"
            );
            return Err("frame probe");
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL frame probe overlaps={} retired={} front={} pixels={pixels:?}",
            self.overlaps,
            self.retired,
            self.front
        );
        self.geometry.stats = Default::default();
        self.buffer = None;
        self.group_words = 0;
        self.front = 0;
        self.submitted = 0;
        self.retired = 0;
        self.overlaps = 0;
        self.presents = 0;
        self.draw_waits = 0;
        self.flush_waits = 0;
        queue.profile = Default::default();
        Ok(())
    }

    pub(super) fn present(
        &mut self,
        queue: &mut Queue,
        count: usize,
        dst: Region,
        screen: Region,
        mask: Option<CursorMask>,
    ) -> Result<(), &'static str> {
        let rect = Readback::new(dst.width, dst.height).ok_or("client bounds")?;
        let frame = Frame {
            count,
            dst,
            screen,
            mask,
        };
        // Inline data may rewrite resident ranges. A registered draw
        // can use the other packet and private color during a cursor
        // update. Its blit will still follow the cursor flush.
        if self.buffer.is_none()
            || (self.texture.is_some() && self.image.is_none())
            || (!self.motion.queue.is_empty() && !self.motion.queue.covered_by(&frame))
        {
            self.service(queue, true)?;
        }
        while self.frames.next_slot().is_none() {
            self.advance(queue, true)?;
        }
        self.submit(queue, count, rect, Some(frame))?;
        self.motion.covered += u64::from(self.motion.queue.published(&frame));
        self.masked += u64::from(mask.is_some());
        if self.frames.is_empty() {
            queue.send(super::Command::Flush(dst), screen.width, screen.height)?;
            self.front = 0;
            self.presented(count, dst);
        }
        Ok(())
    }

    // The primary color is already fenced. Keep it as the source for
    // cursor erasure and later desktop restoration until the next barrier.
    pub(super) fn publish(
        &mut self,
        queue: &mut Queue,
        dst: Region,
        screen: Region,
        mask: Option<CursorMask>,
    ) -> Result<(), &'static str> {
        let start = Start::now();
        queue.render(
            Op::Blit(Color, dst, screen, mask.as_ref()),
            &mut self.packets,
        )?;
        queue.profile.record(Stage::SwapBlit, start);
        Self::flush_swap(queue, dst, screen)?;
        self.published_swap(mask.is_some());
        Ok(())
    }

    pub(super) fn frame_color_ready(&self, dst: Region) -> bool {
        Snapshot::resource(dst) == SecondColor || self.snapshot.is_some()
    }

    /// Reserve once, on the first frame that cannot use the secondary
    /// draw target. The screen extent is fixed for the device lifetime.
    pub(super) fn reserve_snapshot(
        &self,
        memory: &mut PhysicalMemory<'_>,
        dst: Region,
        screen: Region,
    ) -> Result<Option<(Snapshot, Pages)>, Error> {
        if self.frame_color_ready(dst) {
            return Ok(None);
        }
        let extent = Snapshot::for_screen(screen);
        let pages = Pool::reserve(memory, extent.bytes().div_ceil(4096)).ok_or(Error::NoMemory)?;
        Ok(Some((extent, pages)))
    }

    /// Both presentation slots and any cursor work have drained. A
    /// synchronous copy owns slot one until the front changes or restores.
    pub(super) fn publish_frame(
        &mut self,
        queue: &mut Queue,
        slot: usize,
        dst: Region,
        screen: Region,
        mask: Option<CursorMask>,
        snapshot: Option<(Snapshot, Pages)>,
    ) -> Result<(), &'static str> {
        if let Some((extent, pages)) = snapshot {
            let address = pages.physical();
            // Keep the loan through reset even on a partial attachment.
            self.snapshot = Some((extent, pages));
            for command in extent.create(address).ok_or("snapshot backing")? {
                queue.render_words(&mut self.packets[0], |ticket, words| {
                    command.encode(ticket, words)
                })?;
            }
        }
        let start = Start::now();
        queue.render(
            Op::PublishFrame(slot, dst, screen, mask.as_ref()),
            &mut self.packets,
        )?;
        queue.profile.record(Stage::SwapBlit, start);
        Self::flush_swap(queue, dst, screen)?;
        self.displayed_frame(mask.is_some());
        Ok(())
    }

    pub(super) fn displayed_frame(&mut self, masked: bool) {
        self.front = 1;
        self.masked += u64::from(masked);
        self.presents += 1;
    }

    fn flush_swap(queue: &mut Queue, dst: Region, screen: Region) -> Result<(), &'static str> {
        let start = Start::now();
        queue.send(super::Command::Flush(dst), screen.width, screen.height)?;
        queue.profile.record(Stage::SwapFlush, start);
        Ok(())
    }

    fn published_swap(&mut self, masked: bool) {
        self.front = 0;
        self.masked += u64::from(masked);
        self.presents += 1;
    }

    pub(super) fn move_cursor(
        &mut self,
        queue: &mut Queue,
        client: Region,
        screen: Region,
        old: Option<&CursorMask>,
        new: Option<&CursorMask>,
    ) -> Result<(), &'static str> {
        let start = Start::now();
        self.motion.queue.enqueue(client, screen, old, new)?;
        self.motion.requests += 1;
        self.submit_cursor(queue)?;
        queue.profile.record(Stage::CursorMove, start);
        Ok(())
    }

    fn submit_cursor(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        let m = &mut self.motion;
        let front = self.front;
        m.queue.submit(&mut self.frames, front, |motion| {
            // Select the source only after the last frame has retired.
            let source = if front == 0 {
                Color
            } else {
                motion.secondary_color()
            };
            let uploads = queue.cursor.uploads;
            queue.submit_render(front, Op::MoveCursor(source, motion), &mut self.packets)?;
            m.start = Start::now();
            m.submitted += 1;
            m.uploads += queue.cursor.uploads - uploads;
            m.erased += u64::from(motion.erased_pixels());
            Ok(())
        })
    }

    pub(super) fn idle(&self) -> bool {
        self.frames.is_empty() && self.motion.queue.is_empty()
    }

    pub(super) fn service(&mut self, queue: &mut Queue, drain: bool) -> Result<(), &'static str> {
        loop {
            if self.frames.is_empty() {
                self.submit_cursor(queue)?;
            }
            if self.frames.is_empty() || !self.advance(queue, drain)? {
                return Ok(());
            }
        }
    }

    fn advance(&mut self, queue: &mut Queue, wait: bool) -> Result<bool, &'static str> {
        let start = Start::now();
        let ready = queue.poll()?;
        queue.profile.record(Stage::Poll, start);
        let slot = match ready {
            Some(slot) => slot,
            None if !wait => return Ok(false),
            None => {
                let start = Start::now();
                let slot = queue.finish()?;
                if self.frames.cursor_slot() == Some(slot) {
                    queue.profile.record(Stage::CursorWait, start);
                    self.motion.waits += 1;
                } else {
                    queue.profile.record(Stage::DirectWait, start);
                    if self.frames.flushing(slot) {
                        self.flush_waits += 1;
                    } else {
                        self.draw_waits += 1;
                    }
                }
                slot
            }
        };
        let (retired, action) = self.frames.complete(slot)?;
        match retired {
            Some(Presentation::Client(frame)) => {
                queue.profile.retired(slot, frame.mask.is_some());
                self.front = slot;
                self.retired += 1;
                self.presented(frame.count, frame.dst);
            }
            Some(Presentation::Cursor { .. }) => {
                self.motion.retired += 1;
                queue
                    .profile
                    .record(Stage::CursorLatency, self.motion.start);
            }
            None => {}
        }
        match action {
            Action::Wait => {}
            Action::Blit(index, frame) => {
                let src = if index == 0 { Color } else { SecondColor };
                queue.submit_render(
                    index,
                    Op::Blit(src, frame.dst, frame.screen, frame.mask.as_ref()),
                    &mut self.packets,
                )?;
            }
            Action::Flush(index, item) => {
                let (damage, screen) = match item {
                    Presentation::Client(frame) => (frame.dst, frame.screen),
                    Presentation::Cursor { damage, screen } => (damage, screen),
                };
                let start = Start::now();
                queue.submit_send(
                    index,
                    super::Command::Flush(damage),
                    screen.width,
                    screen.height,
                )?;
                if matches!(item, Presentation::Client(_)) {
                    queue.profile.flushed(index, start);
                }
            }
        }
        Ok(true)
    }

    fn presented(&mut self, count: usize, dst: Region) {
        self.presents += 1;
        if self.presents == 1 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: VirGL scanout vertices={count} client={}x{} at {},{} fenced",
                dst.width,
                dst.height,
                dst.x,
                dst.y
            );
        }
    }

    /// Read the published color, or draw an uncommitted paint into
    /// private storage for composition. Both paths leave depth on the GPU.
    pub(super) fn restore(
        &mut self,
        queue: &mut Queue,
        dst: Region,
        staged: Option<usize>,
    ) -> Result<&[u8], &'static str> {
        if staged.is_none() && self.front == 1 && Snapshot::resource(dst) == FrameColor {
            let (extent, pages) = self.snapshot.as_mut().ok_or("missing frame snapshot")?;
            let (command, bytes) = extent.read(dst).ok_or("snapshot bounds")?;
            let clear = Start::now();
            pages.as_mut()[..bytes].fill(0);
            queue.profile.record(Stage::Clear, clear);
            let start = Start::now();
            queue.render_words(&mut self.packets[0], |ticket, words| {
                command.encode(ticket, words)
            })?;
            queue.profile.record(Stage::RestoreRead, start);
            self.restores += 1;
            self.read_bytes += bytes as u64;
            return Ok(&Pages::as_ref(pages)[..bytes]);
        }
        let rect = Readback::new(dst.width, dst.height).ok_or("client bounds")?;
        let slot = if let Some(count) = staged {
            self.submit(queue, count, rect, None)?;
            self.composed += 1;
            0
        } else {
            self.restores += 1;
            self.front
        };
        self.read_bytes += rect.plane_bytes() as u64;
        self.read_color(queue, rect, slot)
    }

    fn read_color(
        &mut self,
        queue: &mut Queue,
        rect: Readback,
        slot: usize,
    ) -> Result<&[u8], &'static str> {
        let (src, offset) = if slot == 0 {
            (Color, 0)
        } else {
            (SecondColor, 2 * PLANE)
        };
        let range = offset..offset + rect.plane_bytes();
        let clear = Start::now();
        self.output.as_mut()[range.clone()].fill(0);
        queue.profile.record(Stage::Clear, clear);
        let start = Start::now();
        queue.render(Op::Read(src, rect), &mut self.packets)?;
        queue.profile.record(Stage::RestoreRead, start);
        Ok(&self.output.as_ref()[range])
    }

    pub(super) fn stop(&mut self, queue: &mut Queue) -> Result<(), &'static str> {
        #[cfg(feature = "virgl-profile")]
        queue.report();
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL cursor masked={} uploads={} vertex_bytes={} moves={} move_uploads={} erased={}",
            self.masked,
            queue.cursor.uploads,
            queue.cursor.bytes,
            self.motion.submitted,
            self.motion.uploads,
            self.motion.erased
        );
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL motion requests={} retired={} pending={} waits={} overlaps={} covered={}",
            self.motion.requests,
            self.motion.retired,
            usize::from(!self.motion.queue.is_empty())
                + usize::from(self.frames.cursor_slot().is_some()),
            self.motion.waits,
            self.motion.overlaps,
            self.motion.covered
        );
        self.drop_images(queue)?;
        if self.snapshot.is_some() {
            for op in [
                Op::Unlink(FrameColor),
                Op::Detach(FrameColor),
                Op::Free(FrameColor),
            ] {
                queue.render(op, &mut self.packets)?;
            }
        }
        for op in [
            Op::CursorSurface(false),
            Op::Scanout(false),
            Op::Unlink(CursorVertices),
            Op::Unlink(Indices),
            Op::Unlink(Vertices),
            Op::Unlink(SecondDepth),
            Op::Unlink(SecondColor),
            Op::Unlink(Depth),
            Op::Unlink(Color),
            Op::Destroy,
            Op::Detach(SecondColor),
            Op::Detach(Depth),
            Op::Detach(Color),
            Op::Free(CursorVertices),
            Op::Free(Indices),
            Op::Free(Vertices),
            Op::Free(SecondDepth),
            Op::Free(SecondColor),
            Op::Free(Depth),
            Op::Free(Color),
        ] {
            queue.render(op, &mut self.packets)?;
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL async submitted={} retired={} draw_waits={} flush_waits={} pending={} overlaps={}",
            self.submitted,
            self.retired,
            self.draw_waits,
            self.flush_waits,
            self.frames.len(),
            self.overlaps
        );
        let stats = self.geometry.stats;
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL images created={} released={} draws={} captured_bytes={} sampled_bytes={}",
            self.images.created,
            self.images.released,
            self.image_draws,
            self.captured_pixels,
            self.sampled_bytes
        );
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL handles created={} released={} draws={} captured_bytes={}",
            stats.registrations,
            stats.releases,
            stats.handle_draws,
            stats.captured_bytes
        );
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL lighting batches={} groups={} reused={}",
            stats.lit_batches,
            stats.lit_groups,
            stats.lit_reuses
        );
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL geometry batches={} indexed={} expanded_bytes={} vertex_bytes={} index_bytes={} vertex_hits={} index_hits={}",
            stats.batches,
            stats.indexed,
            stats.expanded_bytes,
            stats.vertex_bytes,
            stats.index_bytes,
            stats.vertex_hits,
            stats.index_hits
        );
        let _ = writeln!(
            Serial::emergency(),
            "deados: VirGL context retired draws={} read_bytes={} presents={} restores={} textured={} uploads={} mip_draws={} composed={}",
            self.draws,
            self.read_bytes,
            self.presents,
            self.restores,
            self.samples,
            self.uploads,
            self.mip_draws,
            self.composed
        );
        Ok(())
    }
}
