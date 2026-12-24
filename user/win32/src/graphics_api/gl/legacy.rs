//! Scalar and vector forms share the same state and display-list commands.
use super::super::wgl::current;
use super::command;
use deados_softgl::{Command, LegacyParameter as Param};

fn scalar(kind: Param, name: u32, value: f32) {
    if kind.width(name) == Some(1) {
        command(kind.command(name, [value; 4]));
    } else {
        current(|c, _| c.error(0x500));
    }
}

// SAFETY: for a supported name the caller supplies the corresponding
// number of readable elements. Copy only those, even when compiling a list.
unsafe fn vector<T: Copy>(kind: Param, name: u32, p: *const T, convert: fn(u32, T) -> f32) {
    let Some(n) = kind.width(name) else {
        return current(|c, _| c.error(0x500));
    };
    if p.is_null() {
        return current(|c, _| c.error(0x501));
    }
    let mut values = [0.; 4];
    for (i, dst) in values[..n].iter_mut().enumerate() {
        *dst = convert(name, unsafe { p.add(i).read_unaligned() });
    }
    command(kind.command(name, values));
}

// SAFETY: the caller provides writable storage for the returned
// components. An invalid query must leave all of them untouched.
unsafe fn query<T>(kind: Param, name: u32, p: *mut T, convert: fn(u32, f32) -> T) {
    current(|c, _| {
        if p.is_null() {
            return c.error(0x501);
        }
        if let Some(values) = c.lighting_values(kind, name) {
            for (i, &v) in values.iter().enumerate() {
                unsafe { p.add(i).write_unaligned(convert(name, v)) };
            }
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glTexGeni(coord: u32, name: u32, value: i32) {
    command(Command::TexGen(coord, name, value as u32))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glColorMaterial(face: u32, mode: u32) {
    command(Command::ColorMaterial(face, mode))
}

macro_rules! setters {
    ($kind:expr, ($($arg:ident)?), $f:ident, $i:ident, $fv:ident, $iv:ident) => {
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $f($($arg: u32,)? name: u32, value: f32) {
            scalar($kind, name, value)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $i($($arg: u32,)? name: u32, value: i32) {
            scalar($kind, name, value as f32)
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $fv($($arg: u32,)? name: u32, p: *const f32) {
            unsafe { vector($kind, name, p, |_, x| x) }
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $iv($($arg: u32,)? name: u32, p: *const i32) {
            unsafe { vector($kind, name, p, Param::from_integer) }
        }
    };
}

setters!(
    Param::Light(light),
    (light),
    glLightf,
    glLighti,
    glLightfv,
    glLightiv
);
setters!(
    Param::Material(face),
    (face),
    glMaterialf,
    glMateriali,
    glMaterialfv,
    glMaterialiv
);
setters!(
    Param::Model,
    (),
    glLightModelf,
    glLightModeli,
    glLightModelfv,
    glLightModeliv
);
setters!(Param::Fog, (), glFogf, glFogi, glFogfv, glFogiv);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetLightfv(light: u32, name: u32, p: *mut f32) {
    unsafe { query(Param::Light(light), name, p, |_, x| x) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetLightiv(light: u32, name: u32, p: *mut i32) {
    unsafe { query(Param::Light(light), name, p, Param::integer) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetMaterialfv(face: u32, name: u32, p: *mut f32) {
    unsafe { query(Param::Material(face), name, p, |_, x| x) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn glGetMaterialiv(face: u32, name: u32, p: *mut i32) {
    unsafe { query(Param::Material(face), name, p, Param::integer) }
}
