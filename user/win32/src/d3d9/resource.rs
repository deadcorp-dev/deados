//! Textures, surfaces and vertex buffers. Pixels are native BGRA words.
//! A texture has one level. Its surface, like the back buffer, is an
//! embedded object whose references belong to the container.
//!
//! COM references and device bindings are separate. A resource whose last
//! COM reference is gone survives while the device still binds it, but no
//! longer holds a reference on the device. Binding changes and the final
//! COM release run under the device lock, so exactly one path frees it.
use super::device::{self, Device, lock};
use super::*;
use crate::{Point, Rect};
use alloc::vec::Vec;
use core::ffi::c_void;

pub(super) const MAX_EXTENT: u32 = 8192;
const LOCK_READONLY: u32 = 0x10;
const LOCK_NO_DIRTY_UPDATE: u32 = 0x8000;

pub(super) struct Image {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) format: u32,
    pub(super) pixels: Vec<u32>,
    pub(super) locked: bool,
}

impl Image {
    pub(super) const fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            format: FMT_UNKNOWN,
            pixels: Vec::new(),
            locked: false,
        }
    }
    pub(super) fn new(width: u32, height: u32, format: u32) -> Result<Self, i32> {
        if !(1..=MAX_EXTENT).contains(&width)
            || !(1..=MAX_EXTENT).contains(&height)
            || !color_format(format)
        {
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
            locked: false,
        })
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
        self.pixels.len() * 4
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

#[derive(Clone, Copy)]
pub(super) enum Owner {
    Device(*mut Device),
    Resource(*mut Resource),
}

#[repr(C)]
pub(super) struct Level {
    table: *const Method,
    pub(super) owner: Owner,
}

impl Level {
    pub(super) fn new(owner: Owner) -> Self {
        Self {
            table: SURFACE_METHODS.as_ptr(),
            owner,
        }
    }
    pub(super) unsafe fn device(this: *const Level) -> *mut Device {
        match unsafe { (*this).owner } {
            Owner::Device(d) => d,
            Owner::Resource(r) => unsafe { (*r).device },
        }
    }
    pub(super) unsafe fn resource(this: *const Level) -> *mut Resource {
        match unsafe { (*this).owner } {
            Owner::Device(_) => core::ptr::null_mut(),
            Owner::Resource(r) => r,
        }
    }
    pub(super) unsafe fn image(this: *const Level) -> *mut Image {
        match unsafe { (*this).owner } {
            Owner::Device(d) => unsafe { &raw mut (*d).image },
            Owner::Resource(r) => unsafe { &raw mut (*r).image },
        }
    }
    pub(super) unsafe fn usage(this: *const Level) -> u32 {
        match unsafe { (*this).owner } {
            Owner::Device(_) => USAGE_RENDERTARGET,
            Owner::Resource(r) => unsafe { (*r).usage },
        }
    }
    pub(super) unsafe fn pool(this: *const Level) -> u32 {
        match unsafe { (*this).owner } {
            Owner::Device(_) => POOL_DEFAULT,
            Owner::Resource(r) => unsafe { (*r).pool },
        }
    }
    unsafe fn lockable(this: *const Level) -> bool {
        match unsafe { (*this).owner } {
            // D3DPRESENTFLAG_LOCKABLE_BACKBUFFER
            Owner::Device(d) => unsafe { (*d).params.flags & 1 != 0 },
            Owner::Resource(r) => unsafe { (*r).lockable },
        }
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
    fvf: u32,
    pub(super) image: Image,
    pub(super) bytes: Vec<u8>,
    locks: u32,
    dirty: Option<[u32; 4]>,
    lockable: bool,
    pub(super) level: Level,
    priority: u32,
}

fn charged(pool: u32) -> bool {
    matches!(pool, POOL_DEFAULT | POOL_MANAGED)
}

/// Creates a resource. The caller holds the device lock.
unsafe fn make(
    device: *mut Device,
    kind: u32,
    usage: u32,
    pool: u32,
    fvf: u32,
    image: Image,
    bytes: Vec<u8>,
    lockable: bool,
) -> Result<*mut Resource, i32> {
    let d = unsafe { &mut *device };
    let cost = image.bytes() + bytes.len();
    if charged(pool) {
        if d.memory + cost > device::BUDGET {
            return Err(VIDEO_MEMORY);
        }
    }
    let table = match kind {
        RTYPE_TEXTURE => TEXTURE_METHODS.as_ptr(),
        RTYPE_VERTEXBUFFER => VERTEX_METHODS.as_ptr(),
        _ => SURFACE_METHODS.as_ptr(),
    };
    let this = unsafe { alloc(Layout::new::<Resource>()) }.cast::<Resource>();
    if this.is_null() {
        return Err(MEMORY);
    }
    // New textures are entirely dirty for UpdateTexture.
    let dirty = (kind == RTYPE_TEXTURE).then(|| image.whole());
    unsafe {
        this.write(Resource {
            table,
            refs: AtomicU32::new(1),
            binds: 0,
            device,
            kind,
            usage,
            pool,
            fvf,
            image,
            bytes,
            locks: 0,
            dirty,
            lockable,
            level: Level::new(Owner::Resource(this)),
            priority: 0,
        });
    }
    if charged(pool) {
        d.memory += cost;
    }
    if pool == POOL_DEFAULT {
        d.defaults += 1;
    }
    unsafe { device::add(device) };
    Ok(this)
}

/// Frees a resource with no references and no bindings. The caller holds
/// the device lock or owns the dying device.
unsafe fn destroy(this: *mut Resource) {
    unsafe {
        let d = &mut *(*this).device;
        if charged((*this).pool) {
            d.memory -= (*this).image.bytes() + (*this).bytes.len();
        }
        if (*this).pool == POOL_DEFAULT {
            d.defaults -= 1;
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
            if n == 0 && (*this).binds == 0 {
                destroy(this);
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
unsafe extern "system" fn vertex_query(
    this: *mut Resource,
    id: *const Guid,
    out: *mut usize,
) -> i32 {
    unsafe {
        interface(
            this.cast(),
            &[UNKNOWN, RESOURCE, VERTEX_BUFFER],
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
// One level: there is no detail to drop.
unsafe extern "system" fn set_lod(_: *mut Resource, _: u32) -> u32 {
    0
}
unsafe extern "system" fn get_lod(_: *mut Resource) -> u32 {
    0
}
unsafe extern "system" fn level_count(_: *mut Resource) -> u32 {
    1
}
unsafe extern "system" fn autogen_filter(_: *mut Resource) -> u32 {
    2 // D3DTEXF_LINEAR, the documented default
}
unsafe extern "system" fn generate_mips(_: *mut Resource) {}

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
    if level != 0 {
        return INVALID;
    }
    unsafe {
        let r = &*this;
        write(out, describe(&r.image, RTYPE_SURFACE, r.usage, r.pool))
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
        if level != 0 {
            return INVALID;
        }
        add(this);
        out.write(&raw mut (*this).level);
    }
    OK
}

/// Locks pixels. Default-pool textures are lockable only when dynamic;
/// render targets and the back buffer only when created lockable.
unsafe fn lock_pixels(
    level: *mut Level,
    out: *mut LockedRect,
    rect: *const Rect,
    flags: u32,
) -> i32 {
    unsafe {
        let _guard = lock(Level::device(level));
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
        let resource = Level::resource(level);
        if !resource.is_null() && flags & (LOCK_READONLY | LOCK_NO_DIRTY_UPDATE) == 0 {
            dirty(resource, area);
        }
        image.locked = true;
        let offset = area[1] as usize * image.width as usize + area[0] as usize;
        out.write_unaligned(LockedRect {
            pitch: (image.width * 4) as i32,
            bits: image.pixels.as_mut_ptr().add(offset).cast(),
        });
    }
    OK
}
unsafe fn unlock_pixels(level: *mut Level) -> i32 {
    unsafe {
        let _guard = lock(Level::device(level));
        let image = &mut *Level::image(level);
        if !image.locked {
            return INVALID;
        }
        image.locked = false;
    }
    OK
}
fn dirty(this: *mut Resource, area: [u32; 4]) {
    let r = unsafe { &mut *this };
    r.dirty = Some(match r.dirty {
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
    if level != 0 {
        return INVALID;
    }
    unsafe { lock_pixels(&raw mut (*this).level, out, rect, flags) }
}
unsafe extern "system" fn texture_unlock(this: *mut Resource, level: u32) -> i32 {
    if level != 0 {
        return INVALID;
    }
    unsafe { unlock_pixels(&raw mut (*this).level) }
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
    match unsafe { (*this).owner } {
        Owner::Device(d) => unsafe { device::add(d) },
        Owner::Resource(r) => unsafe { add(r) },
    }
}
pub(super) unsafe extern "system" fn surface_release(this: *mut Level) -> u32 {
    match unsafe { (*this).owner } {
        Owner::Device(d) => unsafe { device::release(d) },
        Owner::Resource(r) => unsafe { release(r) },
    }
}
unsafe extern "system" fn surface_device(this: *mut Level, out: *mut *mut Device) -> i32 {
    unsafe { device::share(Level::device(this), out) }
}
unsafe extern "system" fn surface_set_priority(this: *mut Level, value: u32) -> u32 {
    match unsafe { (*this).owner } {
        Owner::Resource(r) if unsafe { (*r).kind } == RTYPE_SURFACE => unsafe {
            set_priority(r, value)
        },
        _ => 0,
    }
}
unsafe extern "system" fn surface_get_priority(this: *mut Level) -> u32 {
    match unsafe { (*this).owner } {
        Owner::Resource(r) if unsafe { (*r).kind } == RTYPE_SURFACE => unsafe { (*r).priority },
        _ => 0,
    }
}
unsafe extern "system" fn surface_type(_: *mut Level) -> u32 {
    RTYPE_SURFACE
}
unsafe extern "system" fn container(this: *mut Level, id: *const Guid, out: *mut usize) -> i32 {
    unsafe {
        match (*this).owner {
            Owner::Device(d) => device::chain_query(d, id, out),
            Owner::Resource(r) if (*r).kind == RTYPE_TEXTURE => texture_query(r, id, out),
            // A standalone surface's container is its device.
            Owner::Resource(r) => device::query((*r).device, id, out),
        }
    }
}
unsafe extern "system" fn surface_desc(this: *mut Level, out: *mut SurfaceDesc) -> i32 {
    unsafe {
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
    unsafe { lock_pixels(this, out, rect, flags) }
}
unsafe extern "system" fn surface_unlock(this: *mut Level) -> i32 {
    unsafe { unlock_pixels(this) }
}

unsafe extern "system" fn vertex_lock(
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
unsafe extern "system" fn vertex_unlock(this: *mut Resource) -> i32 {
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
                fvf: r.fvf,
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
    Method(no2 as _), // SetAutoGenFilterType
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
static VERTEX_METHODS: [Method; 14] = [
    Method(vertex_query as _),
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
    Method(vertex_lock as _),
    Method(vertex_unlock as _),
    Method(vertex_desc as _),
];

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
        out.write(core::ptr::null_mut());
        let _guard = lock(device);
        // A full chain (levels 0) is accepted only when it has one level.
        let single = levels == 1 || (levels == 0 && width == 1 && height == 1);
        let invalid = !shared.is_null()
            || !single
            || usage & !(USAGE_RENDERTARGET | USAGE_DYNAMIC) != 0
            || (usage & USAGE_RENDERTARGET != 0 && pool != POOL_DEFAULT)
            || (usage & USAGE_DYNAMIC != 0 && pool == POOL_MANAGED)
            || (pool == POOL_SCRATCH && usage != 0)
            || pool > POOL_SCRATCH;
        if invalid {
            return INVALID;
        }
        let image = match Image::new(width, height, format) {
            Ok(image) => image,
            Err(e) => return e,
        };
        let lockable = pool != POOL_DEFAULT || usage & USAGE_DYNAMIC != 0;
        match make(
            device,
            RTYPE_TEXTURE,
            usage,
            pool,
            0,
            image,
            Vec::new(),
            lockable,
        ) {
            Ok(r) => {
                out.write(r);
                OK
            }
            Err(e) => e,
        }
    }
}

pub(super) unsafe extern "system" fn create_vertex_buffer(
    device: *mut Device,
    length: u32,
    usage: u32,
    fvf: u32,
    pool: u32,
    out: *mut *mut Resource,
    shared: *mut usize,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(core::ptr::null_mut());
        let _guard = lock(device);
        // WRITEONLY, SOFTWAREPROCESSING, DONOTCLIP, POINTS and DYNAMIC.
        let allowed = 0x8 | 0x10 | 0x20 | 0x40 | USAGE_DYNAMIC;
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
            RTYPE_VERTEXBUFFER,
            usage,
            pool,
            fvf,
            Image::empty(),
            bytes,
            true,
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
        ) {
            Ok(r) => {
                out.write(&raw mut (*r).level);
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
    let width = (area[2] - area[0]) as usize;
    let fill = Image::fill(target.format);
    for row in 0..(area[3] - area[1]) {
        let s = (area[1] + row) as usize * source.width as usize + area[0] as usize;
        let t = (y + row) as usize * target.width as usize + x as usize;
        let (from, to) = (
            &source.pixels[s..s + width],
            &mut target.pixels[t..t + width],
        );
        if fill == 0 {
            to.copy_from_slice(from);
        } else {
            for (t, s) in to.iter_mut().zip(from) {
                *t = *s | fill;
            }
        }
    }
}
fn texture(this: *mut Resource) -> Option<&'static mut Resource> {
    let r = unsafe { this.as_mut()? };
    (r.kind == RTYPE_TEXTURE).then_some(r)
}

pub(super) unsafe extern "system" fn update_texture(
    device: *mut Device,
    source: *mut Resource,
    target: *mut Resource,
) -> i32 {
    let _guard = unsafe { lock(device) };
    if source == target {
        return INVALID;
    }
    let (Some(s), Some(t)) = (texture(source), texture(target)) else {
        return INVALID;
    };
    if s.pool != POOL_SYSTEMMEM
        || t.pool != POOL_DEFAULT
        || s.image.width != t.image.width
        || s.image.height != t.image.height
        || s.image.format != t.image.format
        || s.image.locked
        || t.image.locked
    {
        return INVALID;
    }
    if let Some(area) = s.dirty.take() {
        copy(&s.image, area, &mut t.image, area[0], area[1]);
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
        {
            return INVALID;
        }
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
        let (s, t) = (&*Level::image(source), &mut *Level::image(target));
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
        if target.is_null() || Level::pool(target) != POOL_DEFAULT {
            return INVALID;
        }
        let image = &mut *Level::image(target);
        let Some(area) = image.area(rect) else {
            return INVALID;
        };
        if image.locked {
            return INVALID;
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
        if source.is_null() || target.is_null() || source == target {
            return INVALID;
        }
        let (s, t) = (&*Level::image(source), &mut *Level::image(target));
        let (Some(from), Some(to)) = (s.area(source_rect), t.area(target_rect)) else {
            return INVALID;
        };
        if Level::pool(source) != POOL_DEFAULT
            || Level::pool(target) != POOL_DEFAULT
            || filter > 2
            || s.locked
            || t.locked
        {
            return INVALID;
        }
        raster::stretch(s, from, t, to, filter == 2);
    }
    OK
}
