//! Compressed uploads, block replacement and readback on the fixed-function quad.
use super::*;

pub(super) unsafe fn verify(check: &mut impl FnMut(&str, bool)) {
    const TEX: u32 = 0xde1;
    unsafe {
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);return}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(
            glCompressedTexImage2D,
            (u32, i32, u32, i32, i32, i32, i32, *const u8)
        );
        proc!(
            glCompressedTexSubImage2DARB,
            (u32, i32, i32, i32, i32, i32, u32, i32, *const u8)
        );
        proc!(glGetCompressedTexImage, (u32, i32, *mut u8));
        let mut count = 0;
        glGetIntegerv(0x86a2, &mut count);
        let mut list = [0; 256];
        if (3..=256).contains(&count) {
            glGetIntegerv(0x86a3, list.as_mut_ptr());
        }
        check(
            "s3tc_formats",
            [0x83f0, 0x83f2, 0x83f3].iter().all(|n| list.contains(n)) && glGetError() == 0,
        );
        let level = |n, key| {
            let mut value = -1;
            glGetTexLevelParameteriv(TEX, n, key, &mut value);
            value
        };
        glTexParameteri(TEX, 0x2800, 0x2600);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexEnvi(0x2300, 0x2200, 0x2100);
        glColor4f(1., 1., 1., 1.);
        glClearColor(0., 0., 1., 1.);
        glEnable(0xbe2);
        for fmt in 0x83f0..=0x83f3 {
            let bytes = if fmt <= 0x83f1 { 8 } else { 16 };
            let mut data = [0u8; 64];
            for (i, p) in data[..4 * bytes].chunks_exact_mut(bytes).enumerate() {
                if bytes == 16 {
                    if fmt == 0x83f2 {
                        p[..8].fill(0x99)
                    } else {
                        p[0] = 153
                    }
                }
                // Opaque red, opaque green, black/transparent and red.
                let color = match i {
                    1 => 0x07e0u16,
                    2 => 0,
                    _ => 0xf800,
                };
                p[bytes - 8..bytes - 6].copy_from_slice(&color.to_le_bytes());
                if i == 2 {
                    p[bytes - 4..].fill(0xff)
                }
            }
            glCompressedTexImage2D(TEX, 0, fmt, 8, 8, 0, (4 * bytes) as i32, data.as_ptr());
            let mut width = 0.;
            glGetTexLevelParameterfv(TEX, 0, 0x1000, &mut width);
            check(
                "s3tc_level",
                width == 8.
                    && level(0, 0x1001) == 8
                    && level(0, 0x1003) == fmt as i32
                    && level(0, 0x86a1) == 1
                    && level(0, 0x86a0) == (4 * bytes) as i32
                    && glGetError() == 0,
            );
            let mut out = [0x5a; 68];
            glGetCompressedTexImage(TEX, 0, out.as_mut_ptr());
            check(
                "s3tc_read",
                out[..4 * bytes] == data[..4 * bytes]
                    && out[4 * bytes..].iter().all(|&b| b == 0x5a)
                    && glGetError() == 0,
            );
            glCompressedTexSubImage2DARB(
                TEX,
                0,
                4,
                4,
                4,
                4,
                fmt,
                bytes as i32,
                data.as_ptr().add(bytes),
            );
            data.copy_within(bytes..2 * bytes, 3 * bytes);
            glGetCompressedTexImage(TEX, 0, out.as_mut_ptr());
            check(
                "s3tc_update",
                out[..4 * bytes] == data[..4 * bytes] && glGetError() == 0,
            );
            glClear(0x4000);
            glBegin(6);
            for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                glTexCoord2f(u, v);
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
            let mut exact = true;
            for y in 0..64 {
                let mut row = [0; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let a = if bytes == 16 {
                        153
                    } else if fmt == 0x83f1 && x < 32 && y >= 32 {
                        0
                    } else {
                        255
                    };
                    exact &= p[..3]
                        == [
                            if x < 32 && y < 32 { a } else { 0 },
                            if x >= 32 { a } else { 0 },
                            255 - a,
                        ];
                }
            }
            check("s3tc_quad", exact && glGetError() == 0);
            glCompressedTexImage2D(TEX, 1, fmt, 3, 2, 0, bytes as i32, data.as_ptr());
            glCompressedTexSubImage2DARB(
                TEX,
                1,
                0,
                0,
                3,
                2,
                fmt,
                bytes as i32,
                data.as_ptr().add(bytes),
            );
            glGetCompressedTexImage(TEX, 1, out.as_mut_ptr());
            check(
                "s3tc_tail",
                level(1, 0x86a0) == bytes as i32
                    && out[..bytes] == data[bytes..2 * bytes]
                    && glGetError() == 0,
            );
            glCompressedTexImage2D(TEX, 0, fmt, 8, 8, 0, (4 * bytes - 1) as i32, data.as_ptr());
            check("s3tc_short", glGetError() == 0x501);
            glCompressedTexSubImage2DARB(TEX, 0, 2, 0, 4, 4, fmt, bytes as i32, data.as_ptr());
            check("s3tc_alignment", glGetError() == 0x502);
            glGetCompressedTexImage(TEX, 0, out.as_mut_ptr());
            check(
                "s3tc_preserved",
                out[..4 * bytes] == data[..4 * bytes] && glGetError() == 0,
            );
        }
        glDisable(0xbe2);
        // Keep texture storage encoded. The window uses ordinary RGBA, so
        // readback measures the linear values produced by the sampler.
        let draw = || {
            glClear(0x4000);
            glBegin(6);
            for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                glTexCoord2f(u, v);
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
        };
        let solid = |rgb: [u8; 3]| {
            (0..64).all(|y| {
                let mut row = [0; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                row.chunks_exact(4).all(|p| p[..3] == rgb)
            })
        };
        for fmt in 0x8c40..=0x8c43 {
            let data = [[128u8, 64, 255, 128]; 64];
            glTexImage2D(TEX, 0, fmt, 8, 8, 0, RGBA, BYTE, data.as_ptr().cast());
            draw();
            check("srgb_point", solid([55, 13, 255]) && glGetError() == 0);
            glEnable(0xbe2);
            draw();
            check(
                "srgb_alpha",
                solid(if fmt >= 0x8c42 {
                    [28, 7, 255]
                } else {
                    [55, 13, 255]
                }) && glGetError() == 0,
            );
            glDisable(0xbe2);
        }
        for fmt in 0x8c4c..=0x8c4f {
            let mut data = [0u8; 16];
            let bytes = if fmt <= 0x8c4d { 8 } else { 16 };
            data[..bytes - 8].fill(255);
            data[bytes - 8..bytes - 6].copy_from_slice(&0x8410u16.to_le_bytes());
            glCompressedTexImage2D(TEX, 0, fmt, 4, 4, 0, bytes as i32, data.as_ptr());
            draw();
            let mut out = [0; 16];
            glGetCompressedTexImage(TEX, 0, out.as_mut_ptr());
            check(
                "srgb_s3tc",
                solid([59, 57, 59]) && data == out && glGetError() == 0,
            );
        }
        // Alternating endpoints make the first generated mip ~137 encoded
        // and ~64 when subsequently sampled into a linear drawable.
        let mut data = [[0u8; 4]; 128];
        for p in data.iter_mut().skip(1).step_by(2) {
            *p = [188; 4];
        }
        glTexImage2D(TEX, 0, 0x8c43, 128, 1, 0, RGBA, BYTE, data.as_ptr().cast());
        glTexParameteri(TEX, 0x2801, 0x2601);
        draw();
        check("srgb_linear", solid([64; 3]) && glGetError() == 0);
        proc!(glGenerateMipmapEXT, (u32));
        glGenerateMipmapEXT(TEX);
        glTexParameteri(TEX, 0x2801, 0x2700);
        draw();
        check("srgb_mip", solid([64; 3]) && glGetError() == 0);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexImage2D(TEX, 0, 0x8058, 1, 1, 0, RGBA, BYTE, [0u8; 4].as_ptr());
        check("s3tc_redefined", level(0, 0x86a1) == 0 && glGetError() == 0);
    }
}
