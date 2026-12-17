//! Fixed-function vector and scalar entry points.
use super::super::wgl::current;
use super::{command, vector};
use deados_softgl::Command;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glNormal3fv(p: *const f32) {
    if p.is_null() {
        current(|c, _| c.error(0x501));
        return;
    }
    command(Command::Normal(unsafe {
        p.cast::<[f32; 3]>().read_unaligned()
    }))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexGeni(coord: u32, name: u32, value: i32) {
    command(Command::TexGen(coord, name, value as u32))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glColorMaterial(face: u32, mode: u32) {
    command(Command::ColorMaterial(face, mode))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glLightf(light: u32, name: u32, value: f32) {
    command(Command::LightScalar(light, name, value))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glLightModelfv(name: u32, p: *const f32) {
    unsafe { vector(name, 0xb53, p, Command::LightModel) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFogi(name: u32, value: i32) {
    command(Command::Fog(name, [value as f32; 4]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFogf(name: u32, value: f32) {
    command(Command::Fog(name, [value; 4]))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glFogfv(name: u32, p: *const f32) {
    if p.is_null() {
        current(|c, _| c.error(0x501));
        return;
    }
    let value = unsafe {
        if name == 0xb66 {
            p.cast::<[f32; 4]>().read_unaligned()
        } else {
            [p.read_unaligned(); 4]
        }
    };
    command(Command::Fog(name, value))
}
