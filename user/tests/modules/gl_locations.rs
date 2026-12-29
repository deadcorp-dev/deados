//! GLSL locations, attribute fetch and fragment output routing in a WGL context.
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
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDisableVertexAttribArray, (u32));
        proc!(glVertexAttrib4f, (u32, f32, f32, f32, f32));
        proc!(glVertexAttrib4d, (u32, f64, f64, f64, f64));
        proc!(glVertexAttrib4Nubv, (u32, *const u8));
        proc!(glVertexAttrib4sv, (u32, *const i16));
        proc!(glGetAttribLocation,(u32,*const u8)->i32);
        proc!(
            glGetActiveAttrib,
            (u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut u8)
        );
        proc!(glBindFragDataLocation, (u32, u32, *const u8));
        proc!(glGetFragDataLocation,(u32,*const u8)->i32);
        proc!(glDeleteProgram, (u32));
        proc!(glDeleteShader, (u32));
        proc!(glIsProgram,(u32)->u8);
        let stage = |kind, src: &core::ffi::CStr| {
            let id = glCreateShader(kind);
            glShaderSource(id, 1, &src.as_ptr().cast(), null());
            glCompileShader(id);
            let mut ok = 0;
            glGetShaderiv(id, 0x8b81, &mut ok);
            (id, ok != 0)
        };
        let attached = |v, f| {
            let id = glCreateProgram();
            glAttachShader(id, v);
            glAttachShader(id, f);
            glDeleteShader(v);
            glDeleteShader(f);
            id
        };
        let query = |id, key| {
            let mut v = -1;
            glGetProgramiv(id, key, &mut v);
            v
        };
        let link = |id| {
            glLinkProgram(id);
            query(id, 0x8b82) == 1
        };
        let (vs, v) = stage(
            0x8b31,
            cr#"#version 330 core
#if __VERSION__ != 330
#error version
#endif
#define BASIS 4
in vec2 adjust;
layout(location=0) in vec2 pos;
layout(location=BASIS) in mat2 basis[2];
layout(location=9) in vec4 ink[2];
in vec2 shift;
out vec4 shade;
void main(){
    gl_Position=vec4(basis[0]*pos+basis[1]*shift+adjust,0.0,1.0);
    shade=ink[0]+ink[1];
}"#,
        );
        let (fs, f) = stage(
            0x8b30,
            cr#"#version 330 core
in vec4 shade;
layout(location=0,index=0) out vec4 paint;
void main(){paint=shade;}"#,
        );
        check("locations_vertex", v);
        check("locations_fragment", f);
        let p = attached(vs, fs);
        let attrib = |name: &core::ffi::CStr| glGetAttribLocation(p, name.as_ptr().cast());
        glBindAttribLocation(p, 14, c"pos".as_ptr().cast());
        glBindAttribLocation(p, 3, c"shift".as_ptr().cast());
        glBindFragDataLocation(p, 2, c"paint".as_ptr().cast());
        let linked = link(p);
        check("locations_link", linked && glGetError() == 0);
        if !linked {
            ExitProcess(252)
        }
        proc!(glGetFragDataIndex,(u32,*const u8)->i32);
        let output = |id, name: &core::ffi::CStr| glGetFragDataLocation(id, name.as_ptr().cast());
        let index = |id, name: &core::ffi::CStr| glGetFragDataIndex(id, name.as_ptr().cast());
        check(
            "override",
            attrib(c"pos") == 0 && attrib(c"shift") == 3 && output(p, c"paint") == 0,
        );
        check(
            "basis_base",
            attrib(c"basis") == 4 && attrib(c"basis[0]") == 4,
        );
        check(
            "basis_second",
            attrib(c"basis[1]") == 6 && attrib(c"basis[2]") == -1,
        );
        check("ink_base", attrib(c"ink") == 9 && attrib(c"ink[0]") == 9);
        check(
            "ink_second",
            attrib(c"ink[1]") == 10 && attrib(c"ink[2]") == -1,
        );
        // The reference ICD ignores numeric subscripts on non-array
        // inputs and outputs. A real array still checks its declared size.
        check(
            "scalar_input",
            attrib(c"pos[0]") == 0 && attrib(c"shift[1]") == 3 && attrib(c"pos[30]") == 0,
        );
        check(
            "scalar_output",
            output(p, c"paint[0]") == 0 && output(p, c"paint[1]") == 0,
        );
        check("missing", attrib(c"missing") == -1);
        check(
            "output_index",
            index(p, c"paint") == 0 && index(p, c"missing") == -1,
        );
        let mut arrays = 0;
        for i in 0..query(p, 0x8b89) as u32 {
            let (mut n, mut size, mut ty, mut name) = (0, 0, 0, [0u8; 32]);
            glGetActiveAttrib(p, i, 32, &mut n, &mut size, &mut ty, name.as_mut_ptr());
            match &name[..n as usize] {
                b"basis[0]" if size == 2 && ty == 0x8b5a => arrays |= 1,
                b"ink[0]" if size == 2 && ty == 0x8b52 => arrays |= 2,
                _ => {}
            }
        }
        check("active_arrays", arrays == 3 && query(p, 0x8b89) == 5);
        check("max_name", query(p, 0x8b8a) == 9);
        glBindAttribLocation(p, 1, c"shift".as_ptr().cast());
        glBindAttribLocation(p, 12, c"basis".as_ptr().cast());
        glBindFragDataLocation(p, 1, c"paint".as_ptr().cast());
        check("pending", attrib(c"shift") == 3 && output(p, c"paint") == 0);
        check(
            "relink",
            link(p) && attrib(c"shift") == 1 && attrib(c"basis") == 4 && output(p, c"paint") == 0,
        );
        let auto = attrib(c"adjust");
        check(
            "auto_free",
            matches!(auto, 2 | 3 | 8 | 11..=15) && glGetError() == 0,
        );

        // Route an array of outputs through two different framebuffer attachments.
        let (v, ok) = stage(
            0x8b31,
            cr#"#version 150
#extension GL_ARB_explicit_attrib_location : require
layout(location=0) in vec2 pos;
void main(){gl_Position=vec4(pos,0.,1.);}"#,
        );
        let (f, ok2) = stage(
            0x8b30,
            cr#"#version 150
#extension GL_ARB_explicit_attrib_location : require
layout(location=1) out vec4 colors[2];
void main(){colors[0]=vec4(0.,0.,1.,1.);colors[1]=vec4(1.,1.,0.,1.);}"#,
        );
        let q = attached(v, f);
        let ready = link(q);
        check("extension_link", ok && ok2 && ready);
        if !ready {
            ExitProcess(251)
        }
        check(
            "array_base",
            output(q, c"colors") == 1 && output(q, c"colors[0]") == 1,
        );
        check(
            "array_second",
            output(q, c"colors[1]") == 2 && output(q, c"colors[2]") == -1,
        );
        check(
            "array_index",
            index(q, c"colors[1]") == 0 && index(q, c"colors[2]") == -1,
        );
        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glFramebufferTexture2D, (u32, u32, u32, u32, i32));
        proc!(glCheckFramebufferStatus,(u32)->u32);
        proc!(glDrawBuffers, (i32, *const u32));
        let corners = [[-1f32, -1.], [1., -1.], [-1., 1.], [1., 1.]];
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, corners.as_ptr().cast());
        glEnableVertexAttribArray(0);
        let mut fb = 0;
        let mut tex = [0; 2];
        glGenFramebuffers(1, &mut fb);
        glBindFramebuffer(0x8d40, fb);
        glGenTextures(2, tex.as_mut_ptr());
        for (i, &id) in tex.iter().enumerate() {
            glBindTexture(0xde1, id);
            glTexImage2D(0xde1, 0, 0x8058, 64, 64, 0, RGBA, BYTE, null());
            glFramebufferTexture2D(0x8d40, 0x8ce0 + i as u32, 0xde1, id, 0);
        }
        glDrawBuffers(3, [0, 0x8ce1, 0x8ce0].as_ptr());
        check(
            "attachments",
            glCheckFramebufferStatus(0x8d40) == 0x8cd5 && glGetError() == 0,
        );
        glUseProgram(q);
        glDrawArrays(5, 0, 4);
        let read = |slot| {
            glReadBuffer(slot);
            let mut pixel = [0u8; 4];
            glReadPixels(23, 31, 1, 1, RGBA, BYTE, pixel.as_mut_ptr().cast());
            pixel
        };
        check(
            "array_pixels",
            read(0x8ce0) == [255, 255, 0, 255]
                && read(0x8ce1) == [0, 0, 255, 255]
                && glGetError() == 0,
        );

        // Each covered fragment changes both colors and increments stencil
        // once. Sharing a modified depth/stencil buffer between the two
        // color passes would reject the second output.
        proc!(glColorMaski, (u32, u8, u8, u8, u8));
        let mut packed = 0;
        glGenTextures(1, &mut packed);
        glBindTexture(0xde1, packed);
        glTexImage2D(0xde1, 0, 0x88f0, 64, 64, 0, 0x84f9, 0x84fa, null());
        glFramebufferTexture2D(0x8d40, 0x821a, 0xde1, packed, 0);
        check(
            "array_packed_target",
            glCheckFramebufferStatus(0x8d40) == 0x8cd5 && glGetError() == 0,
        );
        glClearColor(1., 0., 0., 0.);
        glClearStencil(5);
        glClear(0x4500);
        glColorMaski(1, 0, 1, 1, 1);
        glColorMaski(2, 1, 1, 1, 0);
        glEnable(0xb71);
        glDepthRange(0.25, 0.25);
        glEnable(0xb90);
        glStencilFunc(0x202, 5, 255);
        glStencilOp(0x1e00, 0x1e00, 0x1e02);
        glEnable(0xc11);
        glScissor(7, 11, 45, 38);
        glDrawArrays(5, 0, 4);
        glDisable(0xc11);
        glDisable(0xb90);
        glDisable(0xb71);
        glDepthRange(0., 1.);
        glColorMask(1, 1, 1, 1);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        let pixels = &mut *(&raw mut FRAME);
        let covered = |i: usize| (7..52).contains(&(i % 64)) && (11..49).contains(&(i / 64));
        for (label, point, inside) in [
            ("array_yellow", 0x8ce0, [255, 255, 0, 0]),
            ("array_magenta", 0x8ce1, [255, 0, 255, 255]),
        ] {
            glReadBuffer(point);
            glReadPixels(0, 0, 64, 64, RGBA, BYTE, pixels.as_mut_ptr().cast());
            check(
                label,
                pixels
                    .iter()
                    .enumerate()
                    .all(|(i, &color)| color == if covered(i) { inside } else { [255, 0, 0, 0] })
                    && glGetError() == 0,
            );
        }
        glReadPixels(0, 0, 64, 64, 0x84f9, 0x84fa, pixels.as_mut_ptr().cast());
        check(
            "array_depth_stencil",
            pixels.iter().enumerate().all(|(i, &word)| {
                u32::from_le_bytes(word) == if covered(i) { 0x40000006 } else { 0xffffff05 }
            }) && glGetError() == 0,
        );
        glBindFramebuffer(0x8d40, 0);
        glDeleteFramebuffers(1, &fb);
        glDeleteTextures(2, tex.as_ptr());
        glDeleteTextures(1, &packed);
        glUseProgram(p);
        glDeleteProgram(q);
        glDeleteProgram(p);
        check(
            "deferred",
            glIsProgram(q) == 0 && glIsProgram(p) != 0 && output(p, c"paint") == 0,
        );

        // Two adjacent quads use the same matrix array, with different
        // translations and a different nonzero color element each time.
        glVertexAttrib4f(4, 0.5, 0., 0., 1.);
        glVertexAttrib4f(5, 0., 1., 0., 1.);
        glVertexAttrib4f(6, 1., 0., 0., 1.);
        glVertexAttrib4f(7, 0., 1., 0., 1.);
        glVertexAttrib4f(auto as u32, 0., 0., 0., 1.);
        for x in [-0.5f32, 0.5] {
            if x < 0. {
                glVertexAttrib4d(1, x as f64, 0., 0., 1.);
                glVertexAttrib4Nubv(9, [255, 0, 0, 255].as_ptr());
                glVertexAttrib4f(10, 0., 0., 0., 0.);
            } else {
                glVertexAttrib4f(1, x, 0., 0., 1.);
                glVertexAttrib4f(9, 0., 0., 0., 1.);
                glVertexAttrib4sv(10, [0, 1, 0, 0].as_ptr());
            }
            glDrawArrays(5, 0, 4);
        }
        glDisableVertexAttribArray(0);
        glUseProgram(0);
        check("retired", glIsProgram(p) == 0 && glGetError() == 0);
        let (v, compiled) = stage(
            0x8b31,
            c"#version 330 compatibility\nvoid main(){gl_Position=vec4(1.0);}",
        );
        check("compatibility", compiled);
        let (f, _) = stage(
            0x8b30,
            cr#"#version 330 compatibility
layout(location=1) out vec4 colors[2];
layout(location=2) out vec4 result;
void main(){colors[0]=vec4(0.);colors[1]=vec4(1.);result=vec4(.5);}"#,
        );
        let bad = attached(v, f);
        check("overlap", !link(bad) && glGetError() == 0);
        glDeleteProgram(bad);
        glReadPixels(0, 0, 64, 64, RGBA, BYTE, pixels.as_mut_ptr().cast());
        let good = |p: &[[u8; 4]]| {
            p.iter().enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    }
            })
        };
        check("location_colors", good(pixels) && glGetError() == 0);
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
