//! Rectangular matrices in GLSL 1.20. Build and run the identical PE on both systems.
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
unsafe fn pixel(x: i32, y: i32) -> [u8; 4] {
    let mut p = [0u8; 4];
    unsafe { glReadPixels(x, y, 1, 1, RGBA, BYTE, p.as_mut_ptr()) };
    p
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let failures = probe(true) + probe(false);
    unsafe { ExitProcess(failures) }
}

fn probe(affine: bool) -> u32 {
    let mut failures = 0;
    let mut check = |label: &str, ok: bool| {
        let mut line = [0; 48];
        let prefix: &[u8] = if affine { b"affine_" } else { b"" };
        let n = prefix.len() + label.len();
        line[..prefix.len()].copy_from_slice(prefix);
        line[prefix.len()..n].copy_from_slice(label.as_bytes());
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
            if affine { 0x96000000 } else { 0x86000000 },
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
        proc!(glGetUniformLocation,(u32,*const u8)->i32);
        proc!(glGetAttribLocation,(u32,*const u8)->i32);
        proc!(
            glGetActiveUniform,
            (u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut u8)
        );
        proc!(glUniformMatrix2x3fv, (i32, i32, u8, *const f32));
        proc!(glUniformMatrix2x4fv, (i32, i32, u8, *const f32));
        proc!(glUniformMatrix3x2fv, (i32, i32, u8, *const f32));
        proc!(glUniformMatrix3x4fv, (i32, i32, u8, *const f32));
        proc!(glUniformMatrix4x2fv, (i32, i32, u8, *const f32));
        proc!(glUniformMatrix4x3fv, (i32, i32, u8, *const f32));
        proc!(glGetUniformfv, (u32, i32, *mut f32));
        proc!(glGetnUniformfv, (u32, i32, i32, *mut f32));
        proc!(glVertexAttrib3f, (u32, f32, f32, f32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDisableVertexAttribArray, (u32));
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
        if affine {
            // A plain color fragment shader is eligible for retained drawing.
            // Keep this window independent of the derivative shader below.
            proc!(glUniform4f, (i32, f32, f32, f32, f32));
            check(
                "vertex",
                compile(
                    vs,
                    c"#version 120
                attribute vec2 pos; uniform mat3x2 transform;
                uniform vec4 color; varying vec4 paint;
                void main(){
                    gl_Position=vec4(transform*vec3(pos,1.),0.,1.);
                    paint=color;
                }",
                ),
            );
            check(
                "fragment",
                compile(
                    fs,
                    c"#version 120
                varying vec4 paint;
                void main(){gl_FragColor=paint;}",
                ),
            );
            glAttachShader(program, vs);
            glAttachShader(program, fs);
            glDeleteShader(vs);
            glDeleteShader(fs);
            glBindAttribLocation(program, 0, c"pos".as_ptr().cast());
            glLinkProgram(program);
            let mut linked = 0;
            glGetProgramiv(program, 0x8b82, &mut linked);
            check("linked", linked == 1);
            if linked != 1 {
                ExitProcess(252)
            }
            glUseProgram(program);
            let loc = glGetUniformLocation(program, c"transform".as_ptr().cast());
            let color = glGetUniformLocation(program, c"color".as_ptr().cast());
            check("uniforms", loc >= 0 && color >= 0);
            let corners = [-1f32, -1., 1., -1., -1., 1., -1., 1., 1., -1., 1., 1.];
            glVertexAttribPointer(0, 2, 0x1406, 0, 0, corners.as_ptr().cast());
            glEnableVertexAttribArray(0);
            glClearColor(0., 0., 1., 1.);
            glClear(0x4000);
            glUniformMatrix3x2fv(loc, 1, 0, [0.5, 0., 0., 1., -0.5, 0.].as_ptr());
            glUniform4f(color, 1., 0., 0., 1.);
            glDrawArrays(4, 0, 6);
            glUniformMatrix3x2fv(loc, 1, 1, [0.5, 0., 0.5, 0., 1., 0.].as_ptr());
            glUniform4f(color, 0., 1., 0., 1.);
            glDrawArrays(4, 0, 6);
            check("draw", glGetError() == 0);
            // The probe runs once on one thread. Keep the readback
            // outside the small stack frame of this CRT-free executable.
            static mut FRAME: [u8; 64 * 64 * 4] = [0; 64 * 64 * 4];
            let frame = &mut *(&raw mut FRAME);
            glReadPixels(0, 0, 64, 64, RGBA, BYTE, frame.as_mut_ptr());
            check(
                "pixels",
                frame.chunks_exact(4).enumerate().all(|(i, p)| {
                    p[..3]
                        == if i % 64 < 32 {
                            [255, 0, 0]
                        } else {
                            [0, 255, 0]
                        }
                }) && glGetError() == 0,
            );
            glDisableVertexAttribArray(0);
            glUseProgram(0);
            glDeleteProgram(program);
            check("present", SwapBuffers(dc) != 0);
            Sleep(500);
            check(
                "front",
                GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff00,
            );
        } else {
            check(
            "mismatch",
            !compile(
                fs,
                c"#version 120\nuniform mat2x3 a; void main(){gl_FragColor=vec4(a*vec3(1.),1.);}",
            ),
        );
            check(
                "vertex",
                compile(
                    vs,
                    c"#version 120
            attribute vec2 pos; attribute mat2x3 basis;
            varying vec2 uv;
            void main(){uv=pos;gl_Position=vec4(basis*pos,1.);}",
                ),
            );
            check(
                "fragment",
                compile(
                    fs,
                    c"#version 120
            varying vec2 uv;
            uniform mat2x3 m[2]; uniform mat3x2 b;
            uniform mat2x4 u; uniform mat4x2 v;
            uniform mat3x4 w; uniform mat4x3 z;
            void main(){
                mat2x2 small=b*m[0];
                mat3x3 big=m[0]*b;
                mat4x4 wide=u*v;
                mat4x4 tall=w*z;
                vec3 p=m[0]*vec2(2.,1.);
                vec2 q=vec3(1.,2.,3.)*m[1];
                mat2x3 t=transpose(b);
                mat2x3 a=outerProduct(vec3(1.,2.,3.),vec2(4.,5.));
                mat2x3 h=matrixCompMult(a,m[0]);
                mat4x3 extended=mat4x3(b);
                extended[3]=p;
                gl_FragColor=vec4(
                    float(small[1].y==64. && big[2].z==51. && p.y==9. && extended[3].z==12.),
                    float(wide[3].w==92. && tall[3].w==272. && extended[2].z==1.),
                    float(q.x==22. && q.y==28. && t[1].z==6. && h[1].z==90.),1.);
                float dx=dFdx(m[0]*uv).z*32.;
                float dy=dFdy(uv*transpose(m[0])).y*32.;
                if(uv.x < -0.25)
                    gl_FragColor=vec4(float(abs(dx-3.)<0.001),float(abs(dy-5.)<0.001),0.,1.);
            }",
                ),
            );
            glAttachShader(program, vs);
            glAttachShader(program, fs);
            glDeleteShader(vs);
            glDeleteShader(fs);
            glBindAttribLocation(program, 0, c"pos".as_ptr().cast());
            glBindAttribLocation(program, 12, c"basis".as_ptr().cast());
            glLinkProgram(program);
            let mut linked = 0;
            glGetProgramiv(program, 0x8b82, &mut linked);
            check("linked", linked == 1);
            if linked != 1 {
                ExitProcess(252)
            }
            glUseProgram(program);
            check(
                "matrix_attribute",
                glGetAttribLocation(program, c"basis".as_ptr().cast()) == 12,
            );
            let uniform =
                |name: &core::ffi::CStr| glGetUniformLocation(program, name.as_ptr().cast());
            let m = uniform(c"m");
            let m1 = uniform(c"m[1]");
            let b = uniform(c"b");
            let u = uniform(c"u");
            let v = uniform(c"v");
            let w_loc = uniform(c"w");
            let z = uniform(c"z");
            check(
                "locations",
                [m, m1, b, u, v, w_loc, z].iter().all(|&l| l >= 0)
                    && m != m1
                    && uniform(c"m[0]") == m
                    && uniform(c"m[2]") == -1,
            );
            let mut count = 0;
            glGetProgramiv(program, 0x8b86, &mut count);
            let mut shapes = 0;
            for i in 0..count {
                let mut name = [0u8; 32];
                let (mut length, mut size, mut ty) = (0, 0, 0);
                glGetActiveUniform(
                    program,
                    i as u32,
                    32,
                    &mut length,
                    &mut size,
                    &mut ty,
                    name.as_mut_ptr(),
                );
                if (0x8b65..=0x8b6a).contains(&ty) && size == if ty == 0x8b65 { 2 } else { 1 } {
                    shapes |= 1 << (ty - 0x8b65);
                }
            }
            check(
                "active_types",
                count == 6 && shapes == 63 && glGetError() == 0,
            );
            let values = [1f32, 2., 3., 4., 5., 6., 7., 8., 9., 10., 11., 12.];
            let ptr = values.as_ptr();
            let mut out = [-1f32; 16];
            glGetUniformfv(program, m1, out.as_mut_ptr());
            check(
                "initial",
                out[..6] == [0.; 6] && out[6] == -1. && glGetError() == 0,
            );
            glUniformMatrix2x3fv(m, 2, 0, ptr);
            glGetUniformfv(program, m1, out.as_mut_ptr());
            check(
                "array_upload",
                out[..6] == values[6..] && out[6] == -1. && glGetError() == 0,
            );
            glUniformMatrix2x3fv(m1, 1, 1, ptr);
            glUniformMatrix3x2fv(b, 1, 0, ptr);
            glUniformMatrix2x4fv(u, 1, 0, ptr);
            glUniformMatrix4x2fv(v, 1, 0, ptr);
            glUniformMatrix3x4fv(w_loc, 1, 0, ptr);
            glUniformMatrix4x3fv(z, 1, 0, ptr);
            check("all_shapes", glGetError() == 0);
            glUniformMatrix3x2fv(m, 1, 0, ptr);
            check("wrong_shape", glGetError() == 0x502);
            glUniformMatrix2x4fv(u, -1, 0, ptr);
            check("negative_count", glGetError() == 0x501);
            glUniformMatrix3x2fv(b, 2, 0, ptr);
            check("not_array", glGetError() == 0x502);
            glUniformMatrix2x3fv(-1, 1, 0, ptr);
            check("unused", glGetError() == 0);
            glUseProgram(0);
            for (loc, n, label) in [
                (m, 6, "m23"),
                (b, 6, "m32"),
                (u, 8, "m24"),
                (v, 8, "m42"),
                (w_loc, 12, "m34"),
                (z, 12, "m43"),
            ] {
                out.fill(-1.);
                glGetUniformfv(program, loc, out.as_mut_ptr());
                check(
                    label,
                    out[..n] == values[..n]
                        && out[n..].iter().all(|x| *x == -1.)
                        && glGetError() == 0,
                );
            }
            out.fill(-1.);
            glGetnUniformfv(program, m1, 24, out.as_mut_ptr());
            check(
                "transposed",
                out[..6] == [1., 3., 5., 2., 4., 6.] && out[6] == -1. && glGetError() == 0,
            );
            out.fill(-1.);
            glGetnUniformfv(program, m1, 23, out.as_mut_ptr());
            check("short", glGetError() == 0x502 && out == [-1.; 16]);
            glGetUniformfv(program, -1, out.as_mut_ptr());
            check(
                "invalid_location",
                glGetError() == 0x502 && out == [-1.; 16],
            );
            glUseProgram(program);
            let positions = [-1f32, -1., 1., -1., 0., 1.];
            glVertexAttribPointer(0, 2, 0x1406, 0, 0, positions.as_ptr().cast());
            glEnableVertexAttribArray(0);
            glVertexAttrib3f(12, 1., 0., 0.);
            glVertexAttrib3f(13, 0., 1., 0.);
            glClearColor(0., 0., 1., 1.);
            glClear(0x4000);
            glDrawArrays(4, 0, 3);
            check("draw", glGetError() == 0);
            check("inside", pixel(32, 32)[..3] == [255, 255, 255]);
            check("matrix_derivatives", pixel(20, 18)[..3] == [255, 255, 0]);
            check("outside", pixel(3, 60)[..3] == [0, 0, 255]);
            glUniformMatrix2x3fv(m1, 1, 0, ptr);
            glDrawArrays(4, 0, 3);
            check(
                "changed",
                pixel(32, 32)[..3] == [255, 255, 0] && glGetError() == 0,
            );
            glDisableVertexAttribArray(0);
            glDeleteProgram(program);
            glGetUniformfv(program, m1, out.as_mut_ptr());
            check(
                "pending_delete",
                out[..6] == values[..6] && glGetError() == 0,
            );
            glUseProgram(0);
            glGetUniformfv(program, m1, out.as_mut_ptr());
            check("deleted", glGetError() == 0x501);
            check("present", SwapBuffers(dc) != 0);
        }
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        failures
    }
}
