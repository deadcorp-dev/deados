//! AMD64 WGL black-box test. Build and run the identical PE on both systems.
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
        proc!(glUniform4f, (i32, f32, f32, f32, f32));
        proc!(glVertexAttrib1f, (u32, f32));
        proc!(glVertexAttrib2f, (u32, f32, f32));
        proc!(glVertexAttrib3f, (u32, f32, f32, f32));
        proc!(glVertexAttrib4f, (u32, f32, f32, f32, f32));
        proc!(glVertexAttrib1fv, (u32, *const f32));
        proc!(glVertexAttrib2fv, (u32, *const f32));
        proc!(glVertexAttrib3fv, (u32, *const f32));
        proc!(glVertexAttrib4fv, (u32, *const f32));
        proc!(glGetVertexAttribfv, (u32, u32, *mut f32));
        proc!(glGetVertexAttribdv, (u32, u32, *mut f64));
        proc!(glGenVertexArrays, (i32, *mut u32));
        proc!(glBindVertexArray, (u32));
        proc!(glIsVertexArray,(u32)->u8);
        proc!(glDeleteVertexArrays, (i32, *const u32));
        proc!(glGetVertexAttribiv, (u32, u32, *mut i32));
        proc!(glGetVertexAttribPointerv, (u32, u32, *mut *const u8));
        proc!(glIsBuffer,(u32)->u8);
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glBufferSubData, (u32, isize, isize, *const u8));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glDeleteProgram, (u32));
        proc!(glDeleteShader, (u32));
        proc!(glIsShader,(u32)->u8);
        proc!(glIsProgram,(u32)->u8);
        proc!(glGetBufferParameteriv, (u32, u32, *mut i32));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glMapBuffer,(u32,u32)->*mut u8);
        proc!(glMapBufferRange,(u32,isize,isize,u32)->*mut u8);
        proc!(glFlushMappedBufferRange, (u32, isize, isize));
        proc!(glGetBufferPointerv, (u32, u32, *mut *mut u8));
        proc!(glUnmapBuffer,(u32)->u8);
        proc!(glCopyBufferSubData, (u32, u32, isize, isize, isize));
        proc!(glGenQueries, (i32, *mut u32));
        proc!(glDeleteQueries, (i32, *const u32));
        proc!(glBeginQuery, (u32, u32));
        proc!(glEndQuery, (u32));
        proc!(glIsQuery,(u32)->u8);
        proc!(glGetQueryiv, (u32, u32, *mut i32));
        proc!(glGetQueryObjectiv, (u32, u32, *mut i32));
        proc!(glGetQueryObjectuiv, (u32, u32, *mut u32));
        proc!(glBlendEquation, (u32));
        proc!(glBlendEquationSeparate, (u32, u32));
        proc!(glBlendFuncSeparate, (u32, u32, u32, u32));
        proc!(glBlendColor, (f32, f32, f32, f32));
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
        check(
            "compile_error",
            !compile(fs, c"void main(){ gl_FragColor = ; }") && glGetError() == 0,
        );
        check("vertex",compile(vs,c"#version 110\nattribute vec2 pos; attribute vec2 scale; varying vec2 uv; void main(){ uv=pos; gl_Position=vec4(pos*scale,0.0,1.0); }"));
        check("fragment",compile(fs,c"#version 110\nuniform vec4 tint; varying vec2 uv; void main(){ if(uv.x<0.0) discard; gl_FragColor=tint; }"));
        proc!(glGetAttachedShaders, (u32, i32, *mut i32, *mut u32));
        proc!(glDetachShader, (u32, u32));
        let mut names = [0; 3];
        let mut count = -1;
        glGetAttachedShaders(program, 3, &mut count, names.as_mut_ptr());
        check(
            "attached_empty",
            count == 0 && names == [0; 3] && glGetError() == 0,
        );
        glAttachShader(program, vs);
        glAttachShader(program, fs);
        glDeleteShader(fs);
        glDeleteShader(vs);
        check("attached", glIsShader(fs) != 0 && glIsShader(vs) != 0);
        glBindAttribLocation(program, 0, c"pos".as_ptr().cast());
        glGetAttachedShaders(program, 3, &mut count, names.as_mut_ptr());
        let attached = |v: [u32; 3]| v == [vs, fs, 0] || v == [fs, vs, 0];
        check(
            "attached_pending",
            count == 2 && attached(names) && glGetError() == 0,
        );
        names = [0; 3];
        glGetAttachedShaders(program, 1, &mut count, names.as_mut_ptr());
        check(
            "attached_one",
            count == 1
                && (names[0] == vs || names[0] == fs)
                && names[1..] == [0; 2]
                && glGetError() == 0,
        );
        names = [0; 3];
        glGetAttachedShaders(program, 0, &mut count, names.as_mut_ptr());
        check(
            "attached_zero",
            count == 0 && names == [0; 3] && glGetError() == 0,
        );
        glGetAttachedShaders(program, 2, null_mut(), names.as_mut_ptr());
        check("attached_optional", attached(names) && glGetError() == 0);
        for (label, id, limit, error) in [
            ("attached_limit", program, -1, 0x501),
            ("attached_bad", u32::MAX, 2, 0x501),
            ("attached_stage", vs, 2, 0x502),
        ] {
            names = [0; 3];
            count = -1;
            glGetAttachedShaders(id, limit, &mut count, names.as_mut_ptr());
            check(
                label,
                glGetError() == error && count == -1 && names == [0; 3],
            );
        }
        // Avoid generic slots aliased to legacy normal, color or weight state
        // by some compatibility drivers.
        const SCALE: u32 = 15;
        glBindAttribLocation(program, SCALE, c"scale".as_ptr().cast());
        glLinkProgram(program);
        let mut linked = 0;
        glGetProgramiv(program, 0x8b82, &mut linked);
        check("linked", linked == 1);
        glUseProgram(program);
        let loc = glGetUniformLocation(program, c"tint".as_ptr().cast());
        check(
            "uniform",
            loc >= 0 && glGetUniformLocation(program, c"unused".as_ptr().cast()) == -1,
        );
        const CURRENT: u32 = 0x8626;
        let current_scale = || {
            let mut v = [-1.; 4];
            glGetVertexAttribfv(SCALE, CURRENT, v.as_mut_ptr());
            v
        };
        check("attrib_initial", current_scale() == [0., 0., 0., 1.]);
        let mut v = [-1.; 4];
        let mut max_attributes = 0;
        glGetIntegerv(0x8869, &mut max_attributes);
        glGetVertexAttribfv(max_attributes as u32, CURRENT, v.as_mut_ptr());
        check("attrib_limit", glGetError() == 0x501 && v == [-1.; 4]);
        glVertexAttrib4f(SCALE, 2., 3., 4., 5.);
        let mut ints = [0; 4];
        glGetVertexAttribiv(SCALE, CURRENT, ints.as_mut_ptr());
        check("attrib_int", ints == [2, 3, 4, 5]);
        glVertexAttrib3f(SCALE, 1., -2., 0.25);
        let mut doubles = [0.; 4];
        glGetVertexAttribdv(SCALE, CURRENT, doubles.as_mut_ptr());
        check("attrib_double", doubles == [1., -2., 0.25, 1.]);
        glVertexAttrib1f(SCALE, 2.);
        check("attrib_scalar", current_scale() == [2., 0., 0., 1.]);
        let vec = [0.5, 0.25, 0., -1.];
        glVertexAttrib4fv(SCALE, vec.as_ptr());
        check("attrib_vec4", current_scale() == vec);
        glVertexAttrib3fv(SCALE, vec.as_ptr());
        check("attrib_vec3", current_scale() == [0.5, 0.25, 0., 1.]);
        glVertexAttrib1fv(SCALE, vec.as_ptr());
        check("attrib_vec1", current_scale() == [0.5, 0., 0., 1.]);
        macro_rules! typed {
            ($name:ident, $ty:ty, $values:expr, $expected:expr) => {{
                proc!($name, (u32, *const $ty));
                $name(SCALE, $values.as_ptr());
                let expected: [f32; 4] = $expected;
                check(
                    stringify!($name),
                    current_scale()
                        .iter()
                        .zip(expected)
                        .all(|(&x, y)| (x - y).abs() <= 0.00000012)
                        && glGetError() == 0,
                );
            }};
        }
        macro_rules! direct {
            ($ty:ty, $a:ident, $b:ident, $c:ident, $d:ident,
             $av:ident, $bv:ident, $cv:ident, $dv:ident) => {
                proc!($a, (u32, $ty));
                proc!($b, (u32, $ty, $ty));
                proc!($c, (u32, $ty, $ty, $ty));
                proc!($d, (u32, $ty, $ty, $ty, $ty));
                let [x, y, z, w] = [-12 as $ty, 3 as $ty, 32767 as $ty, -8 as $ty];
                $a(SCALE, x);
                check(
                    stringify!($a),
                    current_scale() == [-12., 0., 0., 1.] && glGetError() == 0,
                );
                $b(SCALE, x, y);
                check(
                    stringify!($b),
                    current_scale() == [-12., 3., 0., 1.] && glGetError() == 0,
                );
                $c(SCALE, x, y, z);
                check(
                    stringify!($c),
                    current_scale() == [-12., 3., 32767., 1.] && glGetError() == 0,
                );
                $d(SCALE, x, y, z, w);
                check(
                    stringify!($d),
                    current_scale() == [-12., 3., 32767., -8.] && glGetError() == 0,
                );
                typed!($av, $ty, [w], [-8., 0., 0., 1.]);
                typed!($bv, $ty, [w, z], [-8., 32767., 0., 1.]);
                typed!($cv, $ty, [w, z, y], [-8., 32767., 3., 1.]);
                typed!($dv, $ty, [w, z, y, x], [-8., 32767., 3., -12.]);
            };
        }
        direct!(
            f64,
            glVertexAttrib1d,
            glVertexAttrib2d,
            glVertexAttrib3d,
            glVertexAttrib4d,
            glVertexAttrib1dv,
            glVertexAttrib2dv,
            glVertexAttrib3dv,
            glVertexAttrib4dv
        );
        direct!(
            i16,
            glVertexAttrib1s,
            glVertexAttrib2s,
            glVertexAttrib3s,
            glVertexAttrib4s,
            glVertexAttrib1sv,
            glVertexAttrib2sv,
            glVertexAttrib3sv,
            glVertexAttrib4sv
        );
        typed!(
            glVertexAttrib4bv,
            i8,
            [-128, -2, 3, 127],
            [-128., -2., 3., 127.]
        );
        typed!(
            glVertexAttrib4iv,
            i32,
            [-2, 1, -77777, 65536],
            [-2., 1., -77777., 65536.]
        );
        typed!(glVertexAttrib4ubv, u8, [0, 1, 7, 255], [0., 1., 7., 255.]);
        typed!(
            glVertexAttrib4usv,
            u16,
            [3, 7, 81, 65535],
            [3., 7., 81., 65535.]
        );
        typed!(
            glVertexAttrib4uiv,
            u32,
            [1, 7, 81, 1234567],
            [1., 7., 81., 1234567.]
        );
        typed!(
            glVertexAttrib4Nubv,
            u8,
            [0, 51, 153, 255],
            [0., 0.2, 0.6, 1.]
        );
        typed!(
            glVertexAttrib4Nusv,
            u16,
            [0, 13107, 39321, 65535],
            [0., 0.2, 0.6, 1.]
        );
        proc!(glVertexAttrib4Nuiv, (u32, *const u32));
        glVertexAttrib4Nuiv(SCALE, [0, 858993459, 2576980377, u32::MAX].as_ptr());
        let normalized = current_scale();
        // Preserve the exact Intel Windows observation, including the
        // overshoot at UINT_MAX. The guest must return the unit endpoint.
        if normalized
            == [
                0.,
                0.2000001072883606,
                0.6000003218650818,
                1.0000004768371582,
            ]
        {
            check("attrib_uint_overshoot", glGetError() == 0);
        } else {
            check(
                "attrib_uint_normalized",
                normalized == [0., 0.2, 0.6, 1.] && glGetError() == 0,
            );
        }
        typed!(
            glVertexAttrib4Nbv,
            i8,
            [-128, -64, 0, 127],
            [-1., -64. / 127., 0., 1.]
        );
        typed!(
            glVertexAttrib4Nsv,
            i16,
            [-32768, -16384, 0, 32767],
            [-1., -16384. / 32767., 0., 1.]
        );
        typed!(
            glVertexAttrib4Niv,
            i32,
            [i32::MIN, -1073741824, 0, i32::MAX],
            [-1., -0.5, 0., 1.]
        );
        proc!(glVertexAttrib4Nub, (u32, u8, u8, u8, u8));
        glVertexAttrib4Nub(SCALE, 255, 0, 255, 0);
        check(
            "glVertexAttrib4Nub",
            current_scale() == [1., 0., 1., 0.] && glGetError() == 0,
        );
        glVertexAttrib2s(max_attributes as u32, 1, 1);
        check(
            "attrib_bad_set",
            glGetError() == 0x501 && current_scale() == [1., 0., 1., 0.],
        );
        glVertexAttrib2f(SCALE, 1., 1.);
        check(
            "attrib_scale",
            current_scale() == [1., 1., 0., 1.] && glGetError() == 0,
        );
        glUniform4f(loc, 0., 1., 0., 1.);
        glDisable(0xbd0);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        let mut buffers = [0u32; 2];
        glGenBuffers(2, buffers.as_mut_ptr());
        let points = [-1f32, -1., 1., -1., 1., 1., -1., 1.];
        let ix = [0u16, 1, 2, 0, 2, 3];
        glBindBuffer(0x8892, buffers[0]);
        glBufferData(0x8892, 32, null(), 0x88e4);
        glBufferSubData(0x8892, 0, 32, points.as_ptr().cast());
        glEnableVertexAttribArray(0);
        glVertexAttribPointer(0, 2, 0x1406, 0, 8, null());
        glBindBuffer(0x8892, 0);
        glBindBuffer(0x8893, buffers[1]);
        glBufferData(0x8893, 12, ix.as_ptr().cast(), 0x88e4);
        glDrawElements(4, 6, 0x1403, null());
        check(
            "shader_color",
            glGetError() == 0 && pixel(51, 17)[..3] == [0, 255, 0],
        );
        check("discard", pixel(8, 15)[..3] == [0, 0, 255]);
        const PASSED: u32 = 0x8914;
        let mut query = 0;
        glGenQueries(1, &mut query);
        check("query_reserved", query != 0 && glIsQuery(query) == 0);
        glBeginQuery(PASSED, query);
        let mut value = 0;
        glGetQueryiv(PASSED, 0x8865, &mut value);
        check(
            "query_active",
            value as u32 == query && glIsQuery(query) != 0,
        );
        glGetQueryObjectiv(query, 0x8866, &mut value);
        check("active_error", glGetError() == 0x502);
        glDrawElements(4, 6, 0x1403, null());
        glEndQuery(PASSED);
        let mut samples = 0;
        glGetQueryObjectuiv(query, 0x8866, &mut samples);
        glGetQueryObjectiv(query, 0x8867, &mut value);
        check(
            "samples_after_discard",
            samples == 2048 && value == 1 && glGetError() == 0,
        );
        glEnable(0xb71);
        glDepthFunc(0x200);
        glBeginQuery(PASSED, query);
        glDrawElements(4, 6, 0x1403, null());
        glEndQuery(PASSED);
        glGetQueryObjectiv(query, 0x8866, &mut value);
        check("occluded", value == 0 && glGetError() == 0);
        glDisable(0xb71);
        glDeleteQueries(1, &query);
        check("query_deleted", glIsQuery(query) == 0);
        glEnable(0xbe2);
        glBlendColor(1., 0., 0., 1.);
        glBlendFuncSeparate(0x8001, 1, 1, 0);
        glBlendEquationSeparate(0x8006, 0x800a);
        glUniform4f(loc, 1., 1., 1., 1.);
        glDrawElements(4, 6, 0x1403, null());
        check("constant_blend", pixel(51, 17)[..3] == [255, 255, 0]);
        glGetIntegerv(0x883d, &mut value);
        check("alpha_equation", value == 0x800a);
        glBlendEquation(0x800b);
        glDrawElements(4, 6, 0x1403, null());
        check("reverse_subtract", pixel(51, 17)[..3] == [0, 255, 0]);
        glBlendEquation(0x8008);
        glDrawElements(4, 6, 0x1403, null());
        check(
            "max_blend",
            pixel(51, 17)[..3] == [255, 255, 255] && glGetError() == 0,
        );
        glBlendEquation(0xdead);
        glGetIntegerv(0x8009, &mut value);
        check("equation_error", glGetError() == 0x500 && value == 0x8008);
        let mut size = 0;
        glGetBufferParameteriv(0x8893, 0x8764, &mut size);
        glGetBufferParameteriv(0x8893, 0x8765, &mut value);
        check("buffer_state", size == 12 && value == 0x88e4);
        let mut data = [255u8; 6];
        glGetBufferSubData(0x8893, 2, 4, data.as_mut_ptr().add(1));
        check(
            "buffer_read",
            data == [255, 1, 0, 2, 0, 255] && glGetError() == 0,
        );
        glGetBufferSubData(0x8893, 11, 2, data.as_mut_ptr());
        check(
            "buffer_read_range",
            data == [255, 1, 0, 2, 0, 255] && glGetError() == 0x501,
        );
        glBufferSubData(0x8893, 11, 2, ix.as_ptr().cast());
        check("buffer_range", glGetError() == 0x501 && glGetError() == 0);
        const READ: u32 = 0x8f36;
        const WRITE: u32 = 0x8f37;
        glBindBuffer(READ, buffers[1]);
        glBindBuffer(WRITE, buffers[0]);
        glGetIntegerv(READ, &mut value);
        check(
            "copy_binding",
            value as u32 == buffers[1] && glGetError() == 0,
        );
        let p = glMapBufferRange(READ, 2, 4, 0x12);
        check("map_range", !p.is_null() && glGetError() == 0);
        if p.is_null() {
            ExitProcess(252);
        }
        let mut active = null_mut();
        glGetBufferPointerv(0x8893, 0x88bd, &mut active);
        check("map_pointer", active == p);
        let mut params = [0; 5];
        for (v, key) in params
            .iter_mut()
            .zip([0x88bc, 0x88bb, 0x911f, 0x9120, 0x9121])
        {
            glGetBufferParameteriv(READ, key, v);
        }
        check(
            "map_state",
            params == [1, 0x88b9, 0x12, 4, 2] && glGetError() == 0,
        );
        check(
            "map_twice",
            glMapBuffer(READ, 0x88b8).is_null() && glGetError() == 0x502,
        );
        glDrawElements(4, 6, 0x1403, null());
        check("draw_mapped", glGetError() == 0x502);
        glCopyBufferSubData(READ, WRITE, 0, 0, 4);
        check("copy_mapped", glGetError() == 0x502);
        core::ptr::copy_nonoverlapping([7u8, 8, 9, 10].as_ptr(), p, 4);
        glFlushMappedBufferRange(READ, 3, 2);
        check("flush_range", glGetError() == 0x501);
        glFlushMappedBufferRange(READ, 0, 4);
        check("unmap", glUnmapBuffer(0x8893) == 1 && glGetError() == 0);
        glGetBufferPointerv(READ, 0x88bd, &mut active);
        glGetBufferParameteriv(READ, 0x9120, &mut value);
        check(
            "unmap_state",
            active.is_null() && value == 0 && glGetError() == 0,
        );
        check(
            "unmap_twice",
            glUnmapBuffer(READ) == 0 && glGetError() == 0x502,
        );
        glCopyBufferSubData(READ, WRITE, 2, 10, 4);
        let p = glMapBuffer(WRITE, 0x88b8);
        check(
            "copy_bytes",
            !p.is_null()
                && core::slice::from_raw_parts(p.add(10), 4) == [7, 8, 9, 10]
                && glGetError() == 0,
        );
        glFlushMappedBufferRange(WRITE, 0, 4);
        check("flush_implicit", glGetError() == 0x502);
        glUnmapBuffer(WRITE);
        glCopyBufferSubData(READ, 0x8893, 2, 3, 4);
        check("copy_overlap", glGetError() == 0x501);
        glCopyBufferSubData(READ, 0x8893, 2, 8, 4);
        glGetBufferSubData(READ, 8, 4, data.as_mut_ptr());
        check("copy_self", data[..4] == [7, 8, 9, 10] && glGetError() == 0);
        check(
            "map_bad_flags",
            glMapBufferRange(READ, 0, 4, 5).is_null() && glGetError() == 0x502,
        );
        check(
            "map_overrun",
            glMapBufferRange(READ, 10, 4, 1).is_null() && glGetError() == 0x501,
        );
        check(
            "map_empty",
            glMapBufferRange(READ, 0, 0, 1).is_null() && glGetError() == 0x502,
        );
        // Stream a smaller quad through a mapped staging buffer. The original
        // vertex descriptor must continue to consume the destination store.
        let mut staging = 0;
        glGenBuffers(1, &mut staging);
        glBindBuffer(READ, staging);
        glBufferData(READ, 32, null(), 0x88e0);
        let half = points.map(|x| x * 0.5);
        let src = glMapBufferRange(READ, 0, 32, 0x0a);
        check("map_stream", !src.is_null() && glGetError() == 0);
        if src.is_null() {
            ExitProcess(252);
        }
        core::ptr::copy_nonoverlapping(half.as_ptr().cast(), src, 32);
        check(
            "stream_ready",
            glUnmapBuffer(READ) == 1 && glGetError() == 0,
        );
        glCopyBufferSubData(READ, WRITE, 0, 0, 32);
        glDeleteBuffers(1, &staging);
        glBufferData(0x8893, 12, ix.as_ptr().cast(), 0x88e4);
        glDisable(0xbe2);
        glClear(0x4000);
        glUniform4f(loc, 1., 0., 0., 1.);
        glDrawElements(4, 6, 0x1403, null());
        check("stream_inside", pixel(40, 28)[..3] == [255, 0, 0]);
        check(
            "stream_outside",
            pixel(51, 17)[..3] == [0, 0, 255] && glGetError() == 0,
        );
        let p = glMapBuffer(WRITE, 0x88ba);
        check("vertex_mapped", !p.is_null() && glGetError() == 0);
        glDrawElements(4, 6, 0x1403, null());
        check("vertex_busy", glGetError() == 0x502);
        glBufferData(WRITE, 32, points.as_ptr().cast(), 0x88e4);
        glGetBufferPointerv(WRITE, 0x88bd, &mut active);
        glGetBufferParameteriv(WRITE, 0x88bc, &mut value);
        check(
            "replace_mapped",
            active.is_null() && value == 0 && glGetError() == 0,
        );
        glDrawElements(4, 6, 0x1403, null());
        check(
            "replaced_draw",
            pixel(51, 17)[..3] == [255, 0, 0] && glGetError() == 0,
        );
        // The default array still describes the full quad. The two named
        // arrays will describe a smaller quad and a single triangle.
        let integer = |name| {
            let mut v = -1;
            glGetIntegerv(name, &mut v);
            v as u32
        };
        let attribute = |name| {
            let mut v = -1;
            glGetVertexAttribiv(0, name, &mut v);
            v as u32
        };
        let mut vaos = [0; 2];
        glGenVertexArrays(-1, vaos.as_mut_ptr());
        check("vao_negative", glGetError() == 0x501 && vaos == [0, 0]);
        glGenVertexArrays(2, vaos.as_mut_ptr());
        let [a, b] = vaos;
        check(
            "vao_reserved",
            a != 0 && b != 0 && a != b && glIsVertexArray(a) == 0 && glIsVertexArray(0) == 0,
        );
        glBindVertexArray(a);
        check(
            "vao_bound",
            glIsVertexArray(a) == 1 && integer(0x85b5) == a && integer(0x8895) == 0,
        );
        check(
            "vao_defaults",
            attribute(0x8622) == 0
                && attribute(0x8623) == 4
                && attribute(0x8625) == 0x1406
                && attribute(0x889f) == 0,
        );
        glVertexAttribPointer(0, 2, 0x1406, 0, 8, points.as_ptr().cast());
        check(
            "vao_client_pointer",
            glGetError() == 0x502 && attribute(0x8623) == 4,
        );
        let mut pair = [0; 2];
        glGenBuffers(2, pair.as_mut_ptr());
        glBindBuffer(0x8892, pair[0]);
        glBufferData(0x8892, 40, null(), 0x88e4);
        glBufferSubData(0x8892, 8, 32, half.as_ptr().cast());
        glEnableVertexAttribArray(0);
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, 8usize as *const u8);
        glBindBuffer(0x8893, pair[1]);
        glBufferData(0x8893, 12, ix.as_ptr().cast(), 0x88e4);
        glEnableClientState(0x8076);
        glBindVertexArray(b);
        check(
            "vao_global_array",
            integer(0x8894) == pair[0] && integer(0x8895) == 0 && integer(0x8076) == 0,
        );
        glBindVertexArray(a);
        check("vao_fixed_restored", integer(0x8076) == 1);
        glDisableClientState(0x8076);
        glBindVertexArray(b);
        glDeleteBuffers(2, pair.as_ptr());
        check(
            "vao_deleted_names",
            glIsBuffer(pair[0]) == 0 && glIsBuffer(pair[1]) == 0 && integer(0x8894) == 0,
        );
        // Recreate both numeric names with different contents. The second
        // triangle is degenerate, leaving the upper part of the quad clear.
        glBindBuffer(0x8892, pair[0]);
        glBufferData(0x8892, 32, points.as_ptr().cast(), 0x88e4);
        glVertexAttribPointer(0, 2, 0x1406, 0, 8, null());
        glEnableVertexAttribArray(0);
        glBindBuffer(0x8893, pair[1]);
        glBufferData(0x8893, 12, [0u16, 1, 2, 0, 0, 0].as_ptr().cast(), 0x88e4);
        check(
            "vao_reused",
            glIsBuffer(pair[0]) == 1 && glIsBuffer(pair[1]) == 1 && glGetError() == 0,
        );
        glBindVertexArray(a);
        let mut offset = null();
        glGetVertexAttribPointerv(0, 0x8645, &mut offset);
        check(
            "vao_descriptor",
            attribute(0x8622) == 1
                && attribute(0x8623) == 2
                && attribute(0x8624) == 0
                && attribute(0x886a) == 0
                && attribute(0x889f) == pair[0]
                && offset as usize == 8,
        );
        check(
            "vao_indices",
            integer(0x8895) == pair[1] && glGetError() == 0,
        );
        glClear(0x4000);
        glDrawElements(4, 6, 0x1403, null());
        check(
            "vao_retained",
            pixel(37, 44)[..3] == [255, 0, 0]
                && pixel(51, 17)[..3] == [0, 0, 255]
                && glGetError() == 0,
        );
        glVertexAttrib2fv(SCALE, [0.5f32, 0.5].as_ptr());
        check("attrib_vec2", current_scale() == [0.5, 0.5, 0., 1.]);
        glVertexAttrib2d(SCALE, 0.25, 0.75);
        check("attrib_fraction", current_scale() == [0.25, 0.75, 0., 1.]);
        glVertexAttrib2d(SCALE, 0.5, 0.5);
        glBindVertexArray(b);
        check("attrib_shared", current_scale() == [0.5, 0.5, 0., 1.]);
        glClear(0x4000);
        glDrawElements(4, 6, 0x1403, null());
        check(
            "attrib_scaled",
            pixel(40, 28)[..3] == [255, 0, 0]
                && pixel(51, 17)[..3] == [0, 0, 255]
                && glGetError() == 0,
        );
        glVertexAttrib2f(SCALE, 1., 1.);
        glClear(0x4000);
        glDrawElements(4, 6, 0x1403, null());
        check(
            "vao_switched",
            pixel(37, 44)[..3] == [0, 0, 255]
                && pixel(51, 17)[..3] == [255, 0, 0]
                && glGetError() == 0,
        );
        glDeleteBuffers(2, pair.as_ptr());
        check(
            "vao_detached",
            attribute(0x889f) == 0 && integer(0x8895) == 0,
        );
        glBindVertexArray(a);
        glClear(0x4000);
        glDrawElements(4, 6, 0x1403, null());
        check(
            "vao_old_alive",
            pixel(37, 44)[..3] == [255, 0, 0] && glGetError() == 0,
        );
        glDeleteVertexArrays(1, &a);
        check(
            "vao_default",
            glIsVertexArray(a) == 0
                && integer(0x85b5) == 0
                && integer(0x8895) == buffers[1]
                && attribute(0x889f) == buffers[0],
        );
        glBindVertexArray(a);
        check("vao_stale", glGetError() == 0x502 && integer(0x85b5) == 0);
        glClear(0x4000);
        glDrawElements(4, 6, 0x1403, null());
        check(
            "vao_default_draw",
            pixel(37, 44)[..3] == [255, 0, 0]
                && pixel(51, 17)[..3] == [255, 0, 0]
                && glGetError() == 0,
        );
        glDeleteVertexArrays(3, [0, a, b].as_ptr());
        check("vao_cleanup", glIsVertexArray(b) == 0 && glGetError() == 0);
        glClear(0x4000);
        glBegin(4);
        glVertexAttrib2f(0, -1., -1.);
        glVertexAttrib2f(0, 1., -1.);
        glVertexAttrib2f(0, 1., 1.);
        glEnd();
        check(
            "attrib_immediate",
            pixel(51, 17)[..3] == [255, 0, 0]
                && pixel(37, 44)[..3] == [0, 0, 255]
                && glGetError() == 0,
        );
        glDeleteBuffers(2, buffers.as_ptr());
        glGetIntegerv(WRITE, &mut value);
        check("copy_deleted", value == 0 && glGetError() == 0);
        glDeleteProgram(program);
        check("still_current", glIsProgram(program) != 0);
        names = [0; 3];
        glGetAttachedShaders(program, 3, &mut count, names.as_mut_ptr());
        check(
            "attached_current",
            count == 2 && attached(names) && glGetError() == 0,
        );
        glDetachShader(program, vs);
        names = [0; 3];
        glGetAttachedShaders(program, 3, &mut count, names.as_mut_ptr());
        check(
            "attached_removed",
            count == 1 && names == [fs, 0, 0] && glIsShader(vs) == 0 && glGetError() == 0,
        );
        glUseProgram(0);
        check(
            "deleted",
            glIsProgram(program) == 0 && glIsShader(vs) == 0 && glIsShader(fs) == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
