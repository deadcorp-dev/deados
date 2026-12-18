//! Mono scene adapted from Mesa demos 9.0.0, src/xdemos/glxgears.c.
//! Copyright (C) 1999-2001 Brian Paul. See licenses/mesa-demos/LICENSE.txt.
//! Rust port with WGL presentation and the original OpenGL display lists.
extern crate alloc;
use core::f32::consts::{FRAC_PI_2, PI, TAU};
use win32::opengl32::*;
const QUADS: u32 = 7;
const QUAD_STRIP: u32 = 8;
const FRONT: u32 = 0x404;
const AMBIENT_AND_DIFFUSE: u32 = 0x1602;
const LIGHT0: u32 = 0x4000;
const POSITION: u32 = 0x1203;
const FLAT: u32 = 0x1d00;
const SMOOTH: u32 = 0x1d01;

// Reduce before evaluating the odd Taylor polynomial on [-pi/2, pi/2].
// One pair per profile sample, never per pixel.
fn sin(mut x: f32) -> f32 {
    x -= ((x / TAU) as i32 as f32) * TAU;
    if x > PI {
        x -= TAU;
    }
    if x < -PI {
        x += TAU;
    }
    if x > FRAC_PI_2 {
        x = PI - x;
    }
    if x < -FRAC_PI_2 {
        x = -PI - x;
    }
    let t = x * x;
    x * (1.0
        - t * (1.0 / 6.0
            - t * (1.0 / 120.0 - t * (1.0 / 5040.0 - t * (1.0 / 362880.0 - t / 39916800.0)))))
}

fn point(r: f32, a: f32) -> [f32; 2] {
    [r * sin(a + FRAC_PI_2), r * sin(a)]
}

unsafe fn gear(inner: f32, outer: f32, width: f32, teeth: usize) {
    let (base, tip, h) = (outer - 0.35, outer + 0.35, width * 0.5);
    let step = TAU / teeth as f32;
    let da = step * 0.25;
    let vertex = |[x, y]: [f32; 2], z| unsafe {
        glTexCoord2f(x * 0.25 + 0.5, (y + z * 0.5) * 0.25 + 0.5);
        glVertex3f(x, y, z)
    };
    let tooth = |a: f32| {
        [
            point(base, a),
            point(tip, a + da),
            point(tip, a + 2. * da),
            point(base, a + 3. * da),
        ]
    };
    unsafe {
        glShadeModel(FLAT);
        for sign in [1., -1.] {
            let z = h * sign;
            glNormal3f(0., 0., sign);
            glBegin(QUAD_STRIP);
            for i in 0..=teeth {
                let a = i as f32 * step;
                let pair = |b| {
                    let p = point(inner, a);
                    let q = point(base, b);
                    if sign > 0. {
                        vertex(p, z);
                        vertex(q, z)
                    } else {
                        vertex(q, z);
                        vertex(p, z)
                    }
                };
                pair(a);
                if i < teeth {
                    pair(a + 3. * da)
                }
            }
            glEnd();
            glBegin(QUADS);
            for i in 0..teeth {
                let mut corners = tooth(i as f32 * step);
                if sign < 0. {
                    corners.reverse()
                }
                for p in corners {
                    vertex(p, z)
                }
            }
            glEnd();
        }

        // The second vertex of each pair supplies the side's flat normal.
        // GL_NORMALIZE is enabled when the list is played back.
        let pair = |p| {
            vertex(p, h);
            vertex(p, -h)
        };
        glBegin(QUAD_STRIP);
        for i in 0..teeth {
            let a = i as f32 * step;
            let [p, q, r, s] = tooth(a);
            let [x, y] = point(1., a);
            pair(p);
            glNormal3f(q[1] - p[1], p[0] - q[0], 0.);
            pair(q);
            glNormal3f(x, y, 0.);
            pair(r);
            glNormal3f(s[1] - r[1], r[0] - s[0], 0.);
            pair(s);
            glNormal3f(x, y, 0.);
        }
        pair([base, 0.]);
        glEnd();

        glShadeModel(SMOOTH);
        glBegin(QUAD_STRIP);
        for i in 0..=teeth {
            let [x, y] = point(1., i as f32 * step);
            glNormal3f(-x, -y, 0.);
            vertex([inner * x, inner * y], -h);
            vertex([inner * x, inner * y], h);
        }
        glEnd();
    }
}

/// Use a repeating brushed checker pattern with a narrow polished edge.
pub unsafe fn texture(mode: u8) {
    const TEX: u32 = 0xde1;
    unsafe {
        glBindTexture(TEX, 0);
        if mode == 0 {
            glDisable(TEX);
            return;
        }
        if mode == 1 {
            let image: [[u8; 4]; 32 * 32] = core::array::from_fn(|i| {
                let (x, y) = (i % 32, i / 32);
                let shade = if x % 8 == 0 || y % 8 == 0 {
                    255
                } else if (x / 8 + y / 8) % 2 == 0 {
                    196
                } else {
                    105
                };
                [shade, shade, shade, 255]
            });
            glTexImage2D(
                TEX,
                0,
                0x8058,
                32,
                32,
                0,
                0x1908,
                0x1401,
                image.as_ptr().cast(),
            );
        }
        let filter = if mode == 1 { 0x2600 } else { 0x2601 };
        glTexParameteri(TEX, 0x2800, filter);
        glTexParameteri(TEX, 0x2801, filter);
        glEnable(TEX);
    }
}

/// A fine checker whose mip levels have distinct tints to show changes in LOD.
pub unsafe fn mipmap(name: &mut u32) -> bool {
    const TEX: u32 = 0xde1;
    unsafe {
        if *name == 0 {
            let mut pixels = alloc::vec::Vec::new();
            if pixels.try_reserve_exact(256 * 256).is_err() {
                return false;
            }
            glGenTextures(1, name);
            if *name == 0 {
                return false;
            }
            glBindTexture(TEX, *name);
            for level in 0..=8 {
                let side = 256usize >> level;
                pixels.clear();
                let tint = 240 - 18 * level as u8;
                for y in 0..side {
                    for x in 0..side {
                        let shade = if level == 0 && (x ^ y) & 1 == 0 {
                            60
                        } else {
                            tint
                        };
                        pixels.push([shade, 255 - shade / 2, 200, 255]);
                    }
                }
                glTexImage2D(
                    TEX,
                    level,
                    0x8058,
                    side as i32,
                    side as i32,
                    0,
                    0x1908,
                    0x1401,
                    pixels.as_ptr().cast(),
                );
            }
            glTexParameteri(TEX, 0x2800, 0x2601);
            glTexParameteri(TEX, 0x2801, 0x2703);
        } else {
            glBindTexture(TEX, *name);
        }
        glEnable(TEX);
    }
    true
}

pub unsafe fn init() -> u32 {
    unsafe {
        glLightfv(LIGHT0, POSITION, [5., 5., 10., 0.].as_ptr());
        for cap in [0xb44, 0xb50, LIGHT0, 0xb71] {
            glEnable(cap)
        }
        let base = glGenLists(3);
        if base == 0 {
            return 0;
        }
        for (i, (color, inner, outer, width, teeth)) in [
            ([0.8, 0.1, 0., 1.], 1., 4., 1., 20),
            ([0., 0.8, 0.2, 1.], 0.5, 2., 2., 10),
            ([0.2, 0.2, 1., 1.], 1.3, 2., 0.5, 10),
        ]
        .into_iter()
        .enumerate()
        {
            glNewList(base + i as u32, 0x1300);
            glMaterialfv(FRONT, AMBIENT_AND_DIFFUSE, color.as_ptr());
            gear(inner, outer, width, teeth);
            glEndList();
        }
        glEnable(0xba1);
        base
    }
}

pub unsafe fn reshape(w: i32, h: i32) {
    let aspect = h as f64 / w as f64;
    unsafe {
        glViewport(0, 0, w, h);
        glMatrixMode(0x1701);
        glLoadIdentity();
        glFrustum(-1., 1., -aspect, aspect, 5., 60.);
        glMatrixMode(0x1700);
        glLoadIdentity();
        glTranslatef(0., 0., -40.);
    }
}

pub unsafe fn draw(base: u32, angle: f32, pitch: f32, yaw: f32) {
    unsafe {
        glClear(0x4000 | 0x100);
        glPushMatrix();
        glRotatef(pitch, 1., 0., 0.);
        glRotatef(yaw, 0., 1., 0.);
        for (id, x, y, spin) in [
            (base, -3., -2., angle),
            (base + 1, 3.1, -2., -2. * angle - 9.),
            (base + 2, -3.1, 4.2, -2. * angle - 25.),
        ] {
            glPushMatrix();
            glTranslatef(x, y, 0.);
            glRotatef(spin, 0., 0., 1.);
            glCallList(id);
            glPopMatrix();
        }
        glPopMatrix();
    }
}
