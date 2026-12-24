//! Windows OpenGL 1.0 numeric forms and 1.1 interleaved arrays.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}

const BYTE: u32 = 0x1401;
const RGBA: u32 = 0x1908;
const T0: u32 = 0x84c0;
const T1: u32 = T0 + 1;
const ARRAY: u32 = 0x8078;
const FLOAT: u32 = 0x1406;
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];

unsafe fn strips(left: [u8; 3], right: [u8; 3]) -> bool {
    let mut row = [[0u8; 4]; 64];
    unsafe { glReadPixels(0, 32, 64, 1, RGBA, BYTE, row.as_mut_ptr().cast()) }
    row.iter()
        .enumerate()
        .all(|(i, p)| p[..3] == if i < 32 { left } else { right })
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        let mut line = [0; 80];
        let n = label.len();
        line[..n].copy_from_slice(label.as_bytes());
        line[n] = b'=';
        line[n + 1] = b'0' + ok as u8;
        line[n + 2] = 10;
        unsafe {
            OutputDebugStringA(line.as_ptr());
            WriteFile(
                GetStdHandle(-11i32 as u32),
                line.as_ptr().cast(),
                (n + 3) as u32,
                &mut 0,
                null_mut(),
            );
        }
        failures += u32::from(!ok);
    };
    unsafe {
        let class = [83u16, 84, 65, 84, 73, 67, 0];
        let w = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x96000000,
            200,
            200,
            64,
            64,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        check("window", !w.is_null());
        let dc = GetDC(w);
        let fmt = PixelFormatDescriptor {
            size: 40,
            version: 1,
            flags: 0x25,
            color_bits: 24,
            depth_bits: 24,
            ..Default::default()
        };
        let i = ChoosePixelFormat(dc, &fmt);
        check("format", i > 0 && SetPixelFormat(dc, i, &fmt) != 0);
        let ctx = wglCreateContext(dc);
        let ok = !ctx.is_null() && wglMakeCurrent(dc, ctx) != 0;
        check("context", ok);
        if !ok {
            ExitProcess(254)
        }
        glViewport(0, 0, 64, 64);
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }

        proc!(glClientActiveTexture, (u32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        let current = |name| {
            let mut v = [-10f64; 4];
            glGetDoublev(name, v.as_mut_ptr());
            v
        };
        let get = |name| {
            let mut v = -1;
            glGetIntegerv(name, &mut v);
            v
        };
        let pointer = |name| {
            let mut p = null_mut();
            glGetPointerv(name, &mut p);
            p as usize
        };

        // Each scalar and vector spelling is a separate opengl32 import.
        // On x86 the narrower arguments still occupy full stack slots.
        // The Intel driver returned 0x3f800004 for UINT_MAX. Allow
        // four binary32 steps at 1 for the integer conversion.
        let close = |expected: [f64; 4]| {
            current(0xb00)
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() <= 4. * f32::EPSILON as f64)
        };
        macro_rules! colors {
            ($c3:ident, $v3:ident, $c4:ident, $v4:ident, $lo:expr, $hi:expr, $low:expr) => {{
                $c3($lo, 0 as _, $hi);
                check(stringify!($c3), close([$low, 0., 1., 1.]));
                $v3([$hi, $lo, 0 as _].as_ptr());
                check(stringify!($v3), close([1., $low, 0., 1.]));
                $c4($hi, $lo, 0 as _, $lo);
                check(stringify!($c4), close([1., $low, 0., $low]));
                $v4([$lo, $hi, $lo, 0 as _].as_ptr());
                check(stringify!($v4), close([$low, 1., $low, 0.]));
            }};
        }
        colors!(
            glColor3b,
            glColor3bv,
            glColor4b,
            glColor4bv,
            i8::MIN,
            i8::MAX,
            -1.
        );
        colors!(
            glColor3s,
            glColor3sv,
            glColor4s,
            glColor4sv,
            i16::MIN,
            i16::MAX,
            -1.
        );
        colors!(
            glColor3i,
            glColor3iv,
            glColor4i,
            glColor4iv,
            i32::MIN,
            i32::MAX,
            -1.
        );
        colors!(
            glColor3ub,
            glColor3ubv,
            glColor4ub,
            glColor4ubv,
            0,
            u8::MAX,
            0.
        );
        colors!(
            glColor3us,
            glColor3usv,
            glColor4us,
            glColor4usv,
            0,
            u16::MAX,
            0.
        );
        colors!(
            glColor3ui,
            glColor3uiv,
            glColor4ui,
            glColor4uiv,
            0,
            u32::MAX,
            0.
        );
        colors!(glColor3f, glColor3fv, glColor4f, glColor4fv, -1.5, 1., -1.5);
        colors!(glColor3d, glColor3dv, glColor4d, glColor4dv, -1.5, 1., -1.5);
        glColor4d(-1.5, 0.5, 3., 1.25);
        check("current_unclamped", current(0xb00) == [-1.5, 0.5, 3., 1.25]);
        glColor4ub(0, 128, 255, 64);
        let c = current(0xb00);
        check(
            "byte_fractions",
            (c[1] - 128. / 255.).abs() < 1e-6 && (c[3] - 64. / 255.).abs() < 1e-6,
        );
        macro_rules! normals {
            ($n:ident, $v:ident, $lo:expr, $hi:expr, $low:expr) => {{
                $n($lo, 0 as _, $hi);
                check(stringify!($n), current(0xb02) == [$low, 0., 1., -10.]);
                $v([$hi, $lo, 0 as _].as_ptr());
                check(stringify!($v), current(0xb02) == [1., $low, 0., -10.]);
            }};
        }
        normals!(glNormal3b, glNormal3bv, i8::MIN, i8::MAX, -1.);
        normals!(glNormal3s, glNormal3sv, i16::MIN, i16::MAX, -1.);
        normals!(glNormal3i, glNormal3iv, i32::MIN, i32::MAX, -1.);
        normals!(glNormal3f, glNormal3fv, -2., 1., -2.);
        normals!(glNormal3d, glNormal3dv, -2., 1., -2.);
        let mut matrix = [-1f64; 17];
        glGetDoublev(0xba6, matrix.as_mut_ptr());
        check(
            "double_matrix",
            matrix[..16]
                .iter()
                .enumerate()
                .all(|(i, &n)| n == if i % 5 == 0 { 1. } else { 0. })
                && matrix[16] == -1.,
        );
        glGetDoublev(0xffff, matrix.as_mut_ptr());
        check("double_error", glGetError() == 0x500 && matrix[0] == 1.);

        macro_rules! geometry {
            ($name:literal,$v2:ident,$v2p:ident,$v3:ident,$v3p:ident,$v4:ident,$v4p:ident,$rect:ident,$rectp:ident) => {{
                glBegin(7);
                glColor3d(2., -1., 0.);
                $v2(-1 as _, -1 as _);
                $v2p([0 as _, -1 as _].as_ptr());
                $v3(0 as _, 1 as _, 0 as _);
                $v3p([-1 as _, 1 as _, 0 as _].as_ptr());
                glColor3ub(0, 255, 0);
                $v4(0 as _, -2 as _, 0 as _, 2 as _);
                $v4p([2 as _, -2 as _, 0 as _, 2 as _].as_ptr());
                $v4(2 as _, 2 as _, 0 as _, 2 as _);
                $v4p([0 as _, 2 as _, 0 as _, 2 as _].as_ptr());
                glEnd();
                check($name, strips(RED, GREEN));
                $rect(-1 as _, -1 as _, 0 as _, 1 as _);
                glColor3us(65535, 0, 0);
                $rectp([1 as _, 1 as _].as_ptr(), [0 as _, -1 as _].as_ptr());
                check(stringify!($rect), strips(GREEN, RED));
            }};
        }
        geometry!(
            "short_vertices",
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
            "integer_vertices",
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
            "float_vertices",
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
            "double_vertices",
            glVertex2d,
            glVertex2dv,
            glVertex3d,
            glVertex3dv,
            glVertex4d,
            glVertex4dv,
            glRectd,
            glRectdv
        );

        // The green rectangle ends at NDC x=0.5. Treating w as one
        // instead would cover the rightmost red column.
        glColor3ubv(GREEN.as_ptr());
        glBegin(7);
        glVertex4d(-2., -2., 0., 2.);
        glVertex4iv([1, -2, 0, 2].as_ptr());
        glVertex4s(1, 2, 0, 2);
        glVertex4fv([-2., 2., 0., 2.].as_ptr());
        glEnd();
        let mut edge = [[0u8; 4]; 2];
        glReadPixels(47, 32, 2, 1, RGBA, BYTE, edge.as_mut_ptr().cast());
        check(
            "homogeneous_w",
            edge[0][..3] == GREEN && edge[1][..3] == RED,
        );

        let list = glGenLists(1);
        let mut corner = [0., 1.];
        let mut color = [255u8, 0, 0];
        glNewList(list, 0x1300);
        glColor3ubv(color.as_ptr());
        glRectdv([-1., -1.].as_ptr(), corner.as_ptr());
        glEndList();
        corner[0] = 1.;
        color[0] = 0;
        glColor3ubv(GREEN.as_ptr());
        glRectdv([0., -1.].as_ptr(), corner.as_ptr());
        glColor3ubv(color.as_ptr());
        glCallList(list);
        check(
            "rect_list",
            list != 0 && strips(RED, GREEN) && current(0xb00) == [1., 0., 0., 1.],
        );
        glDeleteLists(list, 1);
        glBegin(4);
        glRecti(-1, -1, 1, 1);
        glEnd();
        check(
            "rect_inside",
            glGetError() == 0x502 && glGetError() == 0 && strips(RED, GREEN),
        );

        // Vertex byte offset, record bytes, vertex size and preceding
        // fields. Validate every SDK interleaved layout with zero stride.
        let data = [0f32; 16];
        let ptr = data.as_ptr().cast::<u8>();
        glClientActiveTexture(T1);
        for (i, (v, bytes, n, tex, col, normal)) in [
            (0, 8, 2, 0, 0, false),
            (0, 12, 3, 0, 0, false),
            (4, 12, 2, 0, 4, false),
            (4, 16, 3, 0, 4, false),
            (12, 24, 3, 0, 3, false),
            (12, 24, 3, 0, 0, true),
            (28, 40, 3, 0, 4, true),
            (8, 20, 3, 2, 0, false),
            (16, 32, 4, 4, 0, false),
            (12, 24, 3, 2, 4, false),
            (20, 32, 3, 2, 3, false),
            (20, 32, 3, 2, 0, true),
            (36, 48, 3, 2, 4, true),
            (44, 60, 4, 4, 4, true),
        ]
        .into_iter()
        .enumerate()
        {
            glInterleavedArrays(0x2a20 + i as u32, 0, ptr);
            let mut ok = glIsEnabled(0x8074) != 0
                && get(0x807a) == n
                && get(0x807b) == FLOAT as i32
                && get(0x807c) == bytes
                && pointer(0x808e) == ptr as usize + v
                && (glIsEnabled(ARRAY) != 0) == (tex != 0)
                && (glIsEnabled(0x8076) != 0) == (col != 0)
                && (glIsEnabled(0x8075) != 0) == normal;
            if tex != 0 {
                ok &= get(0x8088) == tex
                    && get(0x8089) == FLOAT as i32
                    && get(0x808a) == bytes
                    && pointer(0x8092) == ptr as usize;
            }
            if col != 0 {
                ok &= get(0x8081) == col
                    && get(0x8082)
                        == if matches!(i, 2 | 3 | 9) {
                            BYTE as i32
                        } else {
                            FLOAT as i32
                        }
                    && get(0x8083) == bytes
                    && pointer(0x8090) == ptr as usize + 4 * tex as usize;
            }
            if normal {
                ok &= get(0x807e) == FLOAT as i32
                    && get(0x807f) == bytes
                    && pointer(0x808f) == ptr as usize + v - 12;
            }
            check(
                [
                    "v2f",
                    "v3f",
                    "c4ub_v2f",
                    "c4ub_v3f",
                    "c3f_v3f",
                    "n3f_v3f",
                    "c4f_n3f_v3f",
                    "t2f_v3f",
                    "t4f_v4f",
                    "t2f_c4ub_v3f",
                    "t2f_c3f_v3f",
                    "t2f_n3f_v3f",
                    "t2f_c4f_n3f_v3f",
                    "t4f_c4f_n3f_v4f",
                ][i],
                ok && glGetError() == 0,
            );
        }
        glInterleavedArrays(0x2a2e, 0, null());
        check(
            "interleaved_format",
            glGetError() == 0x500 && pointer(0x808e) == ptr as usize + 44,
        );
        glInterleavedArrays(0x2a20, -1, null());
        check(
            "interleaved_stride",
            glGetError() == 0x501 && get(0x807c) == 60 && glIsEnabled(ARRAY) != 0,
        );
        glClientActiveTexture(T0);
        check(
            "interleaved_unit",
            glIsEnabled(ARRAY) == 0 && pointer(0x8092) == 0,
        );
        glClientActiveTexture(T1);

        // A four-byte prefix and four bytes of padding after each vertex.
        let mut words = [0u32; 57];
        for i in 0..8 {
            let v = &mut words[1 + 7 * i..][..7];
            v[2] = if i < 4 { 0xff00ff00 } else { 0xff0000ff };
            v[3] = ([-1f32, 0., 0., -1., 0., 1., 1., 0.][i]).to_bits();
            v[4] = (if i % 4 < 2 { -1f32 } else { 1f32 }).to_bits();
        }
        glInterleavedArrays(0x2a29, 28, words.as_ptr().add(1).cast());
        glDrawArrays(7, 0, 8);
        check("interleaved_client", strips(GREEN, RED));
        for w in words[1..].chunks_exact_mut(7) {
            w[2] ^= 0xffff;
        }
        let mut buffer = 0;
        glGenBuffers(1, &mut buffer);
        glBindBuffer(0x8892, buffer);
        glBufferData(
            0x8892,
            core::mem::size_of_val(&words) as isize,
            words.as_ptr().cast(),
            0x88e4,
        );
        glInterleavedArrays(0x2a29, 28, 4 as *const u8);
        glBindBuffer(0x8892, 0);
        check(
            "interleaved_object",
            buffer != 0
                && [0x8896, 0x8898, 0x889a]
                    .iter()
                    .all(|&q| get(q) == buffer as i32)
                && get(0x8897) == 0
                && pointer(0x808e) == 16
                && pointer(0x8090) == 12
                && pointer(0x8092) == 4,
        );
        glBegin(7);
        for i in 0..8 {
            glArrayElement(i);
        }
        glEnd();
        check("immediate_colors", strips(RED, GREEN));
        glDeleteBuffers(1, &buffer);
        check(
            "interleaved_delete",
            [0x8896, 0x8898, 0x889a].iter().all(|&q| get(q) == 0),
        );
        check("immediate_errors", glGetError() == 0);
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "front",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 48) == 0xff00,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
