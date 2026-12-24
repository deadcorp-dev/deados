//! RGTC block storage and filtering on the current 64 by 64 drawable.
use super::*;

pub(super) unsafe fn verify(check: &mut impl FnMut(&str, bool)) {
    unsafe {
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=> {
                let address = wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address < 4 || address == usize::MAX { check(stringify!($name),false);return }
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(
            glCompressedTexImage2D,
            (u32, i32, u32, i32, i32, i32, i32, *const u8)
        );
        proc!(glTextureStorage2D, (u32, i32, u32, i32, i32));
        proc!(
            glCompressedTextureSubImage2D,
            (u32, i32, i32, i32, i32, i32, u32, i32, *const u8)
        );
        proc!(glGetCompressedTextureImage, (u32, i32, i32, *mut u8));
        proc!(
            glGetCompressedTextureSubImage,
            (u32, i32, i32, i32, i32, i32, i32, i32, i32, *mut u8)
        );
        proc!(
            glGetTextureSubImage,
            (
                u32,
                i32,
                i32,
                i32,
                i32,
                i32,
                i32,
                i32,
                u32,
                u32,
                i32,
                *mut u8
            )
        );
        let size = integer(0x86a2);
        let mut formats = [0; 256];
        if (4..=256).contains(&size) {
            glGetIntegerv(0x86a3, formats.as_mut_ptr());
        }
        check(
            "rgtc_formats",
            // The general-purpose list excludes formats with special
            // restrictions (GL 4.6 section 8.5).
            (4..=256).contains(&size)
                && (0x8dbb..=0x8dbe).all(|n| !formats.contains(&n))
                && glGetError() == 0,
        );
        let level = |n, key| {
            let mut v = -1;
            glGetTexLevelParameteriv(TEX, n, key, &mut v);
            v
        };
        let draw = |u, filter, red, green| {
            glTexParameteri(TEX, 0x2800, filter);
            glTexParameteri(TEX, 0x2801, filter);
            glTexCoord2f(u, 0.5);
            glBegin(6);
            for [x, y] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
                glVertex3f(x, y, 0.);
            }
            glEnd();
            // The single-threaded probe owns this scratch buffer.
            static mut IMAGE: [[u8; 4]; 4096] = [[0; 4]; 4096];
            let out = &mut *(&raw mut IMAGE);
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, out.as_mut_ptr().cast());
            let e = glGetError();
            out.iter().all(|p| p[..3] == [red, green, 0]) && e == 0
        };
        for fmt in 0x8dbb..=0x8dbe {
            let signed = fmt == 0x8dbc || fmt == 0x8dbe;
            let rg = fmt >= 0x8dbd;
            let bytes = if rg { 16 } else { 8 };
            let n = bytes as i32;
            let mut tex = 0;
            glGenTextures(1, &mut tex);
            glBindTexture(TEX, tex);
            let mut data = [0u8; 32];
            data[0] = if signed { 127 } else { 255 };
            data[1] = if signed { 129 } else { 0 };
            // Every row has selectors 0, 2, (1 or 4), 0.
            let row = if signed { 0x50 } else { 0x110 };
            let pair = row | (row << 12);
            for i in 0..6 {
                data[2 + i] = (pair >> (8 * (i % 3))) as u8;
            }
            if rg {
                data[8] = if signed { 64 } else { 55 };
            }
            data[bytes] = if signed { 32 } else { 191 };
            if rg {
                data[bytes + 8] = if signed { 112 } else { 219 };
            }
            glCompressedTexImage2D(TEX, 0, fmt, 8, 4, 0, 2 * n, data.as_ptr());
            check(
                "rgtc_define",
                glGetError() == 0
                    && level(0, 0x1003) == fmt as i32
                    && level(0, 0x86a0) == 2 * n
                    && level(0, 0x86a1) == 1,
            );
            let kind = if signed { 0x8f9c } else { 0x8c17 };
            check(
                "rgtc_components",
                level(0, 0x805c) == 8
                    && level(0, 0x805d) == if rg { 8 } else { 0 }
                    && level(0, 0x805e) == 0
                    && level(0, 0x805f) == 0
                    && level(0, 0x8c10) == kind
                    && level(0, 0x8c11) == if rg { kind } else { 0 }
                    && glGetError() == 0,
            );
            let mut out = [0x5a; 68];
            glGetCompressedTextureImage(tex, 0, out.len() as i32, out.as_mut_ptr());
            check(
                "rgtc_blocks",
                glGetError() == 0
                    && out[..2 * bytes] == data[..2 * bytes]
                    && out[2 * bytes..].iter().all(|&b| b == 0x5a),
            );
            glCompressedTexImage2D(TEX, 0, fmt, 8, 4, 0, 2 * n - 1, data.as_ptr());
            check("rgtc_length", glGetError() == 0x501);
            glCompressedTextureSubImage2D(tex, 0, 1, 0, 4, 4, fmt, n, data.as_ptr());
            // Intel reports INVALID_VALUE. The specification requires
            // INVALID_OPERATION, checked separately in the host suite.
            check("rgtc_alignment", matches!(glGetError(), 0x501 | 0x502));
            let mut rgba = [[9f32; 4]; 4];
            glGetTextureSubImage(
                tex,
                0,
                0,
                0,
                0,
                4,
                1,
                1,
                RGBA,
                0x1406,
                63,
                rgba.as_mut_ptr().cast(),
            );
            check("rgtc_short", glGetError() == 0x502 && rgba == [[9.; 4]; 4]);
            glGetTextureSubImage(
                tex,
                0,
                0,
                0,
                0,
                4,
                1,
                1,
                RGBA,
                0x1406,
                64,
                rgba.as_mut_ptr().cast(),
            );
            let near = |a: f32, b: f32| (a - b).abs() < 0.0001;
            let expected_g = if !rg {
                0.
            } else if signed {
                64. / 127.
            } else {
                55. / 255.
            };
            check(
                "rgtc_floats",
                glGetError() == 0
                    && rgba[0][0] == 1.
                    && near(rgba[1][0], if signed { 5. / 7. } else { 6. / 7. })
                    && near(rgba[2][0], if signed { -1. } else { 4. / 7. })
                    && rgba
                        .iter()
                        .all(|p| near(p[1], expected_g) && p[2] == 0. && p[3] == 1.),
            );
            let g = if !rg {
                0
            } else if signed {
                129
            } else {
                55
            };
            check(
                "rgtc_point",
                draw(0.1875, 0x2600, if signed { 182 } else { 219 }, g),
            );
            // U*8-0.5 = 1.25. A byte-rounded UNORM pair would give
            // 201 and clamping the signed negative tap would give 137.
            check(
                "rgtc_linear",
                draw(0.21875, 0x2601, if signed { 73 } else { 200 }, g),
            );
            glCompressedTextureSubImage2D(tex, 0, 0, 0, 4, 4, fmt, n, data.as_ptr().add(bytes));
            glGetCompressedTextureSubImage(tex, 0, 0, 0, 0, 4, 4, 1, n, out.as_mut_ptr());
            check(
                "rgtc_patch",
                glGetError() == 0 && out[..bytes] == data[bytes..2 * bytes],
            );
            check(
                "rgtc_updated",
                draw(
                    0.1875,
                    0x2600,
                    if signed { 64 } else { 191 },
                    if !rg {
                        0
                    } else if signed {
                        225
                    } else {
                        219
                    },
                ),
            );
            glPixelStorei(0xd00, 1);
            let mut pair = [0u32; 3];
            glGetTextureSubImage(
                tex,
                0,
                0,
                0,
                0,
                1,
                1,
                1,
                0x8227,
                0x1406,
                8,
                pair.as_mut_ptr().cast(),
            );
            glPixelStorei(0xd00, 0);
            let [r, g, _] = pair.map(|v| f32::from_bits(v.swap_bytes()));
            check(
                "rgtc_swap",
                glGetError() == 0
                    && near(r, if signed { 32. / 127. } else { 191. / 255. })
                    && near(
                        g,
                        if !rg {
                            0.
                        } else if signed {
                            112. / 127.
                        } else {
                            219. / 255.
                        },
                    )
                    && pair[2] == 0,
            );
            glDeleteTextures(1, &tex);
            glGenTextures(1, &mut tex);
            glBindTexture(TEX, tex);
            glTextureStorage2D(tex, 3, fmt, 7, 5);
            // Cover the last partial row and column in a full update.
            let mut edge = [0u8; 64];
            edge[3 * bytes..4 * bytes].copy_from_slice(&data[..bytes]);
            glCompressedTextureSubImage2D(tex, 0, 0, 0, 7, 5, fmt, 4 * n, edge.as_ptr());
            glCompressedTextureSubImage2D(tex, 2, 0, 0, 1, 1, fmt, n, data.as_ptr().add(bytes));
            out.fill(0x5a);
            glGetCompressedTextureImage(tex, 0, 4 * n, out.as_mut_ptr());
            check(
                "rgtc_edge",
                glGetError() == 0 && out[3 * bytes..4 * bytes] == data[..bytes],
            );
            glGetCompressedTextureImage(tex, 2, n, out.as_mut_ptr());
            check(
                "rgtc_tail",
                glGetError() == 0
                    && level(2, 0x86a0) == n
                    && out[..bytes] == data[bytes..2 * bytes],
            );
            glTexParameteri(TEX, 0x813c, 2);
            check(
                "rgtc_base",
                draw(
                    0.5,
                    0x2600,
                    if signed { 64 } else { 191 },
                    if !rg {
                        0
                    } else if signed {
                        225
                    } else {
                        219
                    },
                ),
            );
            glDeleteTextures(1, &tex);
            check(
                "rgtc_delete",
                integer(0x8069) == 0 && glIsTexture(tex) == 0 && glGetError() == 0,
            );
        }
        glTexCoord2f(0., 0.);
    }
}
