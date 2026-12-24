//! D3D8 surfaces derive directly from IUnknown. Textures omit the three
//! auto-generation methods that precede GetLevelDesc in D3D9.
use super::*;
use deados_bindings::d3d8::SurfaceDesc;

const RESOURCE: Guid = crate::guid(0x1b36bb7b_09b7_410a_b445_7d1430d7b33f);
const BASE_TEXTURE: Guid = crate::guid(0xb4211cfa_51b9_4a9f_ab78_db99b2bb678e);
const TEXTURE: Guid = crate::guid(0xe4cdd575_2866_4f01_b12e_7eece1ec9358);
const SURFACE: Guid = crate::guid(0xb96eebca_b326_4ea5_882f_2ff5bae021dd);
const VERTEX_BUFFER: Guid = crate::guid(0x8aeeeac7_05f9_44d4_b591_000b0df1cb95);
const INDEX_BUFFER: Guid = crate::guid(0x0e689c9a_053d_44a0_9d92_db0e3d750f86);

pub(super) unsafe fn query(this: *mut Resource, id: *const Guid, out: *mut usize) -> i32 {
    let ids: &[Guid] = match unsafe { (*this).kind } {
        RTYPE_TEXTURE => &[UNKNOWN, RESOURCE, BASE_TEXTURE, TEXTURE],
        RTYPE_VERTEXBUFFER => &[UNKNOWN, RESOURCE, VERTEX_BUFFER],
        RTYPE_INDEXBUFFER => &[UNKNOWN, RESOURCE, INDEX_BUFFER],
        _ => return NO_INTERFACE,
    };
    unsafe {
        interface(this.cast(), ids, id, out, || {
            add(this);
        })
    }
}

unsafe extern "system" fn surface_query(this: *mut Level, id: *const Guid, out: *mut usize) -> i32 {
    unsafe {
        interface(this.cast(), &[UNKNOWN, SURFACE], id, out, || {
            surface_add(this);
        })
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
        let image = r.image_at(level);
        // The default-pool surfaces report zero on the WoW64 HAL. For
        // lockable copies report the public storage, excluding decoded pixels.
        let size = if r.pool == POOL_DEFAULT {
            0
        } else if image.blocks.is_empty() {
            image.width * image.height * 4
        } else {
            image.blocks.len() as u32
        };
        write(
            out,
            SurfaceDesc {
                format: image.format,
                kind: RTYPE_SURFACE,
                usage: r.usage,
                pool: r.pool,
                size,
                multi_sample_type: 0,
                width: image.width,
                height: image.height,
            },
        )
    }
}

unsafe extern "system" fn surface_desc(this: *mut Level, out: *mut SurfaceDesc) -> i32 {
    unsafe { level_desc(Level::resource(this), (*this).index, out) }
}

pub(super) static TEXTURE_METHODS: [Method; 19] = [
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
    Method(level_desc as _),
    Method(surface_level as _),
    Method(texture_lock as _),
    Method(texture_unlock as _),
    Method(add_dirty as _),
];

pub(super) static SURFACE_METHODS: [Method; 11] = [
    Method(surface_query as _),
    Method(surface_add as _),
    Method(surface_release as _),
    Method(surface_device as _),
    Method(no5 as _), // SetPrivateData
    Method(missing_data as _),
    Method(missing_free as _),
    Method(container as _),
    Method(surface_desc as _),
    Method(surface_lock as _),
    Method(surface_unlock as _),
];

/// Transfer unscaled color rectangles. Snapshot the list before touching
/// either image so a bad later rectangle cannot leave a partial update.
pub(in crate::d3d9) unsafe extern "system" fn copy_rects(
    device: *mut Device,
    source: *mut Level,
    rects: *const Rect,
    count: u32,
    target: *mut Level,
    points: *const Point,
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
        if Level::usage(source) & USAGE_RENDERTARGET != 0 {
            // Only full readback is verified for render targets.
            if count != 0 || !rects.is_null() || !points.is_null() {
                return INVALID;
            }
            return read_target(source, target);
        }
        if Level::pool(source) != POOL_SYSTEMMEM
            || !matches!(Level::pool(target), POOL_SYSTEMMEM | POOL_DEFAULT)
            || (count == 0) != rects.is_null()
            || (count == 0 && !points.is_null())
            || count as usize > isize::MAX as usize / size_of::<Rect>()
        {
            return INVALID;
        }
        let s = &*Level::image(source);
        let t = &mut *Level::image(target);
        if s.locked || t.locked || s.format != t.format || !color_format(s.format) {
            return INVALID;
        }
        let mut transfers = Vec::new();
        if transfers.try_reserve_exact(count.max(1) as usize).is_err() {
            return MEMORY;
        }
        for i in 0..count.max(1) as usize {
            let rect = if rects.is_null() {
                ptr::null()
            } else {
                rects.add(i)
            };
            let Some(area) = s.area(rect) else {
                return INVALID;
            };
            let (x, y) = if points.is_null() {
                (area[0], area[1])
            } else {
                let p = points.add(i).read_unaligned();
                (p.x as u32, p.y as u32)
            };
            if x > t.width
                || y > t.height
                || area[2] - area[0] > t.width - x
                || area[3] - area[1] > t.height - y
            {
                return INVALID;
            }
            transfers.push((area, x, y));
        }
        if !t.sync() {
            return DEVICE_LOST;
        }
        (*Level::resource(target)).frame = None;
        for (area, x, y) in transfers {
            copy(s, area, t, x, y);
        }
    }
    OK
}
