//! Conventional matrices are column-major at the API boundary. Convert
//! transpose inputs while copying, before recording a display list.
use super::{command, vector};
use deados_softgl::Command;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTranslated(x: f64, y: f64, z: f64) {
    command(Command::Translate([x, y, z].map(|v| v as f32)))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glRotated(angle: f64, x: f64, y: f64, z: f64) {
    command(Command::Rotate(angle as f32, [x, y, z].map(|v| v as f32)))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glScaled(x: f64, y: f64, z: f64) {
    unsafe { glScalef(x as f32, y as f32, z as f32) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glScalef(x: f32, y: f32, z: f32) {
    command(Command::MultMatrix([
        x, 0., 0., 0., 0., y, 0., 0., 0., 0., z, 0., 0., 0., 0., 1.,
    ]))
}

macro_rules! matrices {
    ($ty:ty, $ordinary:ident, $transpose:ident, $op:ident) => {
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $ordinary(m: *const $ty) {
            // SAFETY: the caller supplies sixteen components.
            unsafe { vector(m, |v: [$ty; 16]| Command::$op(v.map(|x| x as f32))) }
        }

        unsafe extern "system" fn $transpose(m: *const $ty) {
            // SAFETY: the caller supplies sixteen components in row order.
            unsafe {
                vector(m, |v: [$ty; 16]| {
                    Command::$op(core::array::from_fn(|i| v[(i % 4) * 4 + i / 4] as f32))
                })
            }
        }
    };
}

matrices!(f32, glLoadMatrixf, glLoadTransposeMatrixf, Matrix);
matrices!(f64, glLoadMatrixd, glLoadTransposeMatrixd, Matrix);
matrices!(f32, glMultMatrixf, glMultTransposeMatrixf, MultMatrix);
matrices!(f64, glMultMatrixd, glMultTransposeMatrixd, MultMatrix);

pub(in super::super) fn transpose_address(name: &[u8]) -> Option<usize> {
    Some(match name.strip_suffix(b"ARB").unwrap_or(name) {
        b"glLoadTransposeMatrixf" => glLoadTransposeMatrixf as *const () as usize,
        b"glLoadTransposeMatrixd" => glLoadTransposeMatrixd as *const () as usize,
        b"glMultTransposeMatrixf" => glMultTransposeMatrixf as *const () as usize,
        b"glMultTransposeMatrixd" => glMultTransposeMatrixd as *const () as usize,
        _ => return None,
    })
}
