//! Device color is BGRA8, including the application's alpha channel.
//! A full clear initializes a new surface. Later rectangles preserve
//! all four channels outside their bounds.
//! D3D12 submits synchronously so a queue signal cannot overtake the
//! commands in a provider's process-wide recorder.
use super::*;
use crate::dxgi::d3d11::draw12::{Geometry, Shaders, TextureUpload};
use crate::dxgi::d3d11::{MAX16, MAX24};
use crate::graphics_api::frame::{API, available, draw_d24_clear};
use deados_abi::graphics::frame as f;
use deados_bindings::Rect;
use deados_softgl::Present;

#[derive(Default)]
pub(in crate::dxgi::d3d12) struct Stats {
    clears: u64,
    rectangles: u64,
    reads: u64,
    copies: u64,
    direct: u64,
    draws: u64,
    triangles: u64,
    software: u64,
    textures: u64,
    textured: u64,
    depth_draws: u64,
    depth_clears: u64,
    depth_reads: u64,
    stencil_draws: u64,
    stencil_clears: u64,
    blends: u64,
}
impl Drop for Stats {
    fn drop(&mut self) {
        use core::fmt::Write;
        if self.clears == 0 {
            return;
        }
        let mut line = alloc::string::String::new();
        if line.try_reserve(480).is_err() {
            return;
        }
        if write!(
            &mut line,
            "Direct3D 12 frames clears={} rectangles={} reads={} direct={} draws={} triangles={} software={}",
            self.clears, self.rectangles, self.reads, self.direct, self.draws, self.triangles, self.software
        ).is_err() {
            return;
        }
        if self.textures != 0
            && write!(
                &mut line,
                " textures={} textured={}",
                self.textures, self.textured
            )
            .is_err()
        {
            return;
        }
        if (self.depth_draws != 0 || self.blends != 0)
            && write!(
                &mut line,
                " depth={} zclears={} zreads={} blends={}",
                self.depth_draws, self.depth_clears, self.depth_reads, self.blends
            )
            .is_err()
        {
            return;
        }
        if (self.stencil_draws != 0 || self.stencil_clears != 0)
            && write!(
                &mut line,
                " stencil={} sclears={}",
                self.stencil_draws, self.stencil_clears
            )
            .is_err()
        {
            return;
        }
        if self.copies != 0 && write!(&mut line, " copies={}", self.copies).is_err() {
            return;
        }
        line.push('\0');
        unsafe { crate::OutputDebugStringA(line.as_ptr()) }
    }
}

// D3D12 submits synchronously. An uploaded image remains immutable
// until the next destination write or the resource's final retirement.
pub(super) struct Sampled(u32, Mips);
impl Drop for Sampled {
    fn drop(&mut self) {
        (API.release_texture)(self.0);
    }
}

// One authoritative copy of each depth texture. A full clear needs no
// plane transfer until a reader chooses the CPU or a particular surface.
#[derive(Clone, Copy)]
pub(super) enum Depth {
    Host,
    // Raw D16 code, packed D24S8 word, or D32 float bits.
    Clear(u32),
    Device(u32),
}

pub(super) struct Surface {
    handle: u32,
    dirty: bool,
    // A full color clear can be reproduced on a replacement surface
    // without reading back the old plane. Any color draw or subrectangle
    // invalidates this, independently of whether CPU storage is current.
    clear_rgba: Option<u32>,
    kind: f::DepthFormat,
    // A color surface can hold one depth plane. The pin is one-way:
    // Depth resources never own color surfaces or pin other resources.
    depth: Option<Pin<Resource>>,
}

impl Surface {
    fn new(w: u32, h: u32, kind: f::DepthFormat) -> Option<Self> {
        Some(Self {
            handle: (API.create_surface)(w, h, kind)?,
            dirty: false,
            clear_rgba: None,
            kind,
            depth: None,
        })
    }

    // The device pairs color and depth at creation. Preserve all BGRA
    // channels, even for narrow targets. Keep the old surface live until
    // every transfer succeeds. None permits software before a transfer.
    // Once a transfer fails, propagate the error without replaying the draw.
    fn select_depth(&mut self, desc: &ResourceDesc, owner: *mut Device) -> Option<bool> {
        let kind = match desc.format {
            D16 => f::DepthFormat::Unorm16,
            D24S8 => f::DepthFormat::Unorm24Stencil8,
            _ => f::DepthFormat::Float32,
        };
        if self.kind == kind {
            return Some(true);
        }
        let mut next = Self::new(desc.width as u32, desc.height, kind)?;
        if let Some(word) = self.clear_rgba {
            if !submit(next.handle, word, None, None, None) {
                return Some(false);
            }
            unsafe { (*owner).frames.clears += 1 };
            next.clear_rgba = Some(word);
        } else {
            let len = desc.width as usize * desc.height as usize * 4;
            let mut color = Vec::new();
            color.try_reserve_exact(len).ok()?;
            color.resize(len, 0);
            if !(API.read)(self.handle, f::COLOR, &mut color) {
                return Some(false);
            }
            unsafe { (*owner).frames.reads += 1 };
            if !(API.write)(next.handle, f::COLOR, &color) {
                return Some(false);
            }
        }
        if !self.detach() {
            return Some(false);
        }
        next.dirty = self.dirty;
        *self = next;
        Some(true)
    }

    // All attachment changes run under the device scheduler lock.
    // The pinned allocation stays valid even when the CPU view is reused.
    fn detach(&mut self) -> bool {
        if let Some(pin) = &self.depth {
            let z = unsafe { &mut *pin.0 };
            // A later draw may already have moved Z to another target.
            if matches!(z.depth, Depth::Device(handle) if handle == self.handle) && !z.resolve() {
                unsafe { fail(z.header.owner, FAIL) };
                return false;
            }
        }
        self.depth = None;
        true
    }

    // Initialize from the authoritative plane. Ownership moves only
    // after submission so all color passes see the same starting values.
    fn attach(&mut self, pin: &Pin<Resource>) -> bool {
        if self.depth.as_ref().is_none_or(|old| old.0 != pin.0) {
            if !self.detach() {
                return false;
            }
            self.depth = Some(pin.clone());
        }
        let z = unsafe { &mut *pin.0 };
        match z.depth {
            Depth::Device(h) if h == self.handle => return true,
            Depth::Clear(value) => {
                let flags = if z.desc.format == D24S8 { 3 } else { 1 };
                if !z.clear_device(self.handle, None, value, flags) {
                    return false;
                }
            }
            _ => {
                if !z.resolve() || !z.upload_depth(self.handle) {
                    return false;
                }
            }
        }
        true
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.detach();
        (API.release_surface)(self.handle)
    }
}

fn submit(
    handle: u32,
    rgba: u32,
    area: Option<&Rect>,
    clip_z: Option<f32>,
    stencil: Option<u8>,
) -> bool {
    let Some(r) = area else {
        let [red, green, blue, alpha] =
            rgba.to_le_bytes().map(|n| (f32::from(n) / 255.0).to_bits());
        return (API.submit)(
            handle,
            &[f::CLEAR | 7 << 8, 1, red, green, blue, alpha, 0, 0],
        );
    };
    // Top-down scissor on one viewport-covering triangle. The clear has
    // no dependency on application pipeline, blend or viewport state.
    const TRI: usize = 3 * f::VERTEX_WORDS;
    let mut stream = [0u32; 2 + f::STATE_WORDS + TRI];
    stream[0] = f::STATE | (f::STATE_WORDS as u32) << 8;
    let state = &mut stream[1..=f::STATE_WORDS];
    state[0] = f::SCISSOR;
    if clip_z.is_some() {
        state[0] |= f::DEPTH_TEST | f::DEPTH_WRITE | 7 << f::DEPTH_FUNC_SHIFT;
    }
    if let Some(value) = stencil {
        let replace = f::stencil_face(7, [0, 0, 2], 255, 255);
        state[f::STENCIL_CW] = replace;
        state[f::STENCIL_CCW] = replace;
        state[f::STENCIL_REFS] = u32::from(value) * 0x101;
    } else if clip_z.is_none() {
        state[0] |= 15 << f::COLOR_MASK_SHIFT;
    }
    state[3] = r.left as u32 | (r.top as u32) << 16;
    state[4] = r.right as u32 | (r.bottom as u32) << 16;
    stream[1 + f::STATE_WORDS] = f::TRIANGLES | (TRI as u32) << 8;
    for (v, [x, y]) in stream[2 + f::STATE_WORDS..]
        .chunks_exact_mut(f::VERTEX_WORDS)
        .zip([[-1.0f32, -1.0], [3.0, -1.0], [-1.0, 3.0]])
    {
        v[..4].copy_from_slice(&[x, y, clip_z.unwrap_or(0.), 1.0].map(f32::to_bits));
        v[4] = rgba;
    }
    (API.submit)(handle, &stream)
}

fn swap_rb(word: u32) -> u32 {
    (word & 0xff00ff00) | ((word & 0xff) << 16) | ((word >> 16) & 0xff)
}
impl Resource {
    pub(in crate::dxgi::d3d12) fn resident(&self) -> bool {
        self.surface.is_some()
    }

    pub(in crate::dxgi::d3d12) fn texture_handle(
        &mut self,
        mips: Mips,
        other: Option<Mips>,
    ) -> Option<u32> {
        if let Some(texture) = self.sampled.iter().flatten().find(|t| t.1 == mips) {
            return Some(texture.0);
        }
        let base = level(&self.desc, mips.first);
        let (w, h) = (base.width as u32, base.height);
        if w > f::MAX_SIDE || h > f::MAX_SIDE || mips.count > f::MAX_LEVELS {
            return None;
        }
        // A draw can need two distinct views of this allocation. Preserve
        // the other range even when it was bound first on a previous draw.
        // Synchronous submission leaves all remaining slots free to reuse.
        let slot = usize::from(self.sampled[0].as_ref().is_some_and(|t| Some(t.1) == other));
        self.sampled[slot] = None;
        if other.is_none() {
            self.sampled[1] = None;
        }
        let (view, pixels) = self.input(mips);
        let layout = layout::decoded_layout(&view);
        let upload = TextureUpload::new(view.format)?;
        let format = upload.format();
        let mut converted = Vec::new();
        if !matches!(upload, TextureUpload::Direct(_)) {
            let words = w as usize * h as usize * format.words() as usize;
            converted.try_reserve_exact(words).ok()?;
        }
        let handle = (API.create_texture)(w, h, mips.count, format).filter(|&v| v != 0)?;
        let texture = Sampled(handle, mips);
        for i in 0..mips.count {
            let d = level(&layout, i);
            let count = d.width as usize * d.height as usize;
            let words = &pixels[offset(&layout, i) / 4..];
            converted.clear();
            let data = match upload {
                TextureUpload::Direct(_) => {
                    // SAFETY: Direct formats consist of whole words. Both
                    // u32 and [u8; 4] have four initialized bytes. Borrow
                    // just the current level, including both RGBA16 words.
                    let n = count * format.words() as usize;
                    unsafe { core::slice::from_raw_parts(words[..n].as_ptr().cast(), n) }
                }
                TextureUpload::Expand(color, _) => {
                    converted.extend(color.texels(words, count));
                    converted.as_slice()
                }
                TextureUpload::R16Unorm => {
                    converted.extend(TextureUpload::r16(words, count));
                    converted.as_slice()
                }
                TextureUpload::RgFloat(source) => {
                    converted.extend(TextureUpload::rg_float(words, count, source));
                    converted.as_slice()
                }
            };
            if !(API.upload_texture)(handle, i, data) {
                return None;
            }
        }
        self.sampled[slot] = Some(texture);
        unsafe {
            (*self.header.owner).frames.textures += 1;
        }
        Some(handle)
    }

    fn plane_bytes(&mut self) -> &mut [u8] {
        let bytes = chain_bytes(&self.desc) as usize;
        unsafe { core::slice::from_raw_parts_mut(self.memory, bytes) }
    }

    fn plane_words(&mut self) -> &mut [u32] {
        let count = self.texture_words();
        unsafe { core::slice::from_raw_parts_mut(self.memory.cast(), count) }
    }

    /// Only level-zero color surfaces have matching device storage.
    /// The recorder checked both boxes and their tightly packed byte offsets.
    pub(super) fn copy_color(
        &mut self,
        source: &Resource,
        [src, dst]: [usize; 2],
        [bytes, rows]: [usize; 2],
        [sp, dp]: [usize; 2],
    ) -> Option<bool> {
        let from = source.surface.as_ref()?;
        let to = self.surface.as_mut()?;
        if self.desc.levels != 1
            || source.desc.levels != 1
            || self.desc.format != source.desc.format
        {
            return None;
        }
        let unit = Color8::view(self.desc.format)?.bytes();
        let width = self.desc.width as u32;
        let height = self.desc.height;
        // CopyResource records the chain as one byte range with no pitch.
        let (rect, x, y) = if sp == 0 && dp == 0 {
            ([0, 0, width, height], 0, 0)
        } else {
            let at = |offset: usize, pitch: usize| {
                ((offset % pitch / unit) as u32, (offset / pitch) as u32)
            };
            let (u, v) = at(src, sp);
            let (x, y) = at(dst, dp);
            ([u, v, (bytes / unit) as u32, rows as u32], x, y)
        };
        if !crate::graphics_api::frame::copy_color(from.handle, rect, [to.handle, x, y])? {
            return Some(false);
        }
        to.dirty = true;
        to.clear_rgba = if rect[2..] == [width, height] {
            from.clear_rgba
        } else {
            None
        };
        self.sampled = [None, None];
        self.decoded.clear();
        unsafe { (*self.header.owner).frames.copies += 1 };
        Some(true)
    }

    // A CPU write discards device color. Preserve any attached depth
    // first so a failed read aborts execution before the next write.
    pub(super) fn discard_surface(&mut self) -> bool {
        if let Some(s) = &mut self.surface
            && !s.detach()
        {
            return false;
        }
        self.surface = None;
        true
    }

    fn upload_depth(&mut self, handle: u32) -> bool {
        if self.desc.format != D24S8 {
            return (API.write)(handle, f::DEPTH, self.plane_bytes());
        }
        // The scheduler holds exclusive access for the entire synchronous
        // transfer. Restore the host byte order on failure as well.
        for word in self.plane_words() {
            *word = word.rotate_left(8);
        }
        let ok = (API.write)(handle, f::DEPTH, self.plane_bytes());
        for word in self.plane_words() {
            *word = word.rotate_right(8);
        }
        ok
    }

    fn clear_device(&self, handle: u32, area: Option<&Rect>, word: u32, flags: u32) -> bool {
        let value = match self.desc.format {
            D16 => word as f32 / MAX16 as f32,
            D24S8 => (word & MAX24) as f32 / MAX24 as f32,
            _ => f32::from_bits(word),
        };
        let depth = flags & 1 != 0;
        let stencil = (flags & 2 != 0).then_some((word >> 24) as u8);
        let draw = depth && self.desc.format == D24S8 && draw_d24_clear(word & MAX24);
        let ok = if draw || area.is_some() {
            let full = Rect {
                left: 0,
                top: 0,
                right: self.desc.width as i32,
                bottom: self.desc.height as i32,
            };
            submit(
                handle,
                0,
                Some(area.unwrap_or(&full)),
                depth.then_some(value * 2. - 1.),
                stencil,
            )
        } else {
            let bits = f64::from(value.abs()).to_bits();
            let mask = flags << 1 | u32::from(stencil.unwrap_or(0)) << 8;
            (API.submit)(
                handle,
                &[
                    f::CLEAR | 7 << 8,
                    mask,
                    0,
                    0,
                    0,
                    0,
                    bits as u32,
                    (bits >> 32) as u32,
                ],
            )
        };
        if ok {
            let stats = unsafe { &mut (*self.header.owner).frames };
            stats.depth_clears += u64::from(depth);
            stats.stencil_clears += u64::from(stencil.is_some());
        }
        ok
    }

    pub(super) fn clear_plane(&mut self, r: &Rect, word: u32, planes: u32) -> bool {
        if r.left == r.right || r.top == r.bottom {
            return true;
        }
        self.sampled = [None, None];
        let (w, h) = (self.desc.width as u32, self.desc.height);
        let full = (r.left, r.top, r.right as u32, r.bottom as u32) == (0, 0, w, h);
        let mask = match (self.desc.format, planes) {
            (D24S8, 1) => MAX24,
            (D24S8, 2) => !MAX24,
            _ => u32::MAX,
        };
        if depth_format(self.desc.format) {
            // A whole-image clear of just one component still needs the
            // other component, even if it is only a pending clear.
            if full {
                if mask == u32::MAX {
                    self.depth = Depth::Clear(word);
                    return true;
                }
                if let Depth::Clear(old) = self.depth {
                    self.depth = Depth::Clear((old & !mask) | (word & mask));
                    return true;
                }
            }
            let value = f32::from_bits(word);
            if let Depth::Device(handle) = self.depth
                && (self.desc.format != D32 || ((value * 2. - 1.) + 1.) * 0.5 == value)
            {
                return self.clear_device(handle, (!full).then_some(r), word, planes);
            }
        } else {
            if full && self.surface.is_none() && w <= f::MAX_SIDE && h <= f::MAX_SIDE && available()
            {
                self.surface = Surface::new(w, h, f::DepthFormat::Float32);
            }
            if let Some(s) = &mut self.surface {
                if !submit(s.handle, word, (!full).then_some(r), None, None) {
                    return false;
                }
                s.dirty = true;
                s.clear_rgba = full.then_some(word);
                let stats = unsafe { &mut (*self.header.owner).frames };
                if full {
                    stats.clears += 1;
                } else {
                    stats.rectangles += 1;
                }
                return true;
            }
        }
        // Partial CPU clears must preserve untouched rows of either plane.
        if ((!full || mask != u32::MAX) && !self.resolve()) || !self.discard_surface() {
            return false;
        }
        let format = Color8::view(self.desc.format);
        if self.desc.format == D16 {
            let code = (word as u16).to_le_bytes();
            let pixels = self.plane_bytes().as_chunks_mut::<2>().0;
            for y in r.top as usize..r.bottom as usize {
                let start = y * w as usize;
                pixels[start + r.left as usize..start + r.right as usize].fill(code);
            }
        } else if let Some(format) = format
            && format.bytes() < 4
        {
            let row = w as usize * format.bytes();
            let start = r.left as usize * format.bytes();
            let end = r.right as usize * format.bytes();
            let [red, green, _, alpha] = word.to_le_bytes();
            let pixels = self.plane_bytes();
            for y in r.top as usize..r.bottom as usize {
                let span = &mut pixels[y * row + start..y * row + end];
                if format == Color8::Rg {
                    span.as_chunks_mut::<2>().0.fill([red, green]);
                } else {
                    span.fill(if format == Color8::Alpha { alpha } else { red });
                }
            }
        } else {
            let word = if format == Some(Color8::Bgra) {
                swap_rb(word)
            } else {
                word
            };
            let pixels = self.plane_words();
            for y in r.top as usize..r.bottom as usize {
                let start = y * w as usize;
                let row = &mut pixels[start + r.left as usize..start + r.right as usize];
                if mask == u32::MAX {
                    row.fill(word);
                } else {
                    for sample in row {
                        *sample = (*sample & !mask) | (word & mask);
                    }
                }
            }
        }
        true
    }

    // None selects software before the first submit. A failed transfer
    // or submit after preparation is a device error and cannot be replayed.
    fn device_draw(
        targets: &mut [Option<&mut Resource>; 8],
        formats: [Option<u32>; 8],
        shaders: &Shaders,
        geometry: &Geometry<'_>,
        depth: Option<&Pin<Resource>>,
    ) -> Option<bool> {
        for (target, format) in targets.iter().zip(formats) {
            if format.is_some() && !target.as_ref()?.resident() {
                return None;
            }
        }
        let mut passes = shaders.packets(geometry, formats)?;
        let first = passes.iter_mut().flatten().next()?;
        if first.batch.count == 0 {
            return Some(true);
        }
        // A mapped upload buffer can change on each submission. This
        // immutable lookup belongs to one draw and is released on every
        // return path, after the last synchronous packet using it.
        let lookup = if first.lookup.is_empty() {
            None
        } else {
            let w = first.lookup.len() as u32;
            let handle =
                (API.create_texture)(w, 1, 1, f::TextureFormat::Rgba8).filter(|&v| v != 0)?;
            let texture = Sampled(handle, Mips::BASE);
            if !(API.upload_texture)(handle, 0, &first.lookup) {
                return None;
            }
            first.stream[8] = handle;
            let owner = targets[0].as_ref()?.header.owner;
            unsafe { (*owner).frames.textures += 1 };
            Some(texture)
        };
        let z_test = first.stream[1] & f::DEPTH_TEST != 0;
        let stencil = first.stream[1 + f::STENCIL_CW] != 0;
        let plane = if z_test || stencil {
            let pin = depth?;
            let desc = unsafe { (*pin.0).desc };
            for (target, pass) in targets.iter_mut().zip(&passes) {
                if pass.is_some() {
                    let t = target.as_mut()?;
                    if !t.surface.as_mut()?.select_depth(&desc, t.header.owner)? {
                        return Some(false);
                    }
                }
            }
            // Attach every plane before drawing. The last pass supplies
            // the one authoritative result for subsequent depth users.
            for (target, pass) in targets.iter_mut().zip(&passes) {
                if pass.is_some() && !target.as_mut()?.surface.as_mut()?.attach(pin) {
                    return Some(false);
                }
            }
            Some(pin)
        } else {
            None
        };
        for (target, pass) in targets.iter_mut().zip(passes) {
            let Some(pass) = pass else { continue };
            let Some(t) = target else { return Some(false) };
            let Some(s) = &mut t.surface else {
                return Some(false);
            };
            if !(API.submit)(s.handle, &pass.stream) {
                return Some(false);
            }
            if let Some(pin) = plane {
                unsafe { (*pin.0).depth = Depth::Device(s.handle) };
            }
            s.dirty = true;
            s.clear_rgba = None;
            let stats = unsafe { &mut (*t.header.owner).frames };
            stats.draws += 1;
            stats.depth_draws += u64::from(z_test);
            stats.stencil_draws += u64::from(stencil);
            stats.blends += u64::from(pass.stream[1] & f::BLEND != 0);
            stats.textured += u64::from(geometry.inputs.device.is_some() || lookup.is_some());
            stats.triangles += pass.batch.count;
        }
        Some(true)
    }

    pub(in crate::dxgi::d3d12) fn draw(
        targets: &mut [Option<&mut Resource>; 8],
        shaders: &Shaders,
        geometry: &Geometry<'_>,
        depth: Option<&Pin<Resource>>,
    ) -> bool {
        let Some(first) = targets.iter().flatten().next() else {
            return false;
        };
        let owner = first.header.owner;
        let mut formats = [None; 8];
        let mut masked = None;
        for (i, view) in targets.iter_mut().enumerate() {
            let Some(t) = view else { continue };
            match shaders.color_mask(i, t.desc.format) {
                Some(0) if t.resident() => masked = Some((i, t.desc.format)),
                Some(0) | None => {}
                Some(_) => {
                    t.sampled = [None, None];
                    formats[i] = Some(t.desc.format);
                }
            }
        }
        // Depth and stencil tests still run when every color write is
        // masked. Keep one resident pass with a zero color mask for them.
        let mut passes = formats;
        if depth.is_some()
            && passes.iter().all(Option::is_none)
            && let Some((i, format)) = masked
        {
            passes[i] = Some(format);
        }
        if passes.iter().any(Option::is_some)
            && let Some(ok) = Self::device_draw(targets, passes, shaders, geometry, depth)
        {
            if !ok {
                unsafe { fail(owner, FAIL) };
            }
            return ok;
        }
        // A CPU draw runs the pixel shader and depth/stencil tests once.
        // Detaching color surfaces can resolve the shared plane, so finish
        // all of those transfers before borrowing its storage.
        let mut colors = [const { None }; 8];
        for (i, view) in targets.iter_mut().enumerate() {
            if let (Some(t), Some(format)) = (view, formats[i]) {
                if !t.resolve() || !t.discard_surface() {
                    unsafe { fail(owner, FAIL) };
                    return false;
                }
                colors[i] = Some((format, t.plane_words()));
            }
        }
        let z = if let Some(pin) = depth {
            let image = unsafe { &mut *pin.0 };
            if !image.resolve() {
                unsafe { fail(owner, FAIL) };
                return false;
            }
            Some((image.desc.format, image.plane_words()))
        } else {
            None
        };
        if !shaders.software(geometry, colors, z) {
            return false;
        }
        unsafe { (*owner).frames.software += 1 };
        true
    }

    pub(in crate::dxgi::d3d12) fn resolve(&mut self) -> bool {
        if depth_format(self.desc.format) {
            match self.depth {
                Depth::Host => return true,
                Depth::Clear(value) if self.desc.format == D16 => {
                    let code = (value as u16).to_le_bytes();
                    self.plane_bytes().as_chunks_mut::<2>().0.fill(code);
                }
                Depth::Clear(value) => self.plane_words().fill(value),
                Depth::Device(handle) => {
                    if !(API.read)(handle, f::DEPTH, self.plane_bytes()) {
                        return false;
                    }
                    if self.desc.format == D24S8 {
                        for word in self.plane_words() {
                            *word = word.rotate_right(8);
                        }
                    }
                    unsafe {
                        (*self.header.owner).frames.depth_reads += 1;
                    }
                }
            }
            self.depth = Depth::Host;
            return true;
        }
        let Some(s) = &mut self.surface else {
            return true;
        };
        if !s.dirty {
            return true;
        }
        let len = self.desc.width as usize * self.desc.height as usize;
        let Some(format) = Color8::view(self.desc.format) else {
            return false;
        };
        // A narrow resource can be smaller than the four-byte device
        // plane. Read into a separate allocation and commit only a
        // complete transfer. Full-width resources can receive it in place.
        let mut staging = Vec::<u32>::new();
        let data = if format.bytes() < 4 {
            if staging.try_reserve_exact(len).is_err() {
                return false;
            }
            staging.resize(len, 0);
            staging.as_mut_ptr().cast()
        } else {
            self.memory
        };
        let bytes = unsafe { core::slice::from_raw_parts_mut(data, len * 4) };
        if !(API.read)(s.handle, f::COLOR, bytes) {
            return false;
        }
        if !staging.is_empty() {
            let count = (len * format.bytes()).div_ceil(4);
            // The committed allocation includes the last partial word.
            let words = unsafe { core::slice::from_raw_parts_mut(self.memory.cast(), count) };
            format.store_bgra(words, &staging);
        } else if format == Color8::Rgba {
            let pixels = unsafe { core::slice::from_raw_parts_mut(self.memory.cast::<u32>(), len) };
            for p in pixels {
                *p = swap_rb(*p);
            }
        }
        s.dirty = false;
        unsafe {
            (*self.header.owner).frames.reads += 1;
        }
        true
    }
    pub(in crate::dxgi::d3d12) fn show(&self, window: Handle) -> bool {
        if let Some(s) = &self.surface
            && let Ok(w) = u32::try_from(window)
            && matches!((API.present)(s.handle, w), Present::Shown)
        {
            unsafe {
                (*self.header.owner).frames.direct += 1;
            }
            return true;
        }
        false
    }
}
