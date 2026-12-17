//! Read-only small shell images. The process owns the initial reference.
//! As specified by SHGetImageList, the same address works as IImageList
//! and HIMAGELIST, including after a caller releases its COM reference.
use super::*;
use core::sync::atomic::{AtomicU32, Ordering};
const INVALID: i32 = 0x80070057u32 as i32;
const POINTER: i32 = 0x80004003u32 as i32;
const UNAVAILABLE: i32 = 0x80004001u32 as i32;
const READ_ONLY: i32 = 0x80070005u32 as i32;
pub(crate) const COUNT: i32 = 3;

pub(super) fn pixels(index: i32) -> Option<[u32; 256]> {
    let mut icon = [TRANSPARENT; 256];
    match index {
        0 => {
            for y in 1..15 {
                for x in 3..13 {
                    icon[y * 16 + x] = match (x, y) {
                        (3 | 12, _) | (_, 1 | 14) => 0x404040,
                        (5..=10, 6 | 8 | 10) => 0x939393,
                        _ => 0xffffff,
                    };
                }
            }
        }
        1 => {
            for y in 3..14 {
                for x in 1..15 {
                    if y < 5 && x > 7 {
                        continue;
                    }
                    icon[y * 16 + x] = match (x, y) {
                        (1 | 14, _) | (_, 3 | 13) | (7, 4) | (8.., 5) => 0x75521b,
                        (_, 6) => 0xfff6bd,
                        _ => 0xf4ca62,
                    };
                }
            }
        }
        2 => {
            icon = crate::pointer::application()
                .map(|p| if p & 0x80000000 != 0 { TRANSPARENT } else { p })
        }
        _ => return None,
    }
    Some(icon)
}
#[repr(C)]
struct SmallList {
    vtable: &'static Vtable,
    refs: AtomicU32,
}
static SMALL: SmallList = SmallList {
    vtable: &METHODS,
    refs: AtomicU32::new(1),
};
pub(crate) fn handle() -> Handle {
    (&raw const SMALL) as Handle
}
#[repr(C)]
struct Vtable {
    query: unsafe extern "system" fn(Handle, *const u8, *mut Handle) -> i32,
    retain: unsafe extern "system" fn(Handle) -> u32,
    release: unsafe extern "system" fn(Handle) -> u32,
    add: unsafe extern "system" fn(Handle, Handle, Handle, *mut i32) -> i32,
    replace_icon: unsafe extern "system" fn(Handle, i32, Handle, *mut i32) -> i32,
    set_overlay: unsafe extern "system" fn(Handle, i32, i32) -> i32,
    replace: unsafe extern "system" fn(Handle, i32, Handle, Handle) -> i32,
    add_masked: unsafe extern "system" fn(Handle, Handle, u32, *mut i32) -> i32,
    draw: unsafe extern "system" fn(Handle, *const ImageDraw) -> i32,
    remove: unsafe extern "system" fn(Handle, i32) -> i32,
    get_icon: unsafe extern "system" fn(Handle, i32, u32, *mut Handle) -> i32,
    get_info: unsafe extern "system" fn(Handle, i32, *mut u8) -> i32,
    copy: unsafe extern "system" fn(Handle, i32, Handle, i32, u32) -> i32,
    merge: unsafe extern "system" fn(
        Handle,
        i32,
        Handle,
        i32,
        i32,
        i32,
        *const u8,
        *mut Handle,
    ) -> i32,
    clone_list: unsafe extern "system" fn(Handle, *const u8, *mut Handle) -> i32,
    get_rect: unsafe extern "system" fn(Handle, i32, *mut Rect) -> i32,
    get_size: unsafe extern "system" fn(Handle, *mut i32, *mut i32) -> i32,
    set_size: unsafe extern "system" fn(Handle, i32, i32) -> i32,
    count: unsafe extern "system" fn(Handle, *mut i32) -> i32,
    set_count: unsafe extern "system" fn(Handle, u32) -> i32,
    set_background: unsafe extern "system" fn(Handle, u32, *mut u32) -> i32,
    get_background: unsafe extern "system" fn(Handle, *mut u32) -> i32,
    begin_drag: unsafe extern "system" fn(Handle, i32, i32, i32) -> i32,
    end_drag: unsafe extern "system" fn(Handle) -> i32,
    enter: unsafe extern "system" fn(Handle, Handle, i32, i32) -> i32,
    leave: unsafe extern "system" fn(Handle, Handle) -> i32,
    move_drag: unsafe extern "system" fn(Handle, i32, i32) -> i32,
    set_cursor: unsafe extern "system" fn(Handle, Handle, i32, i32, i32) -> i32,
    show_drag: unsafe extern "system" fn(Handle, i32) -> i32,
    get_drag:
        unsafe extern "system" fn(Handle, *mut Point, *mut Point, *const u8, *mut Handle) -> i32,
    get_flags: unsafe extern "system" fn(Handle, i32, *mut u32) -> i32,
    get_overlay: unsafe extern "system" fn(Handle, i32, *mut i32) -> i32,
}
static METHODS: Vtable = Vtable {
    query,
    retain,
    release,
    add,
    replace_icon,
    set_overlay,
    replace,
    add_masked,
    draw,
    remove,
    get_icon,
    get_info,
    copy,
    merge,
    clone_list,
    get_rect,
    get_size,
    set_size,
    count,
    set_count,
    set_background,
    get_background,
    begin_drag,
    end_drag,
    enter,
    leave,
    move_drag,
    set_cursor,
    show_drag,
    get_drag,
    get_flags,
    get_overlay,
};

const _: () = {
    assert!(core::mem::offset_of!(SmallList, vtable) == 0);
    assert!(size_of::<Vtable>() == 32 * size_of::<usize>());
    assert!(core::mem::offset_of!(Vtable, get_icon) == 10 * size_of::<usize>());
    assert!(core::mem::offset_of!(Vtable, count) == 18 * size_of::<usize>());
};
pub(crate) unsafe extern "system" fn query(this: Handle, iid: *const u8, out: *mut Handle) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(0) }
    if iid.is_null() {
        return POINTER;
    }
    let id = unsafe { iid.cast::<[u8; 16]>().read_unaligned() };
    if id != [0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46]
        && id
            != [
                0x26, 0x59, 0xeb, 0x46, 0x2e, 0x58, 0x17, 0x40, 0x9f, 0xdf, 0xe8, 0x99, 0x8d, 0xaa,
                0x09, 0x50,
            ]
    {
        return 0x80004002u32 as i32;
    }
    unsafe {
        retain(this);
        out.write(this)
    }
    0
}
unsafe extern "system" fn retain(_: Handle) -> u32 {
    SMALL.refs.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}
unsafe extern "system" fn release(_: Handle) -> u32 {
    SMALL
        .refs
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |r| {
            Some(r.saturating_sub(1).max(1))
        })
        .unwrap_or(1)
        .saturating_sub(1)
        .max(1)
}
unsafe extern "system" fn get_icon(this: Handle, index: i32, flags: u32, out: *mut Handle) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let icon = unsafe { ImageList_GetIcon(this, index, flags) };
    unsafe { out.write(icon) }
    if icon == 0 { INVALID } else { 0 }
}
unsafe extern "system" fn get_size(this: Handle, w: *mut i32, h: *mut i32) -> i32 {
    if unsafe { ImageList_GetIconSize(this, w, h) } == 0 {
        POINTER
    } else {
        0
    }
}
unsafe extern "system" fn count(_: Handle, out: *mut i32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(COUNT) };
    0
}
unsafe extern "system" fn get_background(_: Handle, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(u32::MAX) };
    0
}
unsafe extern "system" fn get_rect(_: Handle, index: i32, out: *mut Rect) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    if !(0..COUNT).contains(&index) {
        return INVALID;
    }
    unsafe {
        out.write(Rect {
            left: index * 16,
            right: (index + 1) * 16,
            top: 0,
            bottom: 16,
        })
    };
    0
}
unsafe extern "system" fn draw(this: Handle, p: *const ImageDraw) -> i32 {
    if p.is_null() {
        return POINTER;
    }
    let size = unsafe { (*p).size } as usize;
    if size != size_of::<ImageDraw>() && size != core::mem::offset_of!(ImageDraw, state) {
        return INVALID;
    }
    unsafe {
        let mut params: ImageDraw = core::mem::zeroed();
        core::ptr::copy_nonoverlapping(p.cast::<u8>(), (&raw mut params).cast(), size);
        params.list = this;
        if ImageList_DrawIndirect(&params) != 0 {
            0
        } else {
            INVALID
        }
    }
}
unsafe extern "system" fn add(_: Handle, _: Handle, _: Handle, _: *mut i32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn replace_icon(_: Handle, _: i32, _: Handle, _: *mut i32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn set_overlay(_: Handle, _: i32, _: i32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn replace(_: Handle, _: i32, _: Handle, _: Handle) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn add_masked(_: Handle, _: Handle, _: u32, _: *mut i32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn remove(_: Handle, _: i32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn get_info(_: Handle, _: i32, _: *mut u8) -> i32 {
    UNAVAILABLE
}
unsafe extern "system" fn copy(_: Handle, _: i32, _: Handle, _: i32, _: u32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn merge(
    _: Handle,
    _: i32,
    _: Handle,
    _: i32,
    _: i32,
    _: i32,
    _: *const u8,
    _: *mut Handle,
) -> i32 {
    UNAVAILABLE
}
unsafe extern "system" fn clone_list(_: Handle, _: *const u8, _: *mut Handle) -> i32 {
    UNAVAILABLE
}
unsafe extern "system" fn set_size(_: Handle, _: i32, _: i32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn set_count(_: Handle, _: u32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn set_background(_: Handle, _: u32, _: *mut u32) -> i32 {
    READ_ONLY
}
unsafe extern "system" fn begin_drag(this: Handle, i: i32, x: i32, y: i32) -> i32 {
    if unsafe { ImageList_BeginDrag(this, i, x, y) } == 0 {
        INVALID
    } else {
        0
    }
}
unsafe extern "system" fn end_drag(_: Handle) -> i32 {
    unsafe { ImageList_EndDrag() };
    0
}
unsafe extern "system" fn enter(_: Handle, window: Handle, x: i32, y: i32) -> i32 {
    if unsafe { ImageList_DragEnter(window, x, y) } == 0 {
        INVALID
    } else {
        0
    }
}
unsafe extern "system" fn leave(_: Handle, window: Handle) -> i32 {
    if unsafe { ImageList_DragLeave(window) } == 0 {
        INVALID
    } else {
        0
    }
}
unsafe extern "system" fn move_drag(_: Handle, x: i32, y: i32) -> i32 {
    if unsafe { ImageList_DragMove(x, y) } == 0 {
        INVALID
    } else {
        0
    }
}
unsafe extern "system" fn set_cursor(_: Handle, _: Handle, _: i32, _: i32, _: i32) -> i32 {
    UNAVAILABLE
}
unsafe extern "system" fn show_drag(_: Handle, show: i32) -> i32 {
    if unsafe { ImageList_DragShowNolock(show) } == 0 {
        INVALID
    } else {
        0
    }
}
unsafe extern "system" fn get_drag(
    _: Handle,
    _: *mut Point,
    _: *mut Point,
    _: *const u8,
    _: *mut Handle,
) -> i32 {
    UNAVAILABLE
}
unsafe extern "system" fn get_flags(_: Handle, _: i32, _: *mut u32) -> i32 {
    UNAVAILABLE
}
unsafe extern "system" fn get_overlay(_: Handle, _: i32, _: *mut i32) -> i32 {
    UNAVAILABLE
}
