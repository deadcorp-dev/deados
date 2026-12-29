//! Private persistent vertex and index ranges. The guest supplies expanded
//! triangles. Only this module can construct offsets or draw indices.
use super::{
    Lighting, Op, Region, Resource, STRIDE, Stream, TRIANGLE_VERTICES as MAX, Texture, valid,
    valid_objects, valid_uv,
};

const SLOTS: usize = 4;
const ATTR: usize = MAX * 8;
const UV: usize = MAX * 2;
const INDEX: usize = MAX.div_ceil(2);
const WORDS: usize = ATTR + UV + INDEX;
const _: () = assert!(MAX <= u16::MAX as usize);
pub const GEOMETRY_BYTES: usize = (4 * WORDS * (1 + SLOTS)).next_multiple_of(4096);
pub(super) const VBO_BYTES: u32 = ((ATTR + UV) * SLOTS * 4) as u32;
pub(super) const IBO_BYTES: u32 = (INDEX * SLOTS * 4) as u32;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeometryStats {
    pub batches: u64,
    pub registrations: u64,
    pub releases: u64,
    pub handle_draws: u64,
    pub captured_bytes: u64,
    pub lit_batches: u64,
    pub lit_groups: u64,
    pub lit_reuses: u64,
    pub indexed: u64,
    pub expanded_bytes: u64,
    pub vertex_bytes: u64,
    pub index_bytes: u64,
    pub vertex_hits: u64,
    pub index_hits: u64,
}

/// A CPU mirror of each range stays valid until its next fenced rewrite.
/// Shorter streams can bind a matching prefix of a longer stream.
#[derive(Default)]
struct Ranges<const N: usize> {
    lengths: [usize; SLOTS],
    next: usize,
    pins: [u8; SLOTS],
}

#[derive(Clone, Copy)]
struct Binding<'a> {
    slot: usize,
    offset: u32,
    write: &'a [u32],
}

impl<const N: usize> Ranges<N> {
    fn plan<'a>(&self, base: usize, mirror: &[u32], words: &'a [u32]) -> Binding<'a> {
        let hit = self.lengths.iter().enumerate().position(|(i, &len)| {
            len >= words.len() && mirror[i * N..i * N + words.len()] == *words
        });
        // At most SLOTS - 1 live handles can pin a stream. There is
        // always a writable range for ordinary, non-retained draws.
        let slot = hit.unwrap_or_else(|| {
            (0..SLOTS)
                .map(|d| (self.next + d) % SLOTS)
                .find(|&i| self.pins[i] == 0)
                .expect("free geometry range")
        });
        Binding {
            slot,
            offset: ((base + slot * N) * 4) as u32,
            write: if hit.is_some() { &[] } else { words },
        }
    }

    fn commit(&mut self, mirror: &mut [u32], binding: Binding<'_>) {
        if binding.write.is_empty() {
            return;
        }
        let start = binding.slot * N;
        let len = binding.write.len();
        mirror[start..start + len].copy_from_slice(binding.write);
        self.lengths[binding.slot] = len;
        self.next = (binding.slot + 1) % SLOTS;
    }
}

pub struct Geometry<B> {
    storage: B,
    vertices: Ranges<ATTR>,
    uv: Ranges<UV>,
    indices: Ranges<INDEX>,
    buffers: [Option<Buffer>; SLOTS - 1],
    serial: u32,
    pub stats: GeometryStats,
}

#[derive(Clone, Copy)]
pub struct Streams<'a> {
    vertices: Binding<'a>,
    uv: Binding<'a>,
    indices: Binding<'a>,
    unique: u32,
    count: u32,
    cold_vertex: bool,
    cold_index: bool,
}

#[derive(Clone, Copy)]
struct Buffer {
    owner: u32,
    id: u32,
    textured: bool,
    streams: Streams<'static>,
}

#[derive(Clone, Copy)]
pub struct Draw<'a> {
    streams: Streams<'a>,
    mask: Option<&'a super::CursorMask>,
    texture: Option<Texture>,
    lighting: Option<Lighting<'a>>,
    target: Option<(Region, Region)>,
}

impl<B: AsMut<[u32]>> Geometry<B> {
    pub fn new(storage: B) -> Self {
        Self {
            storage,
            vertices: Ranges::default(),
            uv: Ranges::default(),
            indices: Ranges::default(),
            buffers: [None; SLOTS - 1],
            serial: 0,
            stats: GeometryStats::default(),
        }
    }

    /// Rebuilt devices must never recycle a name from a lost context.
    pub fn last_handle(&self) -> u32 {
        self.serial
    }

    pub fn resume_after(&mut self, serial: u32) {
        self.serial = self.serial.max(serial);
    }

    pub fn into_storage(self) -> B {
        self.storage
    }

    /// The callback returns success only after retirement. A device error
    /// invalidates every range, including partially written replacements.
    pub fn draw(
        &mut self,
        data: &[u32],
        texture: Option<Texture>,
        target: Option<(Region, Region)>,
        send: impl FnOnce(Op<'_>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        self.draw_with_lighting(data, texture, target, None, send)
    }

    /// Plain clip-space draws have no UV or lighting payload. Even a
    /// full vertex stream leaves room for the blit and entire cursor.
    /// The caller has drained older presentations before lending scanout.
    pub fn stage(
        &mut self,
        vertices: &[u32],
        clear: Option<[u32; 3]>,
        frame: Option<&super::super::frames::Frame>,
        send: impl FnOnce(Op<'_>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        self.draw(vertices, None, frame.map(|f| (f.dst, f.screen)), |op| {
            let Op::Draw(mut draw) = op else {
                return Err("expected plain draw");
            };
            draw.mask = frame.and_then(|f| f.mask.as_ref());
            send(Op::Stage(draw, clear))
        })
    }

    pub fn draw_with_lighting(
        &mut self,
        data: &[u32],
        texture: Option<Texture>,
        target: Option<(Region, Region)>,
        lighting: Option<Lighting<'_>>,
        send: impl FnOnce(Op<'_>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let stride = if texture.is_some() { 10 } else { 8 };
        let count = data.len() / stride;
        if count > MAX || data.len() % stride != 0 {
            return Err("vertex count");
        }
        let (vertices, uv) = data.split_at(count * 8);
        let accepted = match lighting {
            Some(l) => valid_objects(vertices, l.groups),
            None => valid(vertices),
        };
        if !accepted || !valid_uv(uv) {
            return Err("vertex data");
        }
        let streams = self.prepare(vertices, uv, |streams| {
            send(Op::Draw(Draw {
                streams,
                mask: None,
                texture,
                lighting,
                target,
            }))
        })?;
        self.stats.captured_bytes += (data.len() * 4) as u64;
        self.stats.record(streams, texture, lighting);
        Ok(())
    }

    fn invalidate(&mut self) {
        self.vertices = Ranges::default();
        self.uv = Ranges::default();
        self.indices = Ranges::default();
        self.buffers.fill(None);
    }

    fn prepare(
        &mut self,
        vertices: &[u32],
        uv: &[u32],
        send: impl FnOnce(Streams<'_>) -> Result<(), &'static str>,
    ) -> Result<Streams<'static>, &'static str> {
        let words = self
            .storage
            .as_mut()
            .get_mut(..WORDS * (1 + SLOTS))
            .ok_or("geometry storage")?;
        let (scratch, mirror) = words.split_at_mut(WORDS);
        let (v_mem, rest) = mirror.split_at_mut(ATTR * SLOTS);
        let (uv_mem, i_mem) = rest.split_at_mut(UV * SLOTS);
        let (v, tex, idx) = compact(vertices, uv, scratch);
        let mut streams = Streams {
            vertices: self.vertices.plan(0, v_mem, v),
            uv: self.uv.plan(ATTR * SLOTS, uv_mem, tex),
            indices: self.indices.plan(0, i_mem, idx),
            unique: (v.len() / 8) as u32,
            count: (vertices.len() / 8) as u32,
            cold_vertex: false,
            cold_index: false,
        };
        streams.cold_vertex = !streams.vertices.write.is_empty() || !streams.uv.write.is_empty();
        streams.cold_index = !streams.indices.write.is_empty();
        if let Err(reason) = send(streams) {
            self.invalidate();
            return Err(reason);
        }
        self.vertices.commit(v_mem, streams.vertices);
        self.uv.commit(uv_mem, streams.uv);
        self.indices.commit(i_mem, streams.indices);
        self.stats.vertex_bytes +=
            ((streams.vertices.write.len() + streams.uv.write.len()) * 4) as u64;
        self.stats.index_bytes += (streams.indices.write.len() * 4) as u64;
        Ok(streams.resident())
    }

    pub fn can_register(&self, owner: u32) -> bool {
        owner != 0
            && self.serial < 0x7fff_ffff // The high bit selects image handles.
            && self.buffers.iter().any(Option::is_none)
            && self
                .buffers
                .iter()
                .flatten()
                .filter(|b| b.owner == owner)
                .count()
                < 2
    }

    /// The new handle is visible only after its writes have retired. Never
    /// recycle a serial within this device context, even after a failure.
    pub fn register(
        &mut self,
        owner: u32,
        data: &[u32],
        textured: bool,
        send: impl FnOnce(Op<'_>) -> Result<(), &'static str>,
    ) -> Result<Option<u32>, &'static str> {
        let stride = if textured { 10 } else { 8 };
        if data.len() % stride != 0 || !self.can_register(owner) {
            return Ok(None);
        }
        let (vertices, uv) = data.split_at(data.len() / stride * 8);
        if !super::lighting::valid_vertices(vertices) || !valid_uv(uv) {
            return Ok(None);
        }
        let Some(slot) = self.buffers.iter().position(Option::is_none) else {
            return Ok(None);
        };
        let Some(id) = self.serial.checked_add(1) else {
            return Ok(None);
        };
        let mut streams = self.prepare(vertices, uv, |s| {
            if s.cold_vertex || s.cold_index {
                send(Op::UploadGeometry(s))
            } else {
                Ok(())
            }
        })?;
        streams.cold_vertex = false;
        streams.cold_index = false;
        let buffer = Buffer {
            owner,
            id,
            textured,
            streams,
        };
        self.pins(buffer, true);
        self.buffers[slot] = Some(buffer);
        self.serial = id;
        self.stats.registrations += 1;
        self.stats.captured_bytes += (data.len() * 4) as u64;
        Ok(Some(id))
    }

    fn pins(&mut self, b: Buffer, acquire: bool) {
        let s = b.streams;
        let change = |n: &mut u8| if acquire { *n += 1 } else { *n -= 1 };
        change(&mut self.vertices.pins[s.vertices.slot]);
        if b.textured {
            change(&mut self.uv.pins[s.uv.slot]);
        }
        if s.unique < s.count {
            change(&mut self.indices.pins[s.indices.slot]);
        }
    }

    pub fn release(&mut self, owner: u32, id: Option<u32>) -> usize {
        let mut count = 0;
        for i in 0..self.buffers.len() {
            if let Some(b) = self.buffers[i]
                && b.owner == owner
                && id.is_none_or(|id| id == b.id)
            {
                self.pins(b, false);
                self.buffers[i] = None;
                self.stats.releases += 1;
                count += 1;
            }
        }
        count
    }

    pub fn contains(&self, owner: u32, id: u32, count: usize, textured: bool) -> bool {
        self.buffers.iter().flatten().any(|b| {
            b.owner == owner
                && b.id == id
                && b.streams.count as usize == count
                && b.textured == textured
        })
    }

    pub fn draw_buffer(
        &mut self,
        owner: u32,
        id: u32,
        texture: Option<Texture>,
        target: Option<&super::super::frames::Frame>,
        lighting: Lighting<'_>,
        send: impl FnOnce(Op<'_>) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let b = self
            .buffers
            .iter()
            .flatten()
            .find(|b| b.owner == owner && b.id == id && b.textured == texture.is_some())
            .ok_or("geometry handle")?;
        let streams = b.streams;
        if !super::valid_groups(streams.count as usize, lighting.groups) {
            return Err("geometry groups");
        }
        if let Err(reason) = send(Op::Draw(Draw {
            streams,
            texture,
            target: target.map(|f| (f.dst, f.screen)),
            mask: target.and_then(|f| f.mask.as_ref()),
            lighting: Some(lighting),
        })) {
            self.invalidate();
            return Err(reason);
        }
        self.stats.handle_draws += 1;
        self.stats.record(streams, texture, Some(lighting));
        Ok(())
    }
}

impl Streams<'_> {
    fn resident(self) -> Streams<'static> {
        let resident = |b: Binding<'_>| Binding {
            slot: b.slot,
            offset: b.offset,
            write: &[],
        };
        Streams {
            vertices: resident(self.vertices),
            uv: resident(self.uv),
            indices: resident(self.indices),
            unique: self.unique,
            count: self.count,
            cold_vertex: self.cold_vertex,
            cold_index: self.cold_index,
        }
    }
}

impl GeometryStats {
    fn record(&mut self, s: Streams<'_>, texture: Option<Texture>, lighting: Option<Lighting<'_>>) {
        if let Some(light) = lighting {
            self.lit_batches += 1;
            if let Some(width) = super::lighting::stride(light.groups) {
                self.lit_groups += (light.groups.len() / width) as u64;
            }
            self.lit_reuses += u64::from(!s.cold_vertex && !s.cold_index);
        }
        self.batches += 1;
        self.expanded_bytes += u64::from(s.count) * if texture.is_some() { 40 } else { 32 };
        self.indexed += u64::from(s.unique < s.count);
        self.vertex_hits += u64::from(!s.cold_vertex);
        self.index_hits += u64::from(s.unique < s.count && !s.cold_index);
    }
}

/// Match corners against the previous triangle, preserving winding and
/// primitive order. This bounded lookback catches strips and triangle fans
/// without hashing floats. Color and UV seams remain distinct vertices.
fn compact<'a>(
    vertices: &'a [u32],
    uv: &'a [u32],
    scratch: &'a mut [u32],
) -> (&'a [u32], &'a [u32], &'a [u32]) {
    let count = vertices.len() / 8;
    let (out, rest) = scratch.split_at_mut(ATTR);
    let (coords, indices) = rest.split_at_mut(UV);
    let mut previous = [0; 3];
    let mut unique = 0;
    for start in (0..count).step_by(3) {
        let mut current = [0; 3];
        for (corner, dst) in current.iter_mut().enumerate() {
            let at = start + corner;
            let v = &vertices[at * 8..at * 8 + 8];
            let matches = |&i: &usize| {
                out[8 * i..8 * i + 8] == *v
                    && (uv.is_empty() || coords[2 * i..2 * i + 2] == uv[2 * at..2 * at + 2])
            };
            let found = if start == 0 {
                None
            } else {
                previous.iter().copied().find(matches)
            };
            *dst = if let Some(i) = found {
                i
            } else {
                let i = unique;
                unique += 1;
                out[i * 8..i * 8 + 8].copy_from_slice(v);
                if !uv.is_empty() {
                    coords[i * 2..i * 2 + 2].copy_from_slice(&uv[at * 2..at * 2 + 2]);
                }
                i
            };
            // Zero the high half of an odd final word on every submission.
            if at % 2 == 0 {
                indices[at / 2] = *dst as u32;
            } else {
                indices[at / 2] |= (*dst as u32) << 16;
            }
        }
        previous = current;
    }
    let tex_words = if uv.is_empty() { 0 } else { unique * 2 };
    let n = count.div_ceil(2);
    if unique * 8 + tex_words + n >= vertices.len() + uv.len() {
        (vertices, uv, &[])
    } else {
        (&out[..unique * 8], &coords[..tex_words], &indices[..n])
    }
}

impl Stream<'_> {
    pub(super) fn primitive(
        &mut self,
        start: u32,
        count: u32,
        indexed: bool,
        unique: u32,
    ) -> Option<()> {
        self.packet(
            8,
            0,
            &[
                start,
                count,
                4,
                u32::from(indexed),
                1,
                0,
                0,
                0,
                0,
                0,
                unique - 1,
                0,
            ],
        )
    }

    fn write_buffer(&mut self, resource: Resource, binding: Binding<'_>) -> Option<()> {
        let n = binding.write.len();
        if n == 0 {
            return Some(());
        }
        self.put(&[
            9 | ((11 + n) as u32) << 16,
            resource as u32,
            0,
            0,
            0,
            0,
            binding.offset,
            0,
            0,
            (n * 4) as u32,
            1,
            1,
        ])?;
        self.put(binding.write)
    }

    pub(super) fn write_streams(&mut self, d: Streams<'_>) -> Option<()> {
        use Resource::{Indices, Vertices};
        self.write_buffer(Vertices, d.vertices)?;
        self.write_buffer(Vertices, d.uv)?;
        self.write_buffer(Indices, d.indices)?;
        Some(())
    }

    pub(super) fn draw(
        &mut self,
        draw: Draw<'_>,
        color: Resource,
        clear: Option<[u32; 4]>,
    ) -> Option<()> {
        use Resource::{Indices, Vertices};
        let d = draw.streams;
        self.write_streams(d)?;
        let buffer = Vertices as u32;
        if let Some(t) = draw.texture {
            self.packet(
                6,
                0,
                &[STRIDE, d.vertices.offset, buffer, 8, d.uv.offset, buffer],
            )?;
            self.bind_texture(t)?;
        } else if draw.lighting.is_some() {
            // The common shader passes a third input through to the optional
            // sampler. Supply a valid unused stream for the plain fragment stage.
            self.packet(
                6,
                0,
                &[
                    STRIDE,
                    d.vertices.offset,
                    buffer,
                    STRIDE,
                    d.vertices.offset,
                    buffer,
                ],
            )?;
            self.packet(2, 5, &[9])?;
        } else {
            self.packet(6, 0, &[STRIDE, d.vertices.offset, buffer])?;
        }
        let indexed = d.unique < d.count;
        if indexed && draw.lighting.is_none() {
            self.packet(11, 0, &[Indices as u32, 2, d.indices.offset])?;
        }
        // Only a validated continuation may preserve color and depth.
        if let Some([r, g, b, a]) = clear {
            self.packet(7, 0, &[5, r, g, b, a, 0, 0x3ff00000, 0])?;
        }
        if let Some(light) = draw.lighting {
            self.lit_draws(light, indexed.then_some(d.indices.offset), d.unique)?;
            if draw.texture.is_none() {
                self.packet(2, 5, &[6])?;
            }
        } else {
            self.primitive(0, d.count, indexed, d.unique)?;
        }
        if indexed {
            self.packet(11, 0, &[0])?;
        }
        if draw.texture.is_some() {
            self.unbind_texture()?;
        }
        if let Some((dst, screen)) = draw.target {
            self.blit(color, dst, screen, draw.mask)?;
        }
        Some(())
    }
}
