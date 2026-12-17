//! AMD64 WGL black-box test. Build and run the identical PE on both systems.
#![no_std]
#![no_main]
mod gl_blocks;
mod gl_feedback;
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
unsafe fn pixel(x: i32, y: i32) -> [u8; 4] {
    let mut p = [0u8; 4];
    unsafe { glReadPixels(x, y, 1, 1, RGBA, BYTE, p.as_mut_ptr()) };
    p
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        let mut line = [0; 48];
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
            0x86000000,
            0,
            0,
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
        gl_feedback::verify(&mut check);
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glGetShaderiv, (u32, u32, *mut i32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glBindAttribLocation, (u32, u32, *const u8));
        proc!(glLinkProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glUseProgram, (u32));
        proc!(glGenVertexArrays, (i32, *mut u32));
        proc!(glBindVertexArray, (u32));
        proc!(glIsVertexArray,(u32)->u8);
        proc!(glDeleteVertexArrays, (i32, *const u32));
        proc!(glGetVertexAttribiv, (u32, u32, *mut i32));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glDeleteProgram, (u32));
        proc!(glDeleteShader, (u32));
        let vs = glCreateShader(0x8b31);
        let fs = glCreateShader(0x8b30);
        let program = glCreateProgram();
        let compile = |id, src: &core::ffi::CStr| {
            glShaderSource(id, 1, &src.as_ptr().cast(), null());
            glCompileShader(id);
            let mut ok = 0;
            glGetShaderiv(id, 0x8b81, &mut ok);
            ok != 0
        };

        proc!(glBufferSubData, (u32, isize, isize, *const u8));
        proc!(glMapBuffer,(u32,u32)->*mut u8);
        proc!(glUnmapBuffer,(u32)->u8);
        proc!(glDrawArraysInstanced, (u32, i32, i32, i32));
        proc!(glDrawArraysInstancedARB, (u32, i32, i32, i32));
        proc!(glDrawElementsInstanced, (u32, i32, u32, *const u8, i32));
        proc!(glDrawElementsInstancedARB, (u32, i32, u32, *const u8, i32));
        proc!(glMultiDrawArrays, (u32, *const i32, *const i32, i32));
        proc!(
            glMultiDrawElements,
            (u32, *const i32, u32, *const *const u8, i32)
        );
        proc!(glDrawRangeElements, (u32, u32, u32, i32, u32, *const u8));
        proc!(glPrimitiveRestartIndex, (u32));
        proc!(glVertexAttribDivisor, (u32, u32));
        proc!(glVertexAttribDivisorARB, (u32, u32));
        check(
            "vertex",
            compile(
                vs,
                c"#version 140\n
            in vec2 corner;
            in float row;
            in vec3 tint;
            out vec3 paint;
            void main() {
                float x = float(gl_InstanceID) * 0.5 - 0.75;
                gl_Position = vec4(corner + vec2(x,row),0.0,1.0);
                paint = tint;
                if (gl_VertexID == 0) paint = vec3(0.0);
            }",
            ),
        );
        check(
            "fragment",
            compile(
                fs,
                c"#version 140\n
            in vec3 paint;
            out vec4 result;
            void main() { result = vec4(paint,1.0); }",
            ),
        );
        glAttachShader(program, vs);
        glAttachShader(program, fs);
        glBindAttribLocation(program, 0, c"corner".as_ptr().cast());
        glBindAttribLocation(program, 1, c"row".as_ptr().cast());
        glBindAttribLocation(program, 2, c"tint".as_ptr().cast());
        glLinkProgram(program);
        let mut value = 0;
        glGetProgramiv(program, 0x8b82, &mut value);
        check("linked", value == 1);
        glDeleteShader(vs);
        glDeleteShader(fs);
        glUseProgram(program);

        const VBO: u32 = 0x8892;
        const EBO: u32 = 0x8893;
        const DIVISOR: u32 = 0x88fe;
        let mut vao = 0;
        glGenVertexArrays(1, &mut vao);
        glBindVertexArray(vao);
        let mut names = [0; 2];
        glGenBuffers(2, names.as_mut_ptr());
        let positions = [
            0f32, 0., -0.125, -0.125, 0.125, -0.125, 0.125, 0.125, -0.125, -0.125, 0.125, 0.125,
            -0.125, 0.125, -0.5, 0.5, 1., 0., 0., 0., 1., 0., 0., 0., 1., 1., 1., 0.,
        ];
        glBindBuffer(VBO, names[0]);
        glBufferData(
            VBO,
            size_of_val(&positions) as isize,
            positions.as_ptr().cast(),
            0x88e4,
        );
        let indices = [0u16, 1, 2, 3, 1, 3, 6];
        glBindBuffer(EBO, names[1]);
        glBufferData(
            EBO,
            size_of_val(&indices) as isize,
            indices.as_ptr().cast(),
            0x88e4,
        );
        glGetVertexAttribiv(1, DIVISOR, &mut value);
        check("initial", value == 0);
        glVertexAttribDivisor(1, 2);
        glVertexAttribDivisorARB(2, 1);
        for (index, n, offset) in [(0, 2, 0usize), (1, 1, 56), (2, 3, 64)] {
            glVertexAttribPointer(index, n, 0x1406, 0, 0, offset as *const u8);
            glEnableVertexAttribArray(index);
        }
        glBindVertexArray(0);
        glGetVertexAttribiv(1, DIVISOR, &mut value);
        check("separate", value == 0);
        glBindVertexArray(vao);
        glGetVertexAttribiv(1, DIVISOR, &mut value);
        check(
            "restore",
            value == 2 && glIsVertexArray(vao) != 0 && glGetError() == 0,
        );
        glVertexAttribDivisor(u32::MAX, 1);
        check("bad_slot", glGetError() == 0x501);
        glClearColor(0., 0., 0., 1.);
        glClear(0x4000);
        let offset = 2usize as *const u8;
        glDrawArraysInstanced(4, 1, 6, -1);
        check("bad_count", glGetError() == 0x501);
        glDrawElementsInstanced(4, 6, 0x1403, offset, -1);
        check("bad_indexed_count", glGetError() == 0x501);
        glDrawElementsInstanced(4, 6, 0x1406, offset, 1);
        check("bad_type", glGetError() == 0x500);
        check("mapped", !glMapBuffer(VBO, 0x88b8).is_null());
        glDrawArraysInstanced(4, 1, 6, 1);
        check("mapped_draw", glGetError() == 0x502);
        check("unmapped", glUnmapBuffer(VBO) == 1);
        glDrawArraysInstanced(4, 1, 6, 0);
        glDrawElementsInstanced(4, 6, 0x1403, offset, 0);
        check("zero", glGetError() == 0 && pixel(8, 16)[..3] == [0; 3]);
        let cells = |count: usize| {
            let rgb = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
            for i in 0..4 {
                let x = 8 + i as i32 * 16;
                let y = if i < 2 { 16 } else { 48 };
                if pixel(x, y)[..3] != (if i < count { rgb[i] } else { [0; 3] })
                    || pixel(x, 64 - y)[..3] != [0; 3]
                    || pixel(x - 6, y)[..3] != [0; 3]
                {
                    return false;
                }
            }
            glGetError() == 0
        };
        glDrawArraysInstanced(4, 1, 6, 4);
        check("arrays", cells(4));
        glClear(0x4000);
        glDrawElementsInstanced(4, 6, 0x1403, offset, 4);
        check("indexed", cells(4));
        glClear(0x4000);
        glDrawArraysInstancedARB(4, 1, 6, 3);
        check("arrays_arb", cells(3));
        glClear(0x4000);
        glDrawElementsInstancedARB(4, 6, 0x1403, offset, 2);
        check("indexed_arb", cells(2));
        glClear(0x4000);
        glDrawArrays(4, 1, 6);
        check("ordinary", cells(1));
        let counts = [3, 0, 3];
        let first = [1, 0, 4];
        let offsets = [offset, null(), 8usize as *const u8];
        let both =
            || cells(1) && pixel(5, 18)[..3] == [255, 0, 0] && pixel(10, 13)[..3] == [255, 0, 0];
        glClear(0x4000);
        glMultiDrawArrays(4, first.as_ptr(), counts.as_ptr(), 3);
        check("multi_arrays", both());
        glClear(0x4000);
        glMultiDrawElements(4, counts.as_ptr(), 0x1403, offsets.as_ptr(), 3);
        check("multi_elements", both());
        glClear(0x4000);
        glDrawRangeElements(4, 1, 6, 3, 0x1403, offsets[2]);
        check(
            "range_half",
            glGetError() == 0 && pixel(5, 18)[..3] == [255, 0, 0] && pixel(10, 13)[..3] == [0; 3],
        );
        glDrawRangeElements(4, 1, 3, 3, 0x1403, offsets[0]);
        check("range_both", both());
        glDrawRangeElements(4, 3, 1, 3, 0x1403, offset);
        check("range_reverse", glGetError() == 0x501);
        glMultiDrawArrays(4, first.as_ptr(), counts.as_ptr(), -1);
        check("multi_negative", glGetError() == 0x501);
        glMultiDrawElements(4, counts.as_ptr(), 0x1406, offsets.as_ptr(), 3);
        check("multi_type", glGetError() == 0x500);
        glClear(0x4000);
        glMultiDrawElements(4, counts.as_ptr(), 0x1403, offsets.as_ptr(), 0);
        glMultiDrawArrays(4, first.as_ptr(), counts.as_ptr(), 0);
        check("multi_zero", cells(0));
        const RESTART: u32 = 0x8f9d;
        const INDEX: u32 = 0x8f9e;
        glGetIntegerv(INDEX, &mut value);
        check(
            "restart_default",
            glIsEnabled(RESTART) == 0 && value == 0 && glGetError() == 0,
        );
        glEnable(RESTART);
        glPrimitiveRestartIndex(511);
        glBindVertexArray(0);
        glGetIntegerv(INDEX, &mut value);
        check(
            "restart_context",
            glIsEnabled(RESTART) != 0 && value == 511 && glGetError() == 0,
        );
        glBindVertexArray(vao);
        glIsEnabled(INDEX);
        check("restart_enum", glGetError() == 0x500);
        // Incomplete triangles on both sides of the break must not join.
        let split = [1u16, 2, 511, 3, 511, 511];
        glBufferData(
            EBO,
            size_of_val(&split) as isize,
            split.as_ptr().cast(),
            0x88e4,
        );
        glClear(0x4000);
        glDrawElementsInstanced(4, 6, 0x1403, null(), 4);
        check("restart_incomplete", cells(0));
        for (kind, marker, width, label) in [
            (0x1401, 255u32, 1, "restart_byte"),
            (0x1403, 511, 2, "restart_short"),
            (0x1405, 65537, 4, "restart_int"),
        ] {
            let mut list = [0u8; 48];
            let elements = [marker, 1, 2, 3, marker, marker, 1, 3, 6, marker];
            for (dst, index) in list.chunks_exact_mut(width).zip(elements) {
                for (i, b) in dst.iter_mut().enumerate() {
                    *b = (index >> (8 * i)) as u8;
                }
            }
            glPrimitiveRestartIndex(marker);
            glBufferData(
                EBO,
                (width * elements.len()) as isize,
                list.as_ptr(),
                0x88e4,
            );
            glClear(0x4000);
            glDrawElementsInstanced(5, 10, kind, null(), 4);
            check(
                label,
                cells(4) && pixel(5, 18)[..3] == [255, 0, 0] && pixel(10, 13)[..3] == [255, 0, 0],
            );
        }
        glPrimitiveRestartIndex(2);
        glClear(0x4000);
        glDrawArraysInstanced(4, 1, 6, 4);
        // This Windows compatibility context compares first+n to the
        // marker on non-indexed draws, including the instanced variant.
        check(
            "restart_arrays",
            cells(0) && pixel(5, 18)[..3] == [0; 3] && pixel(10, 13)[..3] == [0; 3],
        );
        glPrimitiveRestartIndex(1);
        glClear(0x4000);
        glDrawArrays(4, 1, 6);
        check(
            "restart_first",
            pixel(5, 18)[..3] == [0; 3] && pixel(10, 13)[..3] == [255, 0, 0],
        );
        glDisable(RESTART);
        glGetIntegerv(INDEX, &mut value);
        check(
            "restart_disable",
            glIsEnabled(RESTART) == 0 && value == 1 && glGetError() == 0,
        );
        // Exercise both render sizes. No pixel center lies on an edge.
        for (name, right, bottom) in [("tile", 253, 254), ("canvas", 509, 318)] {
            let mut tile = [0f32; 6];
            for (pair, (x, y)) in
                tile.chunks_exact_mut(2)
                    .zip([(1., 8.), (right as f32, 9.), (9., bottom as f32)])
            {
                pair[0] = x / 256. - 0.25;
                pair[1] = 1.5 - y / 256.;
            }
            glBufferSubData(VBO, 8, size_of_val(&tile) as isize, tile.as_ptr().cast());
            glClear(0x4000);
            glDrawArraysInstanced(4, 1, 3, 1);
            let mut exact = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, 63 - y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for x in 0..64 {
                    let (u, v) = (8 * x + 4, 8 * y + 4);
                    let covered = (right - 1) * (v - 8) > u - 1
                        && (9 - right) * (v - 9) > (bottom - 9) * (u - right)
                        && -8 * (v - bottom) > (8 - bottom) * (u - 9);
                    let at = x as usize * 4;
                    exact &= row[at..at + 3] == [if covered { 255 } else { 0 }, 0, 0];
                }
            }
            check(name, exact && glGetError() == 0);
        }
        glDeleteBuffers(2, names.as_ptr());
        glDeleteVertexArrays(1, &vao);
        glUseProgram(0);
        glDeleteProgram(program);
        check("cleanup", glIsVertexArray(vao) == 0 && glGetError() == 0);
        // Classic GL texture environment. Repeat twice across the
        // window, start at a negative coordinate and flip vertically.
        const TEX: u32 = 0xde1;
        let mut texture = 0;
        glGenTextures(1, &mut texture);
        glBindTexture(TEX, texture);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexParameteri(TEX, 0x2800, 0x2600);
        let image = [
            0, 0, 40, 255, 192, 0, 40, 255, 0, 128, 40, 255, 192, 128, 40, 255,
        ];
        glTexImage2D(TEX, 0, 0x8058, 2, 2, 0, RGBA, BYTE, image.as_ptr());
        glEnable(TEX);
        for (label, env, mul, linear) in [
            ("fixed_modulate", 0x2100, [96, 32], false),
            ("fixed_replace", 0x1e01, [192, 128], false),
            ("fixed_bilinear", 0x1e01, [192, 128], true),
        ] {
            if linear {
                glTexParameteri(TEX, 0x2801, 0x2601);
                glTexParameteri(TEX, 0x2800, 0x2601);
            }
            glTexEnvi(0x2300, 0x2200, env);
            glColor4f(0.5, 0.25, 1., 1.);
            glBegin(6);
            for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                glTexCoord2f(2. * u - 0.5, 1. - v);
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
            let mut exact = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let red = if (x / 16) % 2 == 0 { mul[0] } else { 0 };
                    let green = if y < 32 { mul[1] } else { 0 };
                    if linear {
                        let repeat = |i: i32| {
                            let n = i.rem_euclid(128);
                            n.min(128 - n) as u8
                        };
                        exact &=
                            p[..3] == [3 * repeat(4 * x as i32 - 94), 2 * repeat(95 - 2 * y), 40];
                    } else {
                        exact &= p[..3] == [red, green, 40];
                    }
                }
            }
            check(label, exact && glGetError() == 0);
        }
        // Blend nearest texels over blue. Reject the first two
        // columns in a separate pass using the fixed alpha test.
        let alpha = [255, 0, 0, 0, 255, 0, 0, 64, 255, 0, 0, 128, 255, 0, 0, 192];
        glTexImage2D(TEX, 0, 0x8058, 4, 1, 0, RGBA, BYTE, alpha.as_ptr());
        for key in [0x2802, 0x2803] {
            glTexParameteri(TEX, key, 0x812f);
        }
        glClearColor(0., 0., 1., 1.);
        glBlendFunc(0x302, 0x303);
        glAlphaFunc(0x204, 0.4);
        for (label, filter, mode) in [
            ("fixed_alpha_linear", 0x2601, 0),
            ("fixed_alpha_blend", 0x2600, 0xbe2),
            ("fixed_alpha_test", 0x2600, 0xbc0),
            ("fixed_projected", 0x2600, 0xbe2),
            ("fixed_tilt_linear", 0x2601, 0),
        ] {
            let filtered = label == "fixed_tilt_linear";
            if filtered {
                let ramp = [0, 0, 40, 0, 36, 0, 40, 64, 72, 0, 40, 128, 108, 0, 40, 192];
                glTexImage2D(TEX, 0, 0x8058, 4, 1, 0, RGBA, BYTE, ramp.as_ptr());
            }
            let projected = label == "fixed_projected" || filtered;
            if projected {
                glMatrixMode(0x1701);
                // Homogeneous W = 1 + Z, Zclip = 0.
                glLoadMatrixf(
                    [
                        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 1., 0., 0., 0., 1.,
                    ]
                    .as_ptr(),
                );
            }
            for key in [0x2801, 0x2800] {
                glTexParameteri(TEX, key, filter);
            }
            if mode != 0 {
                glEnable(mode);
            }
            glClear(0x4000);
            glBegin(6);
            for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                glTexCoord2f(u, v);
                if projected {
                    glVertex3f((2. * u - 1.) * (1. + u), (2. * v - 1.) * (1. + u), u);
                } else {
                    glVertex2f(2. * u - 1., 2. * v - 1.);
                }
            }
            glEnd();
            if projected {
                glLoadIdentity();
                glMatrixMode(0x1700);
            }
            if mode != 0 {
                glDisable(mode);
            }
            let mut ok = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                for (x, p) in row.chunks_exact(4).enumerate() {
                    let red = match mode {
                        0 if filtered => {
                            let x = x as i32;
                            let d = 255 - 2 * x;
                            ((36 * (8 * (2 * x + 1) - d) + d) / (2 * d)).clamp(0, 108) as u8
                        }
                        0xbe2 if projected => (4 * (2 * x + 1) / (255 - 2 * x) * 64) as u8,
                        0xbe2 => (x / 16 * 64) as u8,
                        0xbc0 if x < 32 => 0,
                        _ => 255,
                    };
                    ok &= p[..3] == [red, 0, if filtered { 40 } else { 255 - red }];
                }
            }
            check(label, ok && glGetError() == 0);
        }
        // Minify 4:1 with reversed V. A quarter-texel shift at level two
        // distinguishes linear filtering from choosing the nearest tap.
        glColor4f(1., 1., 1., 1.);
        glTexEnvi(0x2300, 0x2200, 0x1e01);
        let mut chain = [0u8; 1024];
        for level in 0..=8 {
            for (i, texel) in chain.chunks_exact_mut(4).enumerate() {
                texel.copy_from_slice(&[(4 * i) as u8, 24 * level as u8, 80, 255]);
            }
            glTexImage2D(
                TEX,
                level,
                0x8058,
                1,
                256 >> level,
                0,
                RGBA,
                BYTE,
                chain.as_ptr(),
            );
        }
        for (label, filter) in [("fixed_mip_point", 0x2700), ("fixed_mip_linear", 0x2701)] {
            glTexParameteri(TEX, 0x2801, filter);
            glClear(0x4000);
            glBegin(6);
            for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                glTexCoord2f(u, 1. - v + 1. / 256.);
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
            let mut ok = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                let red = 4 * (63 - y) as u8 + u8::from(y != 0 && filter == 0x2701);
                ok &= row.chunks_exact(4).all(|p| p[..3] == [red, 48, 80]);
            }
            check(label, ok && glGetError() == 0);
        }
        proc!(glGenerateMipmapEXT, (u32));
        glGenerateMipmapEXT(0);
        check("mip_bad_target", glGetError() == 0x500);
        for (label, blue) in [("fixed_generate", 37), ("fixed_regenerate", 93)] {
            for (i, p) in chain.chunks_exact_mut(4).take(128).enumerate() {
                p.copy_from_slice(&[(2 * i) as u8, 24, blue, 255]);
            }
            glTexImage2D(TEX, 0, 0x8058, 1, 128, 0, RGBA, BYTE, chain.as_ptr());
            glGenerateMipmapEXT(TEX);
            glTexParameteri(TEX, 0x2801, 0x2700);
            glClear(0x4000);
            glBegin(6);
            for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                glTexCoord2f(u, v);
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
            let mut ok = true;
            for y in 0..64 {
                let mut row = [0u8; 256];
                glReadPixels(0, y, 64, 1, RGBA, BYTE, row.as_mut_ptr());
                ok &= row
                    .chunks_exact(4)
                    .all(|p| p[..3] == [(4 * y + 1) as u8, 24, blue]);
            }
            check(label, ok && glGetError() == 0);
        }
        gl_blocks::verify(&mut check);
        glDisable(TEX);
        glDeleteTextures(1, &texture);
        check("present", SwapBuffers(dc) != 0 && glGetError() == 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
