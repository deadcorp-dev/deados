//! IDirectDraw2 has the original surface descriptor and a five-argument
//! SetDisplayMode. All supported calls share the original device state.
use super::*;

pub(super) const IID: [u8; 16] = guid(0xb3a6f3e0_2b43_11cf_a2de_00aa00b93356);
pub(super) static TABLE: [Method; 24] = table!(
    identify,
    retain,
    drop_draw,
    no1,
    create_clipper,
    palette2,
    surface2,
    no3,
    enumerate,
    no5,
    no1,
    no3,
    display_mode,
    no3,
    no2,
    no2,
    no2,
    no2,
    no2,
    restore_mode,
    level,
    set_display,
    no3,
    no4
);

type Draw2 = *mut *const Method;
unsafe fn owner(p: Draw2) -> *mut Device {
    unsafe { p.byte_sub(core::mem::offset_of!(Device, draw2)).cast() }
}
unsafe extern "system" fn identify(p: Draw2, iid: *const [u8; 16], out: *mut *mut Device) -> i32 {
    unsafe { query_from(owner(p), iid, out, true) }
}
unsafe extern "system" fn retain(p: Draw2) -> u32 {
    unsafe { add_group(owner(p), 2) }
}
unsafe extern "system" fn drop_draw(p: Draw2) -> u32 {
    unsafe { drop_group(owner(p), 2) }
}
unsafe extern "system" fn palette2(
    p: Draw2,
    flags: u32,
    data: *const [u8; 4],
    out: *mut *mut palette::Palette,
    outer: Handle,
) -> i32 {
    unsafe { create_palette(owner(p), flags, data, out, outer) }
}
unsafe extern "system" fn surface2(
    p: Draw2,
    desc: *const SurfaceDesc,
    out: *mut *mut surface::Surface,
    outer: Handle,
) -> i32 {
    unsafe { create(owner(p), desc, out, outer) }
}
unsafe extern "system" fn display_mode(p: Draw2, out: *mut SurfaceDesc) -> i32 {
    unsafe { mode(owner(p), out) }
}
unsafe extern "system" fn restore_mode(p: Draw2) -> i32 {
    unsafe { restore(owner(p)) }
}
unsafe extern "system" fn level(p: Draw2, window: Handle, flags: u32) -> i32 {
    unsafe { cooperative(owner(p), window, flags) }
}
unsafe extern "system" fn set_display(
    p: Draw2,
    w: u32,
    h: u32,
    bits: u32,
    rate: u32,
    flags: u32,
) -> i32 {
    if flags != 0 || !matches!(rate, 0 | 60) {
        return UNSUPPORTED;
    }
    unsafe { set_mode(owner(p), w, h, bits) }
}
