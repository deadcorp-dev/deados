//! OpenGL 1.0 numeric and vector forms. Capture values at the entry
//! point so a display list never borrows the caller's array.
use super::{command, coordinates, invalid, vector};
use deados_softgl::Command;

macro_rules! forms {
    ($ty:ty, $n:literal, $one:ident, $vec:ident, [$($arg:ident),+], $make:expr) => {
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $one($($arg: $ty),+) {
            command(($make)([$($arg),+]))
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $vec(p: *const $ty) {
            // SAFETY: the caller supplies the indicated number of components.
            unsafe { vector::<$ty, $n>(p, $make) }
        }
    };
}

// Match the normalized client arrays. Signed zero maps to zero on the
// tested Windows driver. Floating-point current values remain unbounded.
macro_rules! colors {
    ($ty:ty, $c3:ident, $v3:ident, $c4:ident, $v4:ident, $convert:expr) => {
        forms!($ty, 3, $c3, $v3, [r, g, b], |v: [$ty; 3]| Command::Color(
            v.map($convert)
        ));
        forms!($ty, 4, $c4, $v4, [r, g, b, a], |v: [$ty; 4]| Command::Rgba(
            v.map($convert)
        ));
    };
}

macro_rules! signed {
    ($ty:ty, $c3:ident, $v3:ident, $c4:ident, $v4:ident, $normal:ident, $nv:ident) => {
        colors!($ty, $c3, $v3, $c4, $v4, |x| (x as f32 / <$ty>::MAX as f32)
            .max(-1.));
        forms!($ty, 3, $normal, $nv, [x, y, z], |v: [$ty; 3]| {
            Command::Normal(v.map(|x| (x as f32 / <$ty>::MAX as f32).max(-1.)))
        });
    };
}

signed!(
    i8,
    glColor3b,
    glColor3bv,
    glColor4b,
    glColor4bv,
    glNormal3b,
    glNormal3bv
);
signed!(
    i16,
    glColor3s,
    glColor3sv,
    glColor4s,
    glColor4sv,
    glNormal3s,
    glNormal3sv
);
signed!(
    i32,
    glColor3i,
    glColor3iv,
    glColor4i,
    glColor4iv,
    glNormal3i,
    glNormal3iv
);
colors!(u8, glColor3ub, glColor3ubv, glColor4ub, glColor4ubv, |v| v
    as f32
    / 255.);
colors!(u16, glColor3us, glColor3usv, glColor4us, glColor4usv, |v| v
    as f32
    / 65535.);
colors!(u32, glColor3ui, glColor3uiv, glColor4ui, glColor4uiv, |v| v
    as f32
    / u32::MAX as f32);
colors!(f32, glColor3f, glColor3fv, glColor4f, glColor4fv, |v| v);
colors!(f64, glColor3d, glColor3dv, glColor4d, glColor4dv, |v| v
    as f32);
forms!(f32, 3, glNormal3f, glNormal3fv, [x, y, z], Command::Normal);
forms!(f64, 3, glNormal3d, glNormal3dv, [x, y, z], |v: [f64; 3]| {
    Command::Normal(v.map(|x| x as f32))
});

macro_rules! geometry {
    ($ty:ty, $p2:ident, $v2:ident, $p3:ident, $v3:ident, $p4:ident, $v4:ident, $rect:ident, $rv:ident) => {
        forms!($ty, 2, $p2, $v2, [x, y], |v: [$ty; 2]| Command::Position(
            coordinates(v.map(|x| x as f32))
        ));
        forms!($ty, 3, $p3, $v3, [x, y, z], |v: [$ty; 3]| Command::Vertex(
            v.map(|x| x as f32)
        ));
        forms!($ty, 4, $p4, $v4, [x, y, z, w], |v: [$ty; 4]| {
            Command::Position(v.map(|x| x as f32))
        });

        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $rect(x1: $ty, y1: $ty, x2: $ty, y2: $ty) {
            command(Command::Rect([x1, y1, x2, y2].map(|x| x as f32)))
        }
        #[cfg_attr(feature = "exports", unsafe(no_mangle))]
        pub unsafe extern "system" fn $rv(a: *const $ty, b: *const $ty) {
            if a.is_null() || b.is_null() {
                return invalid();
            }
            // SAFETY: each pointer names one two-component corner.
            unsafe {
                let [x1, y1] = a.cast::<[$ty; 2]>().read_unaligned();
                let [x2, y2] = b.cast::<[$ty; 2]>().read_unaligned();
                $rect(x1, y1, x2, y2);
            }
        }
    };
}

geometry!(
    i16,
    glVertex2s,
    glVertex2sv,
    glVertex3s,
    glVertex3sv,
    glVertex4s,
    glVertex4sv,
    glRects,
    glRectsv
);
geometry!(
    i32,
    glVertex2i,
    glVertex2iv,
    glVertex3i,
    glVertex3iv,
    glVertex4i,
    glVertex4iv,
    glRecti,
    glRectiv
);
geometry!(
    f32,
    glVertex2f,
    glVertex2fv,
    glVertex3f,
    glVertex3fv,
    glVertex4f,
    glVertex4fv,
    glRectf,
    glRectfv
);
geometry!(
    f64,
    glVertex2d,
    glVertex2dv,
    glVertex3d,
    glVertex3dv,
    glVertex4d,
    glVertex4dv,
    glRectd,
    glRectdv
);

forms!(
    f64,
    2,
    glRasterPos2d,
    glRasterPos2dv,
    [x, y],
    |v: [f64; 2]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    f32,
    2,
    glRasterPos2f,
    glRasterPos2fv,
    [x, y],
    |v: [f32; 2]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    i32,
    2,
    glRasterPos2i,
    glRasterPos2iv,
    [x, y],
    |v: [i32; 2]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    i16,
    2,
    glRasterPos2s,
    glRasterPos2sv,
    [x, y],
    |v: [i16; 2]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    f64,
    3,
    glRasterPos3d,
    glRasterPos3dv,
    [x, y, z],
    |v: [f64; 3]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    f32,
    3,
    glRasterPos3f,
    glRasterPos3fv,
    [x, y, z],
    |v: [f32; 3]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    i32,
    3,
    glRasterPos3i,
    glRasterPos3iv,
    [x, y, z],
    |v: [i32; 3]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    i16,
    3,
    glRasterPos3s,
    glRasterPos3sv,
    [x, y, z],
    |v: [i16; 3]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    f64,
    4,
    glRasterPos4d,
    glRasterPos4dv,
    [x, y, z, w],
    |v: [f64; 4]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    f32,
    4,
    glRasterPos4f,
    glRasterPos4fv,
    [x, y, z, w],
    |v: [f32; 4]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    i32,
    4,
    glRasterPos4i,
    glRasterPos4iv,
    [x, y, z, w],
    |v: [i32; 4]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

forms!(
    i16,
    4,
    glRasterPos4s,
    glRasterPos4sv,
    [x, y, z, w],
    |v: [i16; 4]| Command::RasterPos(coordinates(v.map(|x| x as f32)))
);

macro_rules! window_positions {
    ($(($ty:ty, $n:literal, $one:ident, $vec:ident, $($arg:ident),+)),+ $(,)?) => {
        $(
            unsafe extern "system" fn $one($($arg: $ty),+) {
                command(Command::WindowPos(coordinates([$($arg as f32),+])))
            }
            unsafe extern "system" fn $vec(p: *const $ty) {
                // SAFETY: the client supplies the indicated vector.
                unsafe { vector(p, |v: [$ty; $n]| Command::WindowPos(coordinates(v.map(|a| a as f32)))) }
            }
        )+
        pub(in super::super) fn window_pos_address(name: &[u8]) -> Option<usize> {
            let name = name.strip_suffix(b"ARB").unwrap_or(name);
            $(
                if name == stringify!($one).as_bytes() { return Some($one as *const () as usize); }
                if name == stringify!($vec).as_bytes() { return Some($vec as *const () as usize); }
            )+
            None
        }
    };
}

window_positions!(
    (f64, 2, glWindowPos2d, glWindowPos2dv, x, y),
    (f32, 2, glWindowPos2f, glWindowPos2fv, x, y),
    (i32, 2, glWindowPos2i, glWindowPos2iv, x, y),
    (i16, 2, glWindowPos2s, glWindowPos2sv, x, y),
    (f64, 3, glWindowPos3d, glWindowPos3dv, x, y, z),
    (f32, 3, glWindowPos3f, glWindowPos3fv, x, y, z),
    (i32, 3, glWindowPos3i, glWindowPos3iv, x, y, z),
    (i16, 3, glWindowPos3s, glWindowPos3sv, x, y, z),
);
