//! WGL base offsets and indirect batches. Run the same PE on both systems.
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
        proc!(glDeleteVertexArrays, (i32, *const u32));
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

        proc!(glMapBuffer,(u32,u32)->*mut u8);
        proc!(glUnmapBuffer,(u32)->u8);
        proc!(glPrimitiveRestartIndex, (u32));
        proc!(glVertexAttribDivisor, (u32, u32));
        proc!(glDrawElementsBaseVertex, (u32, i32, u32, *const u8, i32));
        proc!(
            glDrawRangeElementsBaseVertex,
            (u32, u32, u32, i32, u32, *const u8, i32)
        );
        proc!(
            glDrawElementsInstancedBaseVertex,
            (u32, i32, u32, *const u8, i32, i32)
        );
        proc!(
            glMultiDrawElementsBaseVertex,
            (u32, *const i32, u32, *const *const u8, i32, *const i32)
        );
        proc!(glMultiDrawArrays, (u32, *const i32, *const i32, i32));
        proc!(
            glMultiDrawElements,
            (u32, *const i32, u32, *const *const u8, i32)
        );
        proc!(glDrawArraysInstancedBaseInstance, (u32, i32, i32, i32, u32));
        proc!(
            glDrawElementsInstancedBaseInstance,
            (u32, i32, u32, *const u8, i32, u32)
        );
        proc!(
            glDrawElementsInstancedBaseVertexBaseInstance,
            (u32, i32, u32, *const u8, i32, i32, u32)
        );
        proc!(glDrawArraysIndirect, (u32, *const u8));
        proc!(glDrawElementsIndirect, (u32, u32, *const u8));
        proc!(glMultiDrawArraysIndirect, (u32, *const u8, i32, i32));
        proc!(glMultiDrawElementsIndirect, (u32, u32, *const u8, i32, i32));
        proc!(
            glMultiDrawElementsIndirectCount,
            (u32, u32, *const u8, isize, i32, i32)
        );
        proc!(
            glMultiDrawArraysIndirectCountARB,
            (u32, *const u8, isize, i32, i32)
        );
        // Some 4.6 drivers only expose the ARB spelling for arrays.
        let address = wglGetProcAddress(c"glMultiDrawArraysIndirectCount".as_ptr().cast());
        let arrays_count = if address < 4 || address == usize::MAX {
            glMultiDrawArraysIndirectCountARB
        } else {
            core::mem::transmute::<usize, unsafe extern "system" fn(u32, *const u8, isize, i32, i32)>(
                address,
            )
        };
        proc!(
            glMultiDrawElementsIndirectCountARB,
            (u32, u32, *const u8, isize, i32, i32)
        );
        check(
            "draw_parameters",
            compile(
                vs,
                c"#version 150\n\
        #extension GL_ARB_shader_draw_parameters : require\n\
        #ifndef GL_ARB_shader_draw_parameters\n#error missing\n#endif\n
        in vec3 corner;
        in float tint;
        out vec3 paint;
        void main(){
            float slot = float(gl_InstanceID + gl_DrawIDARB);
            gl_Position = vec4(corner.xy + vec2(slot * 0.25 - 0.875,0.0),0.0,1.0);
            paint = vec3(tint,0.0,0.0);
            if(gl_BaseVertexARB == 3) paint.g = 1.0;
            if(gl_BaseInstanceARB == 1) paint.g = 1.0;
            if(gl_BaseVertexARB == -1) paint.b = 1.0;
            if(gl_DrawIDARB == 2) paint.b = 1.0;
            if(float(gl_VertexID) != corner.z) paint = vec3(0.0);
        }",
            ),
        );
        check("fragment",compile(fs,c"#version 150\nin vec3 paint; out vec4 result; void main(){result=vec4(paint,1.0);}"));
        glAttachShader(program, vs);
        glAttachShader(program, fs);
        glBindAttribLocation(program, 0, c"corner".as_ptr().cast());
        glBindAttribLocation(program, 1, c"tint".as_ptr().cast());
        glLinkProgram(program);
        let mut v = 0;
        glGetProgramiv(program, 0x8b82, &mut v);
        check("linked", v == 1);
        if v != 1 {
            ExitProcess(252)
        }
        proc!(
            glGetActiveAttrib,
            (u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut u8)
        );
        proc!(glGetAttribLocation,(u32,*const u8)->i32);
        glGetProgramiv(program, 0x8b89, &mut v);
        let mut builtins = 0;
        for n in 0..v {
            let mut name = [0u8; 64];
            let mut len = 0;
            let mut size = 0;
            let mut ty = 0;
            glGetActiveAttrib(
                program,
                n as u32,
                64,
                &mut len,
                &mut size,
                &mut ty,
                name.as_mut_ptr(),
            );
            if ty == 0x1404 && size == 1 && glGetAttribLocation(program, name.as_ptr()) == -1 {
                builtins |= match &name[..len as usize] {
                    b"gl_VertexID" => 1,
                    b"gl_InstanceID" => 2,
                    b"gl_BaseVertexARB" => 4,
                    b"gl_BaseInstanceARB" => 8,
                    b"gl_DrawIDARB" => 16,
                    _ => 0,
                };
            }
        }
        check("draw_inputs", v == 7 && builtins == 31 && glGetError() == 0);
        glGetProgramiv(program, 0x8b8a, &mut v);
        check(
            "input_length",
            v == c"gl_BaseInstanceARB".to_bytes_with_nul().len() as i32,
        );
        glUseProgram(program);
        glDeleteShader(vs);
        glDeleteShader(fs);
        const VBO: u32 = 0x8892;
        const EBO: u32 = 0x8893;
        const INDIRECT: u32 = 0x8f3f;
        const PARAM: u32 = 0x80ee;
        const SHORT: u32 = 0x1403;
        let mut vao = 0;
        glGenVertexArrays(1, &mut vao);
        glBindVertexArray(vao);
        let mut b = [0; 5];
        glGenBuffers(5, b.as_mut_ptr());
        macro_rules! upload {
            ($target:expr,$name:expr,$data:expr) => {{
                let data = $data;
                glBindBuffer($target, $name);
                glBufferData(
                    $target,
                    size_of_val(&data) as isize,
                    data.as_ptr().cast(),
                    0x88e4,
                );
            }};
        }
        upload!(
            VBO,
            b[0],
            [
                [0.0f32; 3],
                [0.0; 3],
                [0.0; 3],
                [-0.125, -1.0, 3.0],
                [0.125, -1.0, 4.0],
                [0.0, 1.0, 5.0]
            ]
        );
        glVertexAttribPointer(0, 3, 0x1406, 0, 0, null());
        glEnableVertexAttribArray(0);
        upload!(VBO, b[1], [1.0f32, 0.0, 1.0, 0.0]);
        glVertexAttribPointer(1, 1, 0x1406, 0, 0, null());
        glEnableVertexAttribArray(1);
        glVertexAttribDivisor(1, 2);
        let indices = [0u16, 1, 2, 4, 5, 6, 3, 4, 5, 0xffff, 0, 1, 2];
        upload!(EBO, b[2], indices);
        check("input", glGetError() == 0);
        glClearColor(0., 0., 0., 1.);
        glClear(0x4100);
        let cell = |x: i32, y: i32| glViewport(8 * x, 8 * y, 64, 8);
        let offset = |n: usize| n as *const u8;
        let counts = [3, 0, 3];
        let pointers = [offset(0), offset(0), offset(6)];
        cell(0, 0);
        glDrawElementsBaseVertex(4, 3, SHORT, null(), 3);
        cell(1, 0);
        glDrawRangeElementsBaseVertex(4, 4, 6, 3, SHORT, offset(6), -1);
        cell(2, 0);
        glDrawElementsInstancedBaseVertex(4, 3, SHORT, null(), 2, 3);
        cell(4, 0);
        glMultiDrawElementsBaseVertex(
            4,
            counts.as_ptr(),
            SHORT,
            pointers.as_ptr(),
            3,
            [3, 0, -1].as_ptr(),
        );
        check("base_vertex", glGetError() == 0);
        cell(0, 1);
        glDrawArraysInstancedBaseInstance(4, 3, 3, 3, 1);
        cell(3, 1);
        glDrawElementsInstancedBaseInstance(4, 3, SHORT, offset(12), 2, 1);
        cell(5, 1);
        glDrawElementsInstancedBaseVertexBaseInstance(4, 3, SHORT, null(), 3, 3, 1);
        check("base_instance", glGetError() == 0);
        cell(0, 2);
        glDrawArraysIndirect(4, [3u32, 1, 3, 0].as_ptr().cast());
        cell(1, 2);
        glDrawElementsIndirect(4, SHORT, [3u32, 1, 3, u32::MAX, 0].as_ptr().cast());
        check("client_arguments", glGetError() == 0);
        glPrimitiveRestartIndex(1);
        glEnable(0x8f9d);
        glEnable(0x8d69);
        check(
            "fixed_enable",
            glIsEnabled(0x8d69) != 0 && glGetError() == 0,
        );
        cell(2, 2);
        glDrawElementsBaseVertex(4, 4, SHORT, offset(18), 3);
        glDisable(0x8d69);
        glDisable(0x8f9d);
        glBindBuffer(EBO, 0);
        cell(3, 2);
        glDrawElementsBaseVertex(4, 3, BYTE, [0u8, 1, 2].as_ptr(), 3);
        glBindBuffer(EBO, b[2]);
        check("restart_client", glGetError() == 0);
        cell(4, 2);
        glMultiDrawArrays(4, [3, 0, 3].as_ptr(), counts.as_ptr(), 3);
        cell(0, 3);
        glMultiDrawElements(4, counts.as_ptr(), SHORT, [offset(12); 3].as_ptr(), 3);
        check("ordinary_draw_id", glGetError() == 0);
        // Arrays start at byte 4 with a padding word between records.
        // Elements start at byte 60 and use tightly packed records.
        upload!(
            INDIRECT,
            b[3],
            [
                0u32,
                3,
                1,
                3,
                0,
                99,
                0,
                1,
                3,
                0,
                99,
                3,
                1,
                3,
                1,
                3,
                1,
                0,
                3,
                0,
                3,
                0,
                0,
                3,
                0,
                3,
                1,
                3,
                u32::MAX,
                0,
            ]
        );
        upload!(PARAM, b[4], [0u32, 3, 1, 7]);
        let binding = |key| {
            let mut n = 0;
            glGetIntegerv(key, &mut n);
            n as u32
        };
        glBindVertexArray(0);
        check(
            "indirect_bindings",
            binding(0x8f43) == b[3] && binding(0x80ef) == b[4] && glGetError() == 0,
        );
        glBindVertexArray(vao);
        cell(4, 3);
        glDrawArraysIndirect(4, offset(4));
        cell(5, 3);
        glDrawElementsIndirect(4, SHORT, offset(60));
        check("buffer_commands", glGetError() == 0);
        cell(0, 4);
        glMultiDrawArraysIndirect(4, offset(4), 3, 20);
        cell(4, 4);
        glMultiDrawElementsIndirect(4, SHORT, offset(60), 3, 0);
        check("multi_indirect", glGetError() == 0);
        cell(0, 5);
        arrays_count(4, offset(4), 4, 3, 20);
        cell(4, 5);
        glMultiDrawElementsIndirectCount(4, SHORT, offset(60), 12, 2, 0);
        check("count_clamp", glGetError() == 0);
        cell(0, 6);
        glMultiDrawArraysIndirectCountARB(4, offset(4), 8, 3, 20);
        cell(4, 6);
        glMultiDrawElementsIndirectCountARB(4, SHORT, offset(60), 4, 3, 0);
        check("count_aliases", glGetError() == 0);
        cell(0, 7);
        glMultiDrawElementsIndirectCount(4, SHORT, offset(60), 0, 3, 0);
        glMultiDrawArraysIndirect(4, null(), 0, 0);
        check("empty", glGetError() == 0);
        glDrawArraysIndirect(4, offset(116));
        check("command_range", glGetError() == 0x502);
        glDrawRangeElementsBaseVertex(4, 3, 2, 3, SHORT, null(), 3);
        check("bad_range", glGetError() == 0x501);
        glDrawArraysInstancedBaseInstance(4, 3, 3, -1, 1);
        check("bad_instances", glGetError() == 0x501);
        glMultiDrawArraysIndirect(4, offset(4), 1, 17);
        check("bad_stride", glGetError() == 0x501);
        glMultiDrawElementsIndirect(4, SHORT, offset(60), -1, 0);
        check("bad_draws", glGetError() == 0x501);
        glDrawElementsIndirect(4, 0x1402, offset(60));
        check("bad_type", glGetError() == 0x500);
        glDrawArraysIndirect(0xffff, offset(4));
        check("bad_mode", glGetError() == 0x500);
        glBindBuffer(EBO, 0);
        glDrawElementsIndirect(4, SHORT, offset(60));
        check("missing_elements", glGetError() == 0x502);
        glBindBuffer(EBO, b[2]);
        arrays_count(4, offset(4), 1, 1, 20);
        check("count_alignment", glGetError() == 0x501);
        arrays_count(4, offset(4), 16, 1, 20);
        check("count_range", glGetError() == 0x502);
        glBindBuffer(PARAM, 0);
        arrays_count(4, offset(4), 0, 1, 20);
        check("missing_count", glGetError() == 0x502);
        glBindBuffer(PARAM, b[4]);
        check("map", !glMapBuffer(INDIRECT, 0x88b8).is_null());
        glDrawArraysIndirect(4, offset(4));
        check("mapped_input", glGetError() == 0x502);
        check("unmap", glUnmapBuffer(INDIRECT) != 0 && glGetError() == 0);
        glDeleteBuffers(5, b.as_ptr());
        check(
            "unbind",
            binding(0x8f43) == 0 && binding(0x80ef) == 0 && glGetError() == 0,
        );
        glDeleteVertexArrays(1, &vao);
        glUseProgram(0);
        glDeleteProgram(program);
        let sample = |x: i32, y: i32| {
            let p = pixel(x * 8 + 4, y * 8 + 3);
            [p[0], p[1], p[2]]
        };
        const K: [u8; 3] = [0; 3];
        const R: [u8; 3] = [255, 0, 0];
        const G: [u8; 3] = [0, 255, 0];
        const Y: [u8; 3] = [255, 255, 0];
        const M: [u8; 3] = [255, 0, 255];
        const C: [u8; 3] = [0, 255, 255];
        let row = |y| core::array::from_fn::<_, 8, _>(|x| sample(x as i32, y));
        check("vertex_pixels", row(0) == [Y, M, Y, Y, Y, K, M, K]);
        check("instance_pixels", row(1) == [G, G, Y, G, G, G, G, Y]);
        check("client_pixels", row(2) == [R, M, Y, Y, R, K, M, K]);
        check("buffer_pixels", row(3) == [R, K, M, K, R, Y, K, K]);
        check("multi_pixels", row(4) == [R, K, C, K, Y, K, M, K]);
        check("clamp_pixels", row(5) == [R, K, C, K, Y, K, K, K]);
        check("alias_pixels", row(6) == [R, K, K, K, Y, K, M, K]);
        check("no_write", row(7) == [K; 8] && glGetError() == 0);
        check("present", SwapBuffers(dc) != 0 && glGetError() == 0);
        Sleep(500);
        check(
            "front",
            GetPixel(dc, 4, 60) == 0xffff
                && GetPixel(dc, 20, 20) == 0xffff00
                && GetPixel(dc, 52, 12) == 0xff00ff
                && GetPixel(dc, 4, 4) == 0,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
