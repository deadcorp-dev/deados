//! Core names are PE exports. WGL extension lookup remains separate.
pub(super) use super::wgl::command;
use super::wgl::{current, resize};
use deados_softgl::Command;
mod legacy;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glClear(mask: u32) {
    command(Command::Clear(mask))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glClearColor(r: f32, g: f32, b: f32, alpha: f32) {
    command(Command::ClearRgba([r, g, b, alpha]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glBegin(mode: u32) {
    command(Command::Begin(mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glEnd() {
    command(Command::End)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTranslatef(x: f32, y: f32, z: f32) {
    command(Command::Translate([x, y, z]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glRotatef(angle: f32, x: f32, y: f32, z: f32) {
    command(Command::Rotate(angle, [x, y, z]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glMatrixMode(mode: u32) {
    command(Command::Mode(mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glLoadIdentity() {
    command(Command::Identity)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glPushMatrix() {
    command(Command::Push)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glPopMatrix() {
    command(Command::Pop)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFrustum(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64) {
    command(Command::Frustum([l, r, b, t, n, f]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glEnable(cap: u32) {
    command(Command::Enable(cap, true))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDisable(cap: u32) {
    command(Command::Enable(cap, false))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glShadeModel(mode: u32) {
    command(Command::Shade(mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCallList(id: u32) {
    command(Command::Call(id))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glListBase(base: u32) {
    command(Command::ListBase(base))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glCallLists(n: i32, kind: u32, lists: *const u8) {
    // SAFETY: the client supplies n offsets of the selected type.
    super::wgl::grouped(|c, s| unsafe { c.call_lists(s, n, kind, lists) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glViewport(x: i32, y: i32, w: i32, h: i32) {
    resize();
    command(Command::Viewport([x, y, w, h]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGenLists(count: i32) -> u32 {
    current(|c, _| c.gen_lists(count))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glIsList(id: u32) -> u8 {
    current(|c, _| c.is_list(id) as u8)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glNewList(id: u32, mode: u32) {
    current(|c, _| c.new_list(id, mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glEndList() {
    current(|c, _| c.end_list())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glDeleteLists(id: u32, count: i32) {
    super::wgl::delete_objects(|c| c.delete_lists(id, count))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetError() -> u32 {
    super::wgl::take_error()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetString(name: u32) -> *const u8 {
    current(|c, _| {
        if !c.outside() {
            return core::ptr::null();
        }
        match name {
            0x1f00 => c"DeadOS".as_ptr().cast(),
            0x1f01 => c"DeadOS software rasterizer".as_ptr().cast(),
            0x1f02 => c"2.1 DeadOS experimental software subset (incomplete)"
                .as_ptr()
                .cast(),
            0x8b8c => c"1.20 DeadOS experimental subset".as_ptr().cast(),
            0x1f03 => c"GL_ARB_multitexture GL_ARB_transpose_matrix"
                .as_ptr()
                .cast(),
            _ => {
                c.error(0x500);
                core::ptr::null()
            }
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glRenderMode(mode: u32) -> i32 {
    current(|c, _| {
        if c.outside() {
            match mode {
                0x1c00 => {} // GL_RENDER is the only active mode.
                0x1c01 | 0x1c02 => c.error(0x502), // No feedback or selection buffer.
                _ => c.error(0x500),
            }
        }
        0
    })
}
