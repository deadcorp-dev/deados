//! Core names are PE exports. WGL extension lookup remains separate.
use super::wgl::{current, resize};
use deados_softgl::Command;
mod legacy;
pub(super) fn command(cmd: Command) {
    current(|c, s| c.submit(s, cmd))
}
unsafe fn vector(name: u32, supported: u32, p: *const f32, cmd: impl FnOnce([f32; 4]) -> Command) {
    current(|c, s| {
        // Other parameter names can describe shorter vectors.
        if name != supported {
            c.error(0x500)
        } else if p.is_null() {
            c.error(0x501)
        } else {
            c.submit(s, cmd(unsafe { p.cast::<[f32; 4]>().read_unaligned() }))
        }
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glClear(mask: u32) {
    command(Command::Clear(mask))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glClearColor(r: f32, g: f32, b: f32, alpha: f32) {
    command(Command::ClearRgba([r, g, b, alpha]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glColor3f(r: f32, g: f32, b: f32) {
    command(Command::Color([r, g, b]))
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
pub unsafe extern "system" fn glNormal3f(x: f32, y: f32, z: f32) {
    command(Command::Normal([x, y, z]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glVertex3f(x: f32, y: f32, z: f32) {
    command(Command::Vertex([x, y, z]))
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
pub unsafe extern "system" fn glViewport(x: i32, y: i32, w: i32, h: i32) {
    resize();
    command(Command::Viewport([x, y, w, h]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glLightfv(light: u32, name: u32, p: *const f32) {
    unsafe { vector(name, 0x1203, p, |v| Command::Light(light, name, v)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glMaterialfv(face: u32, name: u32, p: *const f32) {
    unsafe { vector(name, 0x1602, p, |v| Command::Material(face, name, v)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGenLists(count: i32) -> u32 {
    current(|c, _| c.gen_lists(count))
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
    current(|c, _| c.delete_lists(id, count))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetError() -> u32 {
    current(|c, _| c.take_error())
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
            0x1f02 => c"2.0 DeadOS experimental software subset (incomplete)"
                .as_ptr()
                .cast(),
            0x8b8c => c"1.20 DeadOS experimental subset".as_ptr().cast(),
            0x1f03 => c"".as_ptr().cast(),
            _ => {
                c.error(0x500);
                core::ptr::null()
            }
        }
    })
}
