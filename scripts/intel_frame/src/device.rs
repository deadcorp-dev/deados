//! deados_abi::graphics::frame on i915: the same Gen6 encoder the kernel
//! uses, with GEM objects in place of pinned GGTT pages.
use crate::drm::{self, Bo, Drm, ExecObject, Reloc};
use crate::graphics::frame::{Command, Decoder};
use crate::graphics::intel_frame::gfx6::{self, Encoder, Layout, Target};
use crate::graphics::intel_frame::{Batch, Object, Space};
use deados_abi::graphics::frame as f;
use std::time::{Duration, Instant};

const BATCH_BYTES: usize = 4 << 20;
const BATCHES: usize = 3;

struct Surface {
    width: u32,
    height: u32,
    color: Bo,
    depth: Bo,
}

struct Texture {
    width: u32,
    height: u32,
    levels: u32,
    layout: Layout,
    bo: Bo,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    pub submits: u64,
    pub batches: u64,
    pub draws: u64,
    pub vertices: u64,
    pub encode: Duration,
    pub execute: Duration,
    pub wait: Duration,
    pub read: Duration,
}

pub struct Device {
    drm: Drm,
    programs: Bo,
    scratch: Bo,
    batches: Vec<Bo>,
    next: usize,
    surfaces: Vec<Option<Surface>>,
    textures: Vec<Option<Texture>>,
    /// Bit-6 swizzling for Y tiling: 0 none, 1 bit 9.
    swizzle: u32,
    pub stats: Stats,
}

/// Relocations against the objects of one execbuffer. The batch is
/// object 0 (I915_EXEC_BATCH_FIRST), the programs object 1.
struct Lab<'a> {
    device: &'a Device,
    batch: &'a Bo,
    objects: Vec<ExecObject>,
    names: Vec<Object>,
    relocs: Vec<Reloc>,
}

impl Lab<'_> {
    fn bo(&self, object: Object) -> &Bo {
        let d = self.device;
        match object {
            Object::Batch => self.batch,
            Object::Programs => &d.programs,
            Object::Scratch => &d.scratch,
            Object::Color(i) => &d.surfaces[i as usize].as_ref().unwrap().color,
            Object::Depth(i) => &d.surfaces[i as usize].as_ref().unwrap().depth,
            Object::Texture(i) => &d.textures[i as usize].as_ref().unwrap().bo,
            Object::Scanout | Object::Shadow => unreachable!("present runs only with --direct"),
        }
    }
}

impl Space for Lab<'_> {
    fn address(&mut self, at: usize, object: Object, delta: u32, write: bool) -> u32 {
        let index = match self.names.iter().position(|&n| n == object) {
            Some(i) => i,
            None => {
                let bo = self.bo(object);
                self.objects.push(ExecObject {
                    handle: bo.handle,
                    offset: bo.offset,
                    ..Default::default()
                });
                self.names.push(object);
                self.objects.len() - 1
            }
        };
        if write {
            self.objects[index].flags |= drm::OBJECT_WRITE;
        }
        let presumed = self.objects[index].offset;
        self.relocs.push(Reloc {
            target: index as u32,
            delta,
            offset: at as u64,
            presumed,
            read: drm::DOMAIN_RENDER,
            write: if write { drm::DOMAIN_RENDER } else { 0 },
        });
        (presumed as u32).wrapping_add(delta)
    }
}

impl Device {
    pub fn open() -> Self {
        let drm = Drm::open().expect("render node");
        let mut programs = drm.create(gfx6::PROGRAM_BYTES);
        drm.cpu(&programs, true);
        gfx6::programs(programs.words());
        let batches = (0..BATCHES).map(|_| drm.create(BATCH_BYTES)).collect();
        let scratch = drm.create(4096);
        let mut device = Self {
            drm,
            programs,
            scratch,
            batches,
            next: 0,
            surfaces: Vec::new(),
            textures: Vec::new(),
            swizzle: 0,
            stats: Stats::default(),
        };
        device.swizzle = device.probe_swizzle();
        device
    }

    fn probe_swizzle(&self) -> u32 {
        let bo = self.drm.create(1 << 16);
        let mode = self.drm.tiling(&bo, 2, 512).unwrap_or(0);
        self.drm.close(bo);
        match mode {
            0 => 0,
            1 => 1,
            other => panic!("unsupported Y swizzle {other}"),
        }
    }

    pub fn create_surface(&mut self, width: u32, height: u32) -> Option<u32> {
        if width == 0 || height == 0 || width > f::MAX_SIDE || height > f::MAX_SIDE {
            return None;
        }
        let color = self
            .drm
            .create((gfx6::color_pitch(width) * height) as usize + 4096);
        let depth = self
            .drm
            .create((gfx6::depth_pitch(width) * gfx6::depth_rows(height)) as usize);
        let surface = Surface {
            width,
            height,
            color,
            depth,
        };
        let slot = match self.surfaces.iter().position(Option::is_none) {
            Some(i) => {
                self.surfaces[i] = Some(surface);
                i
            }
            None => {
                self.surfaces.push(Some(surface));
                self.surfaces.len() - 1
            }
        };
        Some(slot as u32 + 1)
    }

    pub fn release_surface(&mut self, handle: u32) {
        if let Some(s) = self
            .surfaces
            .get_mut(handle as usize - 1)
            .and_then(Option::take)
        {
            self.drm.close(s.color);
            self.drm.close(s.depth);
        }
    }

    pub fn create_texture(&mut self, width: u32, height: u32, levels: u32) -> Option<u32> {
        if width == 0 || height == 0 || levels == 0 || levels > f::MAX_LEVELS {
            return None;
        }
        let layout = Layout::new(width, height, levels);
        let bo = self.drm.create(layout.bytes() as usize + 4096);
        let texture = Texture {
            width,
            height,
            levels,
            layout,
            bo,
        };
        let slot = match self.textures.iter().position(Option::is_none) {
            Some(i) => {
                self.textures[i] = Some(texture);
                i
            }
            None => {
                self.textures.push(Some(texture));
                self.textures.len() - 1
            }
        };
        Some(slot as u32 + 1)
    }

    pub fn upload_texture(&mut self, handle: u32, level: u32, pixels: &[[u8; 4]]) -> bool {
        let Some(Some(t)) = self.textures.get_mut((handle as usize).wrapping_sub(1)) else {
            return false;
        };
        let (w, h) = ((t.width >> level).max(1), (t.height >> level).max(1));
        if level >= t.levels || pixels.len() != (w * h) as usize {
            return false;
        }
        self.drm.cpu(&t.bo, true);
        let pitch = t.layout.pitch as usize;
        let base = t.layout.offset(level) as usize;
        let bytes = t.bo.bytes();
        for (y, row) in pixels.chunks_exact(w as usize).enumerate() {
            let at = base + y * pitch;
            bytes[at..at + row.len() * 4].copy_from_slice(row.as_flattened());
        }
        true
    }

    pub fn release_texture(&mut self, handle: u32) {
        if let Some(t) = self
            .textures
            .get_mut((handle as usize).wrapping_sub(1))
            .and_then(Option::take)
        {
            self.drm.close(t.bo);
        }
    }

    fn texture(&self, handle: u32) -> Option<gfx6::Texture> {
        let slot = (handle as usize).checked_sub(1)?;
        let t = self.textures.get(slot)?.as_ref()?;
        Some(gfx6::Texture {
            slot: slot as u16,
            width: t.width,
            height: t.height,
            levels: t.levels,
            plane: false,
        })
    }

    pub fn submit(&mut self, handle: u32, words: &[u32]) -> bool {
        let start = Instant::now();
        let Some(slot) = (handle as usize).checked_sub(1) else {
            return false;
        };
        let Some(Some(s)) = self.surfaces.get(slot) else {
            return false;
        };
        let target = Target {
            slot: slot as u16,
            width: s.width,
            height: s.height,
        };
        // Validate the whole stream, textures included, before encoding.
        let Ok(commands) =
            Decoder::new(words, s.width, s.height).collect::<Result<Vec<Command<'_>>, _>>()
        else {
            return false;
        };
        let mut states = Vec::new();
        for c in &commands {
            if let Command::State(st) = c {
                if !gfx6::supports_sampling(st) {
                    return false;
                }
                let mut texture = [None; 2];
                for (i, id) in [st.texture, st.second_texture].into_iter().enumerate() {
                    if id != 0 {
                        let Some(t) = self.texture(id) else {
                            return false;
                        };
                        texture[i] = Some(t);
                    }
                }
                states.push(texture);
            }
        }
        self.stats.submits += 1;
        let mut encoder = Encoder::new(target);
        let mut states = states.into_iter();
        let mut index = 0;
        let mut rest: Option<&[u32]> = None;
        loop {
            let mut bo = std::mem::replace(&mut self.batches[self.next], Bo::empty());
            let t = Instant::now();
            self.drm.cpu(&bo, true);
            self.stats.wait += t.elapsed();
            let words =
                unsafe { std::slice::from_raw_parts_mut(bo.ptr.cast::<u32>(), bo.size / 4) };
            let mut lab = Lab {
                device: self,
                batch: &bo,
                objects: Vec::new(),
                names: Vec::new(),
                relocs: Vec::new(),
            };
            // Batch first, programs second, then targets as referenced.
            lab.objects.push(ExecObject {
                handle: bo.handle,
                offset: bo.offset,
                flags: drm::NEEDS_GTT,
                ..Default::default()
            });
            lab.names.push(Object::Batch);
            let mut batch = Batch::new(words, &mut lab);
            encoder.begin(&mut batch).expect("batch size");
            let mut full = false;
            while index < commands.len() {
                let command = match (&commands[index], rest) {
                    (Command::Triangles(color, _), Some(r)) => Command::Triangles(*color, r),
                    (c, _) => *c,
                };
                if let Command::State(st) = command
                    && rest.is_none()
                {
                    encoder.set_state(st, states.next().unwrap());
                    rest = Some(&[]);
                }
                match encoder.command(&mut batch, &command) {
                    None => {
                        full = true;
                        break;
                    }
                    Some(n) => match command {
                        Command::Triangles(_, data) if n < data.len() => rest = Some(&data[n..]),
                        _ => {
                            index += 1;
                            rest = None;
                        }
                    },
                }
            }
            encoder.end(&mut batch);
            let length = batch.length();
            drop(batch);
            let Lab {
                mut objects,
                relocs,
                ..
            } = lab;
            objects[0].relocation_count = relocs.len() as u32;
            objects[0].relocs = relocs.as_ptr() as u64;
            self.stats.encode += start.elapsed();
            let t = Instant::now();
            if let Err(e) = self.drm.execute(&mut objects, length) {
                eprintln!("execbuffer failed: errno {e}");
                self.batches[self.next] = bo;
                return false;
            }
            self.stats.execute += t.elapsed();
            self.stats.batches += 1;
            // Keep the offsets the kernel chose for the next presumption.
            bo.offset = objects[0].offset;
            self.update_offsets(&objects);
            self.batches[self.next] = bo;
            self.next = (self.next + 1) % BATCHES;
            if !full {
                break;
            }
        }
        self.stats.draws += u64::from(encoder.draws);
        self.stats.vertices += u64::from(encoder.vertices);
        true
    }

    fn update_offsets(&mut self, objects: &[ExecObject]) {
        for o in objects {
            let set = |bo: &mut Bo| {
                if bo.handle == o.handle {
                    bo.offset = o.offset;
                }
            };
            set(&mut self.programs);
            set(&mut self.scratch);
            for s in self.surfaces.iter_mut().flatten() {
                set(&mut s.color);
                set(&mut s.depth);
            }
            for t in self.textures.iter_mut().flatten() {
                set(&mut t.bo);
            }
        }
    }

    pub fn read(&mut self, handle: u32, plane: u32, out: &mut [u8]) -> bool {
        let t = Instant::now();
        let swizzle = self.swizzle;
        let Some(Some(s)) = self.surfaces.get_mut((handle as usize).wrapping_sub(1)) else {
            return false;
        };
        let (w, h) = (s.width as usize, s.height as usize);
        if out.len() != w * h * 4 {
            return false;
        }
        if plane == f::COLOR {
            self.drm.cpu(&s.color, false);
            self.stats.wait += t.elapsed();
            let pitch = gfx6::color_pitch(s.width) as usize;
            let bytes = s.color.bytes();
            for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
                row.copy_from_slice(&bytes[y * pitch..y * pitch + w * 4]);
            }
        } else {
            self.drm.cpu(&s.depth, false);
            let pitch = gfx6::depth_pitch(s.width);
            let bytes = s.depth.bytes();
            for y in 0..h {
                for x in 0..w {
                    let a =
                        swizzled(gfx6::y_tiled(x as u32 * 4, y as u32, pitch), swizzle) as usize;
                    out[(y * w + x) * 4..][..4].copy_from_slice(&bytes[a..a + 4]);
                }
            }
        }
        self.stats.read += t.elapsed();
        true
    }

    pub fn write(&mut self, handle: u32, plane: u32, data: &[u8]) -> bool {
        let swizzle = self.swizzle;
        let Some(Some(s)) = self.surfaces.get_mut((handle as usize).wrapping_sub(1)) else {
            return false;
        };
        let (w, h) = (s.width as usize, s.height as usize);
        if data.len() != w * h * 4 {
            return false;
        }
        if plane == f::COLOR {
            self.drm.cpu(&s.color, true);
            let pitch = gfx6::color_pitch(s.width) as usize;
            let bytes = s.color.bytes();
            for (y, row) in data.chunks_exact(w * 4).enumerate() {
                bytes[y * pitch..y * pitch + w * 4].copy_from_slice(row);
            }
        } else {
            self.drm.cpu(&s.depth, true);
            let pitch = gfx6::depth_pitch(s.width);
            let bytes = s.depth.bytes();
            for y in 0..h {
                for x in 0..w {
                    let a =
                        swizzled(gfx6::y_tiled(x as u32 * 4, y as u32, pitch), swizzle) as usize;
                    bytes[a..a + 4].copy_from_slice(&data[(y * w + x) * 4..][..4]);
                }
            }
        }
        true
    }
}

fn swizzled(address: u32, mode: u32) -> u32 {
    if mode == 1 {
        address ^ ((address >> 3) & 64)
    } else {
        address
    }
}
