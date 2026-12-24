//! Textures, surfaces, vertex and index buffers. Color images hold BGRA words.
//! Every texture level has a stable surface identity. Its references,
//! like those of the back buffer, belong to the container.
//!
//! COM references and device bindings are separate. A resource whose last
//! COM reference is gone survives while the device still binds it, but no
//! longer holds a reference on the device. Binding changes and the final
//! COM release run under the device lock, so exactly one path frees it.
mod blocks;
mod packed;
#[cfg(target_arch = "x86")]
mod v8;
use super::device::{self, Device, lock};
use super::*;
use crate::{Point, Rect};
use alloc::vec::Vec;
use core::ffi::c_void;
#[cfg(target_arch = "x86")]
pub(super) use v8::copy_rects;

pub(super) const MAX_EXTENT: u32 = 8192;
const LOCK_READONLY: u32 = 0x10;
const LOCK_NO_DIRTY_UPDATE: u32 = 0x8000;

pub(super) struct Image {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) format: u32,
    pub(super) pixels: Vec<u32>,
    // Original lock bytes for block-compressed and packed textures.
    blocks: Vec<u8>,
    written: Option<[u32; 4]>,
    pub(super) locked: bool,
    pub(super) changed: bool,
    /// Each color level owns its device allocation even across CPU locks.
    /// The bound depth image can still refer to the other plane.
    pub(super) surface: Option<raster::frames::Surface>,
    /// The frame surface holding current contents, or zero for CPU only.
    pub(super) device: u32,
    /// A readback copied the device color without changing either plane.
    /// Only meaningful while the device handle is live.
    pub(super) mirrored: bool,
}

impl Image {
    pub(super) const fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            format: FMT_UNKNOWN,
            pixels: Vec::new(),
            blocks: Vec::new(),
            written: None,
            locked: false,
            changed: false,
            surface: None,
            device: 0,
            mirrored: false,
        }
    }
    pub(super) fn new(width: u32, height: u32, format: u32) -> Result<Self, i32> {
        if !color_format(format) {
            return Err(INVALID);
        }
        Self::storage(width, height, format)
    }
    fn storage(width: u32, height: u32, format: u32) -> Result<Self, i32> {
        if !(1..=MAX_EXTENT).contains(&width) || !(1..=MAX_EXTENT).contains(&height) {
            return Err(INVALID);
        }
        let count = width as usize * height as usize;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(count).map_err(|_| MEMORY)?;
        pixels.resize(count, Self::fill(format));
        Ok(Self {
            width,
            height,
            format,
            pixels,
            blocks: Vec::new(),
            written: None,
            locked: false,
            changed: false,
            surface: None,
            device: 0,
            mirrored: false,
        })
    }
    /// Read-only transfers keep a valid device copy for Present or a
    /// subsequent draw. A failed transfer never validates the CPU copy.
    #[must_use]
    pub(super) fn snapshot(&mut self) -> bool {
        if self.device != 0 && !self.mirrored {
            if !super::raster::frames::read(self) {
                return false;
            }
            self.mirrored = true;
        }
        true
    }

    /// Take CPU ownership before writes, locks or releasing the device
    /// surface. No further read is needed after a read-only transfer.
    #[must_use]
    pub(super) fn sync(&mut self) -> bool {
        if !self.snapshot() {
            return false;
        }
        self.device = 0;
        self.mirrored = false;
        true
    }
    /// Bits forced on every store. X8 surfaces keep an opaque alpha byte so
    /// presentation and copies never depend on the undefined channel.
    pub(super) const fn fill(format: u32) -> u32 {
        if format == FMT_X8R8G8B8 {
            0xff00_0000
        } else {
            0
        }
    }
    pub(super) fn bytes(&self) -> usize {
        self.pixels.len() * 4 + self.blocks.len()
    }
    fn whole(&self) -> [u32; 4] {
        [0, 0, self.width, self.height]
    }
    /// Validates an optional RECT against this image.
    pub(super) unsafe fn area(&self, rect: *const Rect) -> Option<[u32; 4]> {
        if rect.is_null() {
            return Some(self.whole());
        }
        let r = unsafe { rect.read_unaligned() };
        (r.left >= 0
            && r.top >= 0
            && r.left < r.right
            && r.top < r.bottom
            && r.right as u32 <= self.width
            && r.bottom as u32 <= self.height)
            .then_some([r.left as u32, r.top as u32, r.right as u32, r.bottom as u32])
    }
}

#[repr(C)]
pub(super) struct Level {
    table: *const Method,
    resource: *mut Resource,
    index: u32,
}

impl Level {
    fn new(resource: *mut Resource, table: *const Method) -> Self {
        Self {
            table,
            resource,
            index: 0,
        }
    }
    pub(super) unsafe fn device(this: *const Level) -> *mut Device {
        unsafe { (*(*this).resource).device }
    }
    pub(super) unsafe fn resource(this: *const Level) -> *mut Resource {
        unsafe { (*this).resource }
    }
    pub(super) unsafe fn image(this: *const Level) -> *mut Image {
        unsafe {
            let r = (*this).resource;
            // Only surface_at exposes these levels. Both vectors are
            // fixed at creation and share the container lifetime.
            match (*this).index {
                0 => &raw mut (*r).image,
                i => (*r).mips.as_mut_ptr().add(i as usize - 1),
            }
        }
    }
    pub(super) unsafe fn usage(this: *const Level) -> u32 {
        unsafe { (*(*this).resource).usage }
    }
    pub(super) unsafe fn pool(this: *const Level) -> u32 {
        unsafe { (*(*this).resource).pool }
    }
    unsafe fn lockable(this: *const Level) -> bool {
        unsafe { (*(*this).resource).lockable }
    }
}

#[repr(C)]
pub(crate) struct Resource {
    table: *const Method,
    refs: AtomicU32,
    pub(super) binds: u32,
    pub(super) device: *mut Device,
    pub(super) kind: u32,
    pub(super) usage: u32,
    pub(super) pool: u32,
    /// FVF on vertex buffers, D3DFORMAT on index buffers.
    pub(super) buffer_format: u32,
    pub(super) image: Image,
    pub(super) bytes: Vec<u8>,
    pub(super) locks: u32,
    dirty: Option<[u32; 4]>,
    lockable: bool,
    swap_chain: bool,
    pub(super) level: Level,
    mips: Vec<Image>,
    surfaces: Vec<Level>,
    auto_filter: u32,
    pub(super) lod: u32,
    priority: u32,
    /// Device copy of the first levels and whether every texel is opaque.
    /// Every write to texel storage drops it.
    pub(super) frame: Option<(deados_softgl::frames::DeviceTexture, bool)>,
}

impl Resource {
    // Generated storage is sampled and charged, but has no COM surfaces.
    fn visible_last(&self) -> u32 {
        self.surfaces.len() as u32
    }

    pub(super) fn generate(&mut self, device: &mut deados_softgl::CoverageSource) -> bool {
        use deados_softgl::MipFilter;
        if self.usage & USAGE_AUTOGEN == 0 || !self.image.changed {
            return true;
        }
        if self.image.locked || !self.image.snapshot() {
            return false;
        }
        self.frame = None;
        let filter = if self.auto_filter == 1 {
            MipFilter::Point
        } else {
            MipFilter::Linear
        };
        let mut src = &self.image;
        for dst in &mut self.mips {
            if device
                .reduce(
                    [src.width as usize, src.height as usize],
                    &src.pixels,
                    &mut dst.pixels,
                    filter,
                )
                .is_none()
            {
                return false;
            }
            src = dst;
        }
        self.image.changed = false;
        true
    }

    pub(super) fn last(&self) -> u32 {
        self.mips.len() as u32
    }

    /// Make the CPU sampler and texture encoder see current render targets.
    pub(super) fn snapshot_levels(&mut self, levels: u32) -> bool {
        core::iter::once(&mut self.image)
            .chain(&mut self.mips)
            .take(levels as usize)
            .all(Image::snapshot)
    }

    /// The device handle for the first `levels` levels of a 2D texture
    /// and whether every texel is opaque, uploading after any change.
    pub(super) fn frame_texture(&mut self, levels: u32, srgb: bool) -> Option<(u32, bool)> {
        use deados_softgl::frames::create_texture;
        if let Some((t, opaque)) = &self.frame
            // A non-mip draw reads only the base of a cached chain.
            // Opacity across the full chain is conservative for its base.
            && (t.levels == levels || levels == 1)
            && t.format == deados_abi::graphics::frame::TextureFormat::rgba8(srgb)
        {
            return Some((t.handle, *opaque));
        }
        self.frame = None;
        let max = deados_abi::graphics::frame::MAX_SIDE;
        if self.kind != RTYPE_TEXTURE
            || levels == 0
            || levels > self.last() + 1
            || self.image.width > max
            || self.image.height > max
        {
            return None;
        }
        let force = Image::fill(self.image.format);
        if levels == 1 && !srgb && self.image.device != 0 {
            let rect = [0, 0, self.image.width, self.image.height];
            if let Some(view) = raster::frames::snapshot(self.image.device, rect).ok()? {
                let handle = view.handle;
                self.frame = Some((view, force != 0));
                return Some((handle, force != 0));
            }
        }
        if !self.snapshot_levels(levels) {
            return None;
        }
        let mut opaque = true;
        let mut texels: Vec<Vec<[u8; 4]>> = Vec::new();
        texels.try_reserve_exact(levels as usize).ok()?;
        for i in 0..levels {
            let image = self.image_at(i);
            let mut level = Vec::new();
            level.try_reserve_exact(image.pixels.len()).ok()?;
            level.extend(image.pixels.iter().map(|&p| {
                let [b, g, r, a] = (p | force).to_le_bytes();
                opaque &= a == 255;
                [r, g, b, a]
            }));
            texels.push(level);
        }
        let mut refs: [&[[u8; 4]]; 12] = [&[]; 12];
        for (dst, level) in refs.iter_mut().zip(&texels) {
            *dst = level;
        }
        let size = [self.image.width as usize, self.image.height as usize];
        let texture = create_texture(size, &refs[..levels as usize], srgb)?;
        let handle = texture.handle;
        self.frame = Some((texture, opaque));
        Some((handle, opaque))
    }

    pub(super) fn image_at(&self, index: u32) -> &Image {
        if index == 0 {
            &self.image
        } else {
            &self.mips[index as usize - 1]
        }
    }

    pub(super) fn locked(&self) -> bool {
        self.image.locked || self.mips.iter().any(|m| m.locked)
    }

    // The returned COM pointer is valid while a binding or reference
    // retains the resource. All storage is immutable in size.
    unsafe fn surface_at(this: *mut Self, index: u32) -> Option<*mut Level> {
        unsafe {
            if index == 0 {
                Some(&raw mut (*this).level)
            } else if index as usize <= (*this).surfaces.len() {
                Some((*this).surfaces.as_ptr().add(index as usize - 1).cast_mut())
            } else {
                None
            }
        }
    }
}

fn charged(pool: u32) -> bool {
    matches!(pool, POOL_DEFAULT | POOL_MANAGED)
}

#[derive(Clone, Copy, PartialEq)]
enum Initial {
    Caller,
    // Implicit buffers have a device binding but no external COM reference.
    // Charge their combined cost against the storage surviving reset.
    Bound { retained: usize },
}

/// Creates a resource. The caller holds the device lock.
unsafe fn make(
    device: *mut Device,
    kind: u32,
    usage: u32,
    pool: u32,
    buffer_format: u32,
    image: Image,
    bytes: Vec<u8>,
    lockable: bool,
    levels: u32,
    initial: Initial,
) -> Result<*mut Resource, i32> {
    let d = unsafe { &mut *device };
    // Even with original blocks and decoded pixels the largest chain fits 32 bits.
    let mut cost = image.bytes() + bytes.len();
    let size = |i: u32| ((image.width >> i).max(1), (image.height >> i).max(1));
    for i in 1..levels {
        let (w, h) = size(i);
        cost += Image::texture_bytes(w, h, image.format, pool, lockable);
    }
    let retained = match initial {
        Initial::Bound { retained } => retained,
        Initial::Caller => d.memory,
    };
    if charged(pool) && retained + cost > device::BUDGET {
        return Err(VIDEO_MEMORY);
    }
    // Do all fallible work before publishing a handle, charging the
    // device, or acquiring the device reference.
    let mut mips = Vec::new();
    let mut surfaces = Vec::new();
    mips.try_reserve_exact(levels as usize - 1)
        .map_err(|_| MEMORY)?;
    let exposed = if usage & USAGE_AUTOGEN == 0 {
        levels
    } else {
        1
    };
    surfaces
        .try_reserve_exact(exposed as usize - 1)
        .map_err(|_| MEMORY)?;
    for i in 1..levels {
        let (w, h) = size(i);
        mips.push(Image::texture(w, h, image.format, pool, lockable)?);
    }
    let surface_table = SURFACE_METHODS.as_ptr();
    #[cfg(target_arch = "x86")]
    let surface_table = if d.api == Api::Eight {
        v8::SURFACE_METHODS.as_ptr()
    } else {
        surface_table
    };
    let table = match kind {
        #[cfg(target_arch = "x86")]
        RTYPE_TEXTURE if d.api == Api::Eight => v8::TEXTURE_METHODS.as_ptr(),
        RTYPE_TEXTURE => TEXTURE_METHODS.as_ptr(),
        RTYPE_VERTEXBUFFER => VERTEX_METHODS.as_ptr(),
        RTYPE_INDEXBUFFER => INDEX_METHODS.as_ptr(),
        _ => surface_table,
    };
    let this = unsafe { alloc(Layout::new::<Resource>()) }.cast::<Resource>();
    if this.is_null() {
        return Err(MEMORY);
    }
    for index in 1..exposed {
        surfaces.push(Level {
            index,
            ..Level::new(this, surface_table)
        });
    }
    // New textures are entirely dirty for UpdateTexture.
    let dirty = (kind == RTYPE_TEXTURE).then(|| image.whole());
    unsafe {
        this.write(Resource {
            table,
            refs: AtomicU32::new(u32::from(initial == Initial::Caller)),
            binds: u32::from(initial != Initial::Caller),
            device,
            kind,
            usage,
            pool,
            buffer_format,
            image,
            bytes,
            locks: 0,
            dirty,
            lockable,
            swap_chain: false,
            level: Level::new(this, surface_table),
            mips,
            surfaces,
            auto_filter: 2,
            lod: 0,
            priority: 0,
            frame: None,
        });
    }
    if charged(pool) {
        d.memory += cost;
        if pool == POOL_MANAGED {
            d.managed_memory += cost;
        }
    }
    if initial == Initial::Caller {
        if pool == POOL_DEFAULT {
            d.defaults += 1;
        }
        unsafe { device::add(device) };
    }
    Ok(this)
}

/// Frees a resource with no references and no bindings. The caller holds
/// the device lock or owns the dying device.
unsafe fn destroy(this: *mut Resource) {
    unsafe {
        let d = &mut *(*this).device;
        if charged((*this).pool) {
            let cost = (*this).image.bytes()
                + (*this).bytes.len()
                + (*this).mips.iter().map(Image::bytes).sum::<usize>();
            d.memory -= cost;
            if (*this).pool == POOL_MANAGED {
                d.managed_memory -= cost;
            }
        }
        core::ptr::drop_in_place(this);
        dealloc(this.cast(), Layout::new::<Resource>());
    }
}

/// Records a device binding. The caller holds the device lock.
pub(super) unsafe fn bind(this: *mut Resource) {
    if !this.is_null() {
        unsafe { (*this).binds += 1 };
    }
}
/// Drops a device binding and frees an unreferenced resource.
pub(super) unsafe fn unbind(this: *mut Resource) {
    if this.is_null() {
        return;
    }
    unsafe {
        (*this).binds -= 1;
        if (*this).binds == 0 && (*this).refs.load(Ordering::Acquire) == 0 {
            destroy(this);
        }
    }
}

pub(super) unsafe extern "system" fn add(this: *mut Resource) -> u32 {
    unsafe {
        let previous = (*this).refs.fetch_add(1, Ordering::Relaxed);
        // A bound resource can regain a reference through a Get method.
        if previous == 0 {
            // Only a getter under the device lock can revive a binding.
            if (*this).pool == POOL_DEFAULT {
                (*(*this).device).defaults += 1;
            }
            device::add((*this).device);
        }
        previous + 1
    }
}
pub(super) unsafe extern "system" fn release(this: *mut Resource) -> u32 {
    unsafe {
        let device = (*this).device;
        let remaining = {
            let _guard = lock(device);
            let n = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
            if n == 0 {
                if (*this).pool == POOL_DEFAULT {
                    (*device).defaults -= 1;
                }
                if (*this).binds == 0 {
                    destroy(this);
                }
            }
            n
        };
        if remaining == 0 {
            device::release(device);
        }
        remaining
    }
}
unsafe fn interface(
    this: *mut c_void,
    ids: &[Guid],
    id: *const Guid,
    out: *mut usize,
    add: impl FnOnce(),
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(0);
        if id.is_null() || !ids.contains(&id.read_unaligned()) {
            return NO_INTERFACE;
        }
        add();
        out.write(this as usize);
    }
    OK
}
unsafe extern "system" fn texture_query(
    this: *mut Resource,
    id: *const Guid,
    out: *mut usize,
) -> i32 {
    unsafe {
        #[cfg(target_arch = "x86")]
        if (*(*this).device).api == Api::Eight {
            return v8::query(this, id, out);
        }
        interface(
            this.cast(),
            &[UNKNOWN, RESOURCE, BASE_TEXTURE, TEXTURE],
            id,
            out,
            || {
                add(this);
            },
        )
    }
}
unsafe extern "system" fn buffer_query(
    this: *mut Resource,
    id: *const Guid,
    out: *mut usize,
) -> i32 {
    unsafe {
        #[cfg(target_arch = "x86")]
        if (*(*this).device).api == Api::Eight {
            return v8::query(this, id, out);
        }
        interface(
            this.cast(),
            &[
                UNKNOWN,
                RESOURCE,
                if (*this).kind == RTYPE_INDEXBUFFER {
                    INDEX_BUFFER
                } else {
                    VERTEX_BUFFER
                },
            ],
            id,
            out,
            || {
                add(this);
            },
        )
    }
}
unsafe extern "system" fn get_device(this: *mut Resource, out: *mut *mut Device) -> i32 {
    unsafe { device::share((*this).device, out) }
}
unsafe extern "system" fn missing_data(
    _: usize,
    _: *const Guid,
    _: *mut c_void,
    _: *mut u32,
) -> i32 {
    NOT_FOUND
}
unsafe extern "system" fn missing_free(_: usize, _: *const Guid) -> i32 {
    NOT_FOUND
}
unsafe extern "system" fn set_priority(this: *mut Resource, value: u32) -> u32 {
    let _guard = unsafe { lock((*this).device) };
    unsafe {
        if (*this).pool != POOL_MANAGED {
            return 0;
        }
        core::mem::replace(&mut (*this).priority, value)
    }
}
unsafe extern "system" fn get_priority(this: *mut Resource) -> u32 {
    unsafe { (*this).priority }
}
unsafe extern "system" fn preload(_: usize) {}
unsafe extern "system" fn get_type(this: *mut Resource) -> u32 {
    unsafe { (*this).kind }
}
unsafe extern "system" fn set_lod(this: *mut Resource, value: u32) -> u32 {
    unsafe {
        let _guard = lock((*this).device);
        if (*this).pool != POOL_MANAGED {
            return 0;
        }
        let lod = value.min((*this).visible_last());
        core::mem::replace(&mut (*this).lod, lod)
    }
}
unsafe extern "system" fn get_lod(this: *mut Resource) -> u32 {
    unsafe {
        let _guard = lock((*this).device);
        (*this).lod
    }
}
unsafe extern "system" fn level_count(this: *mut Resource) -> u32 {
    unsafe {
        let _guard = lock((*this).device);
        (*this).visible_last() + 1
    }
}
unsafe extern "system" fn set_autogen_filter(this: *mut Resource, filter: u32) -> i32 {
    unsafe {
        let _guard = lock((*this).device);
        if (*this).usage & USAGE_AUTOGEN == 0 {
            return OK;
        }
        if !matches!(filter, 1 | 2) {
            return INVALID;
        }
        (*this).image.changed |= (*this).auto_filter != filter;
        (*this).auto_filter = filter;
    }
    OK
}
unsafe extern "system" fn autogen_filter(this: *mut Resource) -> u32 {
    unsafe {
        let _guard = lock((*this).device);
        (*this).auto_filter
    }
}
unsafe extern "system" fn generate_mips(this: *mut Resource) {
    unsafe {
        let device = (*this).device;
        let _guard = lock(device);
        (*this).generate(&mut (*device).coverage);
    }
}

fn describe(image: &Image, kind: u32, usage: u32, pool: u32) -> SurfaceDesc {
    SurfaceDesc {
        format: image.format,
        kind,
        usage,
        pool,
        multi_sample_type: 0,
        multi_sample_quality: 0,
        width: image.width,
        height: image.height,
    }
}
unsafe extern "system" fn level_desc(
    this: *mut Resource,
    level: u32,
    out: *mut SurfaceDesc,
) -> i32 {
    unsafe {
        let _guard = lock((*this).device);
        let r = &*this;
        if level > r.visible_last() {
            return INVALID;
        }
        write(
            out,
            describe(r.image_at(level), RTYPE_SURFACE, r.usage, r.pool),
        )
    }
}
unsafe extern "system" fn surface_level(
    this: *mut Resource,
    level: u32,
    out: *mut *mut Level,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(core::ptr::null_mut());
        let _guard = lock((*this).device);
        let Some(surface) = Resource::surface_at(this, level) else {
            return INVALID;
        };
        add(this);
        out.write(surface);
    }
    OK
}

/// Both texture and surface lock/unlock entry points hold the device
/// lock through level selection and the lock state transition.
/// Default-pool textures are lockable only when dynamic;
/// render targets and the back buffer only when created lockable.
unsafe fn lock_pixels(
    level: *mut Level,
    out: *mut LockedRect,
    rect: *const Rect,
    flags: u32,
) -> i32 {
    unsafe {
        if out.is_null() {
            return INVALID;
        }
        let image = &mut *Level::image(level);
        let Some(area) = image.area(rect) else {
            return INVALID;
        };
        if image.locked || !Level::lockable(level) {
            return INVALID;
        }
        if !image.sync() {
            return DEVICE_LOST;
        }
        let resource = Level::resource(level);
        if (*resource).kind == RTYPE_TEXTURE
            && (*level).index == 0
            && flags & (LOCK_READONLY | LOCK_NO_DIRTY_UPDATE) == 0
        {
            dirty(resource, area);
        }
        image.changed |= flags & LOCK_READONLY == 0;
        if flags & LOCK_READONLY == 0 {
            (*resource).frame = None;
        }
        image.locked = true;
        let (pitch, bits) = if let Some(fmt) = compression(image.format) {
            let pitch = blocks::pitch(image.width, fmt);
            let offset = area[1] as usize / 4 * pitch + area[0] as usize / 4 * fmt.bytes();
            if flags & LOCK_READONLY == 0 {
                image.written = Some(area);
            }
            (pitch, image.blocks.as_mut_ptr().add(offset).cast())
        } else if packed_color(image.format) {
            let pitch = image.width as usize * 2;
            let offset = area[1] as usize * pitch + area[0] as usize * 2;
            if flags & LOCK_READONLY == 0 {
                image.written = Some(area);
            }
            (pitch, image.blocks.as_mut_ptr().add(offset).cast())
        } else {
            let offset = area[1] as usize * image.width as usize + area[0] as usize;
            (
                image.width as usize * 4,
                image.pixels.as_mut_ptr().add(offset).cast(),
            )
        };
        out.write_unaligned(LockedRect {
            pitch: pitch as i32,
            bits,
        });
    }
    OK
}
unsafe fn unlock_pixels(level: *mut Level) -> i32 {
    unsafe {
        let image = &mut *Level::image(level);
        if !image.locked {
            return INVALID;
        }
        if let Some(area) = image.written.take() {
            image.decode_written(area);
        }
        image.locked = false;
    }
    OK
}
unsafe fn dirty(this: *mut Resource, area: [u32; 4]) {
    let region = unsafe { &mut (*this).dirty };
    *region = Some(match *region {
        None => area,
        Some(d) => [
            d[0].min(area[0]),
            d[1].min(area[1]),
            d[2].max(area[2]),
            d[3].max(area[3]),
        ],
    });
}
unsafe extern "system" fn texture_lock(
    this: *mut Resource,
    level: u32,
    out: *mut LockedRect,
    rect: *const Rect,
    flags: u32,
) -> i32 {
    unsafe {
        let _guard = lock((*this).device);
        let Some(surface) = Resource::surface_at(this, level) else {
            return INVALID;
        };
        lock_pixels(surface, out, rect, flags)
    }
}
unsafe extern "system" fn texture_unlock(this: *mut Resource, level: u32) -> i32 {
    unsafe {
        let _guard = lock((*this).device);
        let Some(surface) = Resource::surface_at(this, level) else {
            return INVALID;
        };
        unlock_pixels(surface)
    }
}
unsafe extern "system" fn add_dirty(this: *mut Resource, rect: *const Rect) -> i32 {
    unsafe {
        let _guard = lock((*this).device);
        let Some(area) = (*this).image.area(rect) else {
            return INVALID;
        };
        dirty(this, area);
    }
    OK
}

unsafe extern "system" fn surface_query(this: *mut Level, id: *const Guid, out: *mut usize) -> i32 {
    unsafe {
        interface(this.cast(), &[UNKNOWN, RESOURCE, SURFACE], id, out, || {
            surface_add(this);
        })
    }
}
pub(super) unsafe extern "system" fn surface_add(this: *mut Level) -> u32 {
    unsafe { add((*this).resource) }
}
pub(super) unsafe extern "system" fn surface_release(this: *mut Level) -> u32 {
    unsafe { release((*this).resource) }
}
unsafe extern "system" fn surface_device(this: *mut Level, out: *mut *mut Device) -> i32 {
    unsafe { device::share(Level::device(this), out) }
}
unsafe extern "system" fn surface_set_priority(this: *mut Level, value: u32) -> u32 {
    unsafe {
        let r = (*this).resource;
        if (*r).kind == RTYPE_SURFACE && !(*r).swap_chain {
            set_priority(r, value)
        } else {
            0
        }
    }
}
unsafe extern "system" fn surface_get_priority(this: *mut Level) -> u32 {
    unsafe {
        let r = (*this).resource;
        if (*r).kind == RTYPE_SURFACE {
            (*r).priority
        } else {
            0
        }
    }
}
unsafe extern "system" fn surface_type(_: *mut Level) -> u32 {
    RTYPE_SURFACE
}
unsafe extern "system" fn container(this: *mut Level, id: *const Guid, out: *mut usize) -> i32 {
    unsafe {
        let r = (*this).resource;
        if (*r).swap_chain && !(*(*r).device).api.is_eight() {
            device::chain_query((*r).device, id, out)
        } else if (*r).kind == RTYPE_TEXTURE {
            texture_query(r, id, out)
        } else {
            device::query((*r).device, id, out)
        }
    }
}
unsafe extern "system" fn surface_desc(this: *mut Level, out: *mut SurfaceDesc) -> i32 {
    unsafe {
        let _guard = lock(Level::device(this));
        let image = &*Level::image(this);
        write(
            out,
            describe(image, RTYPE_SURFACE, Level::usage(this), Level::pool(this)),
        )
    }
}
unsafe extern "system" fn surface_lock(
    this: *mut Level,
    out: *mut LockedRect,
    rect: *const Rect,
    flags: u32,
) -> i32 {
    unsafe {
        let _guard = lock(Level::device(this));
        lock_pixels(this, out, rect, flags)
    }
}
unsafe extern "system" fn surface_unlock(this: *mut Level) -> i32 {
    unsafe {
        let _guard = lock(Level::device(this));
        unlock_pixels(this)
    }
}

unsafe extern "system" fn buffer_lock(
    this: *mut Resource,
    offset: u32,
    size: u32,
    out: *mut *mut u8,
    _flags: u32,
) -> i32 {
    unsafe {
        let _guard = lock((*this).device);
        if out.is_null() {
            return INVALID;
        }
        let length = (*this).bytes.len();
        let offset = offset as usize;
        let size = if size == 0 {
            length.saturating_sub(offset)
        } else {
            size as usize
        };
        if offset.checked_add(size).is_none_or(|end| end > length) {
            return INVALID;
        }
        (*this).locks += 1;
        out.write((*this).bytes.as_mut_ptr().add(offset));
    }
    OK
}
unsafe extern "system" fn buffer_unlock(this: *mut Resource) -> i32 {
    unsafe {
        let _guard = lock((*this).device);
        if (*this).locks == 0 {
            return INVALID;
        }
        (*this).locks -= 1;
    }
    OK
}
unsafe extern "system" fn vertex_desc(this: *mut Resource, out: *mut VertexBufferDesc) -> i32 {
    unsafe {
        let r = &*this;
        write(
            out,
            VertexBufferDesc {
                format: FMT_VERTEXDATA,
                kind: RTYPE_VERTEXBUFFER,
                usage: r.usage,
                pool: r.pool,
                size: r.bytes.len() as u32,
                fvf: r.buffer_format,
            },
        )
    }
}

static TEXTURE_METHODS: [Method; 22] = [
    Method(texture_query as _),
    Method(add as _),
    Method(release as _),
    Method(get_device as _),
    Method(no5 as _), // SetPrivateData
    Method(missing_data as _),
    Method(missing_free as _),
    Method(set_priority as _),
    Method(get_priority as _),
    Method(preload as _),
    Method(get_type as _),
    Method(set_lod as _),
    Method(get_lod as _),
    Method(level_count as _),
    Method(set_autogen_filter as _),
    Method(autogen_filter as _),
    Method(generate_mips as _),
    Method(level_desc as _),
    Method(surface_level as _),
    Method(texture_lock as _),
    Method(texture_unlock as _),
    Method(add_dirty as _),
];
static SURFACE_METHODS: [Method; 17] = [
    Method(surface_query as _),
    Method(surface_add as _),
    Method(surface_release as _),
    Method(surface_device as _),
    Method(no5 as _), // SetPrivateData
    Method(missing_data as _),
    Method(missing_free as _),
    Method(surface_set_priority as _),
    Method(surface_get_priority as _),
    Method(preload as _),
    Method(surface_type as _),
    Method(container as _),
    Method(surface_desc as _),
    Method(surface_lock as _),
    Method(surface_unlock as _),
    Method(no2 as _), // GetDC
    Method(no2 as _), // ReleaseDC
];
unsafe extern "system" fn index_desc(this: *mut Resource, out: *mut IndexBufferDesc) -> i32 {
    unsafe {
        let r = &*this;
        write(
            out,
            IndexBufferDesc {
                format: r.buffer_format,
                kind: RTYPE_INDEXBUFFER,
                usage: r.usage,
                pool: r.pool,
                size: r.bytes.len() as u32,
            },
        )
    }
}

static INDEX_METHODS: [Method; 14] = buffer_methods(Method(index_desc as _));
static VERTEX_METHODS: [Method; 14] = buffer_methods(Method(vertex_desc as _));
const fn buffer_methods(desc: Method) -> [Method; 14] {
    [
        Method(buffer_query as _),
        Method(add as _),
        Method(release as _),
        Method(get_device as _),
        Method(no5 as _), // SetPrivateData
        Method(missing_data as _),
        Method(missing_free as _),
        Method(set_priority as _),
        Method(get_priority as _),
        Method(preload as _),
        Method(get_type as _),
        Method(buffer_lock as _),
        Method(buffer_unlock as _),
        desc,
    ]
}

// Device entry points that create or copy resources.

pub(super) unsafe extern "system" fn create_texture(
    device: *mut Device,
    width: u32,
    height: u32,
    levels: u32,
    usage: u32,
    format: u32,
    pool: u32,
    out: *mut *mut Resource,
    shared: *mut usize,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        // The NT 10 runtime leaves the texture and vertex buffer outputs
        // untouched on Ex managed-pool rejection. Index buffers clear it.
        if pool == POOL_MANAGED && (*device).api == Api::Ex {
            return INVALID;
        }
        out.write(core::ptr::null_mut());
        let _guard = lock(device);
        let full = width.max(height).max(1).ilog2() + 1;
        let auto = usage & USAGE_AUTOGEN != 0;
        let invalid = !shared.is_null()
            || levels > full
            || (auto && (levels > 1 || pool == POOL_SYSTEMMEM))
            || usage & !(USAGE_RENDERTARGET | USAGE_DYNAMIC | USAGE_AUTOGEN) != 0
            || (usage & USAGE_RENDERTARGET != 0 && pool != POOL_DEFAULT)
            || (usage & USAGE_DYNAMIC != 0 && pool == POOL_MANAGED)
            || (pool == POOL_SCRATCH && usage != 0)
            || pool > POOL_SCRATCH;
        if invalid {
            return INVALID;
        }
        let compressed = compression(format).is_some();
        let sampled_only = compressed || packed_color(format);
        if (compressed && (width | height) & 3 != 0)
            || (sampled_only && usage & USAGE_RENDERTARGET != 0)
        {
            return INVALID;
        }
        let lockable = pool != POOL_DEFAULT || usage & USAGE_DYNAMIC != 0;
        let image = match Image::texture(width, height, format, pool, lockable) {
            Ok(image) => image,
            Err(e) => return e,
        };
        let levels = if auto && sampled_only {
            1
        } else if auto || levels == 0 {
            full
        } else {
            levels
        };
        match make(
            device,
            RTYPE_TEXTURE,
            usage,
            pool,
            0,
            image,
            Vec::new(),
            lockable,
            levels,
            Initial::Caller,
        ) {
            Ok(r) => {
                out.write(r);
                OK
            }
            Err(e) => e,
        }
    }
}

pub(super) unsafe extern "system" fn create_buffer<const INDEX: bool>(
    device: *mut Device,
    length: u32,
    usage: u32,
    buffer_format: u32,
    pool: u32,
    out: *mut *mut Resource,
    shared: *mut usize,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        if pool == POOL_MANAGED && (*device).api == Api::Ex {
            if INDEX {
                out.write(ptr::null_mut());
            }
            return INVALID;
        }
        out.write(core::ptr::null_mut());
        let _guard = lock(device);
        // The SDK signatures differ only in the fourth parameter.
        if INDEX && !matches!(buffer_format, FMT_INDEX16 | FMT_INDEX32) {
            return INVALID;
        }
        let allowed = 0x8 | 0x10 | USAGE_DYNAMIC | if INDEX { 0 } else { 0x20 | 0x40 };
        if !shared.is_null()
            || length == 0
            || usage & !allowed != 0
            || (usage & USAGE_DYNAMIC != 0 && pool == POOL_MANAGED)
            || !matches!(pool, POOL_DEFAULT | POOL_MANAGED | POOL_SYSTEMMEM)
            || length as usize > device::BUDGET
        {
            return INVALID;
        }
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(length as usize).is_err() {
            return MEMORY;
        }
        bytes.resize(length as usize, 0);
        match make(
            device,
            if INDEX {
                RTYPE_INDEXBUFFER
            } else {
                RTYPE_VERTEXBUFFER
            },
            usage,
            pool,
            buffer_format,
            Image::empty(),
            bytes,
            true,
            1,
            Initial::Caller,
        ) {
            Ok(r) => {
                out.write(r);
                OK
            }
            Err(e) => e,
        }
    }
}

unsafe fn surface(
    device: *mut Device,
    width: u32,
    height: u32,
    format: u32,
    usage: u32,
    pool: u32,
    lockable: bool,
    out: *mut *mut Level,
) -> i32 {
    unsafe {
        let image = match Image::new(width, height, format) {
            Ok(image) => image,
            Err(e) => return e,
        };
        match make(
            device,
            RTYPE_SURFACE,
            usage,
            pool,
            0,
            image,
            Vec::new(),
            lockable,
            1,
            Initial::Caller,
        ) {
            Ok(r) => {
                out.write(&raw mut (*r).level);
                OK
            }
            Err(e) => e,
        }
    }
}
unsafe fn depth_surface(
    device: *mut Device,
    width: u32,
    height: u32,
    format: u32,
    initial: Initial,
) -> Result<*mut Level, i32> {
    if !depth_format(format) {
        return Err(INVALID);
    }
    // A non-lockable depth surface stores one private word per sample,
    // even for D16. No CPU pitch or packed layout is exposed.
    let image = Image::storage(width, height, format)?;
    unsafe {
        let r = make(
            device,
            RTYPE_SURFACE,
            USAGE_DEPTHSTENCIL,
            POOL_DEFAULT,
            0,
            image,
            Vec::new(),
            false,
            1,
            initial,
        )?;
        Ok(&raw mut (*r).level)
    }
}

/// Allocate both implicit surfaces before changing bindings. A live Ex
/// back buffer can outlast the swap chain resize, including its pixel data.
pub(super) unsafe fn implicit(
    device: *mut Device,
    p: &PresentParameters,
    preserve: bool,
) -> Result<(*mut Level, *mut Level), i32> {
    unsafe {
        let d = &*device;
        let mut retained = d.managed_memory;
        if preserve {
            retained = d.memory;
            // Only the swap chain, target and depth bindings are retired.
            // Textures can also be bound as samplers, so keep their charge.
            for level in [d.back, d.depth] {
                if !level.is_null() {
                    let r = &*Level::resource(level);
                    if r.refs.load(Ordering::Acquire) == 0 {
                        retained -= r.image.bytes();
                    }
                }
            }
        }
        let (w, h) = (p.back_buffer_width, p.back_buffer_height);
        let image = Image::new(w, h, p.back_buffer_format)?;
        let bytes = image.bytes();
        let back = make(
            device,
            RTYPE_SURFACE,
            USAGE_RENDERTARGET,
            POOL_DEFAULT,
            0,
            image,
            Vec::new(),
            p.flags & 1 != 0,
            1,
            Initial::Bound { retained },
        )?;
        (*back).swap_chain = true;
        let depth = if p.enable_auto_depth_stencil != 0 {
            let initial = Initial::Bound {
                retained: retained + bytes,
            };
            match depth_surface(device, w, h, p.auto_depth_stencil_format, initial) {
                Ok(depth) => depth,
                Err(e) => {
                    unbind(back);
                    return Err(e);
                }
            }
        } else {
            ptr::null_mut()
        };
        Ok((&raw mut (*back).level, depth))
    }
}

/// Before releasing the shared frame surface, copy any still-referenced
/// plane back to its resource. Other implicit surfaces die at reset.
pub(super) unsafe fn preserve_plane(level: *mut Level) -> bool {
    level.is_null()
        || unsafe {
            (*Level::resource(level)).refs.load(Ordering::Acquire) == 0
                || (*Level::image(level)).sync()
        }
}

pub(super) unsafe extern "system" fn create_depth(
    device: *mut Device,
    width: u32,
    height: u32,
    format: u32,
    samples: u32,
    quality: u32,
    _discard: i32,
    out: *mut *mut Level,
    shared: *mut usize,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if !shared.is_null() || samples != 0 || quality != 0 {
            return INVALID;
        }
        let _guard = lock(device);
        match depth_surface(device, width, height, format, Initial::Caller) {
            Ok(level) => {
                out.write(level);
                OK
            }
            Err(e) => e,
        }
    }
}

pub(super) unsafe extern "system" fn create_render_target(
    device: *mut Device,
    width: u32,
    height: u32,
    format: u32,
    samples: u32,
    _quality: u32,
    lockable: i32,
    out: *mut *mut Level,
    shared: *mut usize,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(core::ptr::null_mut());
        let _guard = lock(device);
        if !shared.is_null() || samples != 0 {
            return INVALID;
        }
        surface(
            device,
            width,
            height,
            format,
            USAGE_RENDERTARGET,
            POOL_DEFAULT,
            lockable != 0,
            out,
        )
    }
}
pub(super) unsafe extern "system" fn create_offscreen(
    device: *mut Device,
    width: u32,
    height: u32,
    format: u32,
    pool: u32,
    out: *mut *mut Level,
    shared: *mut usize,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(core::ptr::null_mut());
        let _guard = lock(device);
        if !shared.is_null() || !matches!(pool, POOL_DEFAULT | POOL_SYSTEMMEM | POOL_SCRATCH) {
            return INVALID;
        }
        surface(device, width, height, format, 0, pool, true, out)
    }
}

/// Copies `area` of `source` to `target` at `x, y`. Both images are
/// unlocked; areas are already validated.
fn copy(source: &Image, area: [u32; 4], target: &mut Image, x: u32, y: u32) {
    target.changed = true;
    if let Some(fmt) = compression(source.format) {
        blocks::copy(fmt, source, area, target, x, y);
        return;
    }
    let width = (area[2] - area[0]) as usize;
    let fill = Image::fill(target.format);
    for row in 0..(area[3] - area[1]) {
        let s = (area[1] + row) as usize * source.width as usize + area[0] as usize;
        let t = (y + row) as usize * target.width as usize + x as usize;
        let (from, to) = (
            &source.pixels[s..s + width],
            &mut target.pixels[t..t + width],
        );
        if packed_color(source.format) && !target.blocks.is_empty() {
            target.blocks[t * 2..(t + width) * 2]
                .copy_from_slice(&source.blocks[s * 2..(s + width) * 2]);
        }
        if fill == 0 {
            to.copy_from_slice(from);
        } else {
            for (t, s) in to.iter_mut().zip(from) {
                *t = *s | fill;
            }
        }
    }
}
pub(super) unsafe extern "system" fn update_texture(
    device: *mut Device,
    source: *mut Resource,
    target: *mut Resource,
) -> i32 {
    let _guard = unsafe { lock(device) };
    if source == target || source.is_null() || target.is_null() {
        return INVALID;
    }
    // SAFETY: caller supplies live texture interfaces. Check the owning
    // device before accessing any state protected by the device lock.
    unsafe {
        if (*source).device != device || (*target).device != device {
            return INVALID;
        }
    }
    let (s, t) = unsafe { (&mut *source, &mut *target) };
    if s.kind != RTYPE_TEXTURE
        || t.kind != RTYPE_TEXTURE
        || s.pool != POOL_SYSTEMMEM
        || t.pool != POOL_DEFAULT
        || s.image.format != t.image.format
        || s.locked()
        || t.locked()
    {
        return INVALID;
    }
    let first = if t.usage & USAGE_AUTOGEN != 0 {
        // Only copy the matching base. Disregard every lower source level.
        (0..=s.last()).find(|&i| {
            let src = s.image_at(i);
            src.width == t.image.width && src.height == t.image.height
        })
    } else {
        s.last().checked_sub(t.last())
    };
    let Some(first) = first else {
        return INVALID;
    };
    let top = s.image_at(first);
    // Each dimension halves independently, so matching the first
    // destination level also validates all subsequent extents.
    if top.width != t.image.width || top.height != t.image.height {
        return INVALID;
    }
    let Some([l, top, r, b]) = s.dirty else {
        return OK;
    };
    let visible = t.visible_last() as usize;
    if !t.image.sync() || !t.mips[..visible].iter_mut().all(Image::sync) {
        return DEVICE_LOST;
    }
    s.dirty = None;
    t.frame = None;
    for (i, dst) in core::iter::once(&mut t.image)
        .chain(t.mips.iter_mut().take(visible))
        .enumerate()
    {
        let src = s.image_at(first + i as u32);
        // Dirty bounds refer to source level zero. Round outwards,
        // including the last row/column for odd and 1D extents.
        let area = [
            l * src.width / s.image.width,
            top * src.height / s.image.height,
            (r * src.width).div_ceil(s.image.width),
            (b * src.height).div_ceil(s.image.height),
        ];
        copy(src, area, dst, area[0], area[1]);
    }
    OK
}

pub(super) unsafe extern "system" fn update_surface(
    device: *mut Device,
    source: *mut Level,
    rect: *const Rect,
    target: *mut Level,
    point: *const Point,
) -> i32 {
    unsafe {
        let _guard = lock(device);
        if source.is_null() || target.is_null() || source == target {
            return INVALID;
        }
        let (s, t) = (&*Level::image(source), &mut *Level::image(target));
        let Some(area) = s.area(rect) else {
            return INVALID;
        };
        let (x, y) = if point.is_null() {
            (area[0] as i32, area[1] as i32)
        } else {
            let p = point.read_unaligned();
            (p.x, p.y)
        };
        let (w, h) = (area[2] - area[0], area[3] - area[1]);
        if Level::pool(source) != POOL_SYSTEMMEM
            || Level::pool(target) != POOL_DEFAULT
            || s.format != t.format
            || s.locked
            || t.locked
            || x < 0
            || y < 0
            || x as u32 + w > t.width
            || y as u32 + h > t.height
            || (compression(s.format).is_some()
                && (!s.block_aligned(area)
                    || !t.block_aligned([x as u32, y as u32, x as u32 + w, y as u32 + h])))
        {
            return INVALID;
        }
        if !t.sync() {
            return DEVICE_LOST;
        }
        (*Level::resource(target)).frame = None;
        copy(s, area, t, x as u32, y as u32);
    }
    OK
}

pub(super) unsafe extern "system" fn render_target_data(
    device: *mut Device,
    source: *mut Level,
    target: *mut Level,
) -> i32 {
    unsafe {
        let _guard = lock(device);
        if source.is_null() || target.is_null() || source == target {
            return INVALID;
        }
        if Level::device(source) != device || Level::device(target) != device {
            return INVALID;
        }
        read_target(source, target)
    }
}

/// Caller holds the common device lock and has checked both identities.
unsafe fn read_target(source: *mut Level, target: *mut Level) -> i32 {
    unsafe {
        let (s, t) = (&mut *Level::image(source), &mut *Level::image(target));
        if Level::usage(source) & USAGE_RENDERTARGET == 0
            || Level::pool(target) != POOL_SYSTEMMEM
            || s.width != t.width
            || s.height != t.height
            || s.format != t.format
            || s.locked
            || t.locked
        {
            return INVALID;
        }
        if !s.snapshot() {
            return DEVICE_LOST;
        }
        (*Level::resource(target)).frame = None;
        copy(s, s.whole(), t, 0, 0);
    }
    OK
}

pub(super) unsafe extern "system" fn color_fill(
    device: *mut Device,
    target: *mut Level,
    rect: *const Rect,
    color: u32,
) -> i32 {
    unsafe {
        let _guard = lock(device);
        if target.is_null()
            || Level::device(target) != device
            || Level::pool(target) != POOL_DEFAULT
            || Level::usage(target) == USAGE_DEPTHSTENCIL
            || ((*Level::resource(target)).kind == RTYPE_TEXTURE
                && Level::usage(target) & USAGE_RENDERTARGET == 0)
        {
            return INVALID;
        }
        let image = &*Level::image(target);
        let Some(area) = image.area(rect) else {
            return INVALID;
        };
        if image.locked || !color_format(image.format) {
            return INVALID;
        }
        (*Level::resource(target)).frame = None;
        if let Some(ok) = raster::frames::fill(&mut *device, target, area, color) {
            return if ok { OK } else { DEVICE_LOST };
        }
        let image = &mut *Level::image(target);
        if !image.sync() {
            return DEVICE_LOST;
        }
        raster::fill(image, area, color);
    }
    OK
}

/// StretchRect between default-pool surfaces with point or bilinear
/// filtering. Source and target must be distinct.
pub(super) unsafe extern "system" fn stretch_rect(
    device: *mut Device,
    source: *mut Level,
    source_rect: *const Rect,
    target: *mut Level,
    target_rect: *const Rect,
    filter: u32,
) -> i32 {
    unsafe {
        let _guard = lock(device);
        if source.is_null()
            || target.is_null()
            || source == target
            || Level::device(source) != device
            || Level::device(target) != device
        {
            return INVALID;
        }
        let (s, t) = (&*Level::image(source), &*Level::image(target));
        let (Some(from), Some(to)) = (s.area(source_rect), t.area(target_rect)) else {
            return INVALID;
        };
        if Level::pool(source) != POOL_DEFAULT
            || Level::pool(target) != POOL_DEFAULT
            || !color_format(s.format)
            || !color_format(t.format)
            || filter > 2
            || s.locked
            || t.locked
        {
            return INVALID;
        }
        if Level::usage(target) & USAGE_RENDERTARGET == 0
            && (Level::usage(source) != 0
                || (*Level::resource(source)).kind != RTYPE_SURFACE
                || (*Level::resource(target)).kind != RTYPE_SURFACE
                || from[2] - from[0] != to[2] - to[0]
                || from[3] - from[1] != to[3] - to[1])
        {
            return INVALID;
        }
        (*Level::resource(target)).frame = None;
        if let Some(ok) =
            raster::frames::stretch(&mut *device, source, from, target, to, filter == 2)
        {
            return if ok { OK } else { DEVICE_LOST };
        }
        let (s, t) = (&mut *Level::image(source), &mut *Level::image(target));
        if !s.snapshot() || !t.sync() {
            return DEVICE_LOST;
        }
        raster::stretch(s, from, t, to, filter == 2);
    }
    OK
}
