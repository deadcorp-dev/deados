//! One-dimensional texture storage, framebuffer copies and shader sampling.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const RGBA: u32 = 0x1908;
const UBYTE: u32 = 0x1401;

#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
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
            stencil_bits: 8,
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

        const LINE: u32 = 0xde0;
        const PLANE: u32 = 0xde1;
        const FB: u32 = 0x8d40;
        const COLOR: u32 = 0x8ce0;
        const RGBA8: u32 = 0x8058;
        const R: [u8; 4] = [255, 0, 0, 255];
        const G: [u8; 4] = [0, 255, 0, 255];
        const B: [u8; 4] = [0, 0, 255, 255];
        const Y: [u8; 4] = [255, 255, 0, 255];
        let value = |key| {
            let mut n = -1;
            glGetIntegerv(key, &mut n);
            n as u32
        };
        let bindings = || [value(0x8068), value(0x8069)];
        let level = |n, key| {
            let mut v = -1;
            glGetTexLevelParameteriv(LINE, n, key, &mut v);
            v
        };
        let image = |n| {
            let mut p = [[0u8; 4]; 16];
            if (0..=16).contains(&level(n, 0x1000)) {
                glGetTexImage(LINE, n, RGBA, UBYTE, p.as_mut_ptr().cast());
            }
            p
        };
        let mut ids = [0; 5];
        glGenTextures(5, ids.as_mut_ptr());
        let [first, plane, immutable, copy, attached] = ids;
        glBindTexture(PLANE, plane);
        glBindTexture(LINE, first);
        check(
            "line_bind",
            bindings() == [first, plane] && glIsTexture(first) == 1 && glGetError() == 0,
        );

        proc!(glActiveTexture, (u32));
        proc!(glBindTextureUnit, (u32, u32));
        proc!(glCreateTextures, (u32, i32, *mut u32));
        proc!(glTextureStorage1D, (u32, i32, u32, i32));
        proc!(glTexStorage1D, (u32, i32, u32, i32));
        proc!(
            glTextureSubImage1D,
            (u32, i32, i32, i32, u32, u32, *const u8)
        );
        proc!(
            glTextureSubImage2D,
            (u32, i32, i32, i32, i32, i32, u32, u32, *const u8)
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
        proc!(glGenerateTextureMipmap, (u32));
        proc!(glGenerateMipmap, (u32));
        proc!(glCopyTextureSubImage1D, (u32, i32, i32, i32, i32, i32));
        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glFramebufferTexture1D, (u32, u32, u32, u32, i32));
        proc!(glCheckFramebufferStatus,(u32)->u32);
        let filter = |target| {
            glTexParameteri(target, 0x2801, 0x2600);
            glTexParameteri(target, 0x2800, 0x2600);
        };
        let row = |colors: &[[u8; 4]]| {
            glTexImage1D(
                LINE,
                0,
                RGBA8 as i32,
                colors.len() as i32,
                0,
                RGBA,
                UBYTE,
                colors.as_ptr().cast(),
            );
        };
        filter(LINE);
        filter(PLANE);
        row(&[R, G, B, Y]);
        glTexImage2D(PLANE, 0, RGBA8 as i32, 1, 1, 0, RGBA, UBYTE, B.as_ptr());
        check(
            "line_size",
            level(0, 0x1000) == 4 && level(0, 0x1001) == 1 && glGetError() == 0,
        );
        check(
            "line_contents",
            image(0)[..4] == [R, G, B, Y] && glGetError() == 0,
        );
        glBindTexture(PLANE, first);
        check(
            "line_wrong_bind",
            glGetError() == 0x502 && bindings() == [first, plane],
        );
        glTexImage1D(PLANE, 0, RGBA8 as i32, 1, 0, RGBA, UBYTE, Y.as_ptr());
        check("line_wrong_image", glGetError() == 0x500);
        glTexSubImage2D(LINE, 0, 0, 0, 1, 1, RGBA, UBYTE, Y.as_ptr());
        check("line_wrong_sub", glGetError() == 0x500);
        glTexSubImage1D(LINE, 0, 3, 2, RGBA, UBYTE, [Y, G].as_ptr().cast());
        check(
            "line_overrun",
            glGetError() == 0x501 && image(0)[..4] == [R, G, B, Y],
        );
        glTexSubImage1D(LINE, 0, 1, 2, RGBA, UBYTE, [R, G].as_ptr().cast());
        glTexSubImage1D(LINE, 0, 3, 1, RGBA, UBYTE, G.as_ptr());
        check(
            "line_update",
            image(0)[..4] == [R, R, G, G] && glGetError() == 0,
        );
        glGenerateMipmap(LINE);
        check(
            "line_mip",
            level(1, 0x1000) == 2
                && level(2, 0x1000) == 1
                && image(1)[..2] == [R, G]
                && glGetError() == 0,
        );
        glTexParameteri(LINE, 0x2801, 0x2700);
        glTexEnvi(0x2300, 0x2200, 0x1e01);
        let draw = |vary_t: bool| {
            glBegin(7);
            for (u, v) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)] {
                if vary_t {
                    glTexCoord2f(u, 8192. * v);
                } else {
                    glTexCoord1f(u);
                }
                glVertex2f(2. * u - 1., 2. * v - 1.);
            }
            glEnd();
        };
        let exact = |palette: [[u8; 4]; 4]| {
            static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
            let out = &mut *(&raw mut FRAME);
            glReadPixels(0, 0, 64, 64, RGBA, UBYTE, out.as_mut_ptr().cast());
            out.iter()
                .enumerate()
                .all(|(i, p)| *p == palette[(i % 64) / 16])
        };
        glClearColor(0., 0., 0., 1.);
        glClear(0x4000);
        glEnable(LINE);
        draw(true);
        check(
            "line_s_only",
            glIsEnabled(LINE) != 0 && value(LINE) == 1 && exact([R, R, G, G]) && glGetError() == 0,
        );
        glEnable(PLANE);
        draw(false);
        check(
            "line_priority",
            glIsEnabled(LINE) != 0 && exact([B; 4]) && glGetError() == 0,
        );
        glDisable(PLANE);
        draw(false);
        check("line_restore", exact([R, R, G, G]) && glGetError() == 0);
        glDisable(LINE);

        let mut named = 0;
        glCreateTextures(LINE, 1, &mut named);
        glTextureStorage1D(named, 3, RGBA8, 4);
        glTextureSubImage1D(named, 0, 0, 4, RGBA, UBYTE, [B, B, Y, Y].as_ptr().cast());
        glGenerateTextureMipmap(named);
        let mut out = [[0u8; 4]; 4];
        glGetTextureSubImage(
            named,
            1,
            0,
            0,
            0,
            2,
            1,
            1,
            RGBA,
            UBYTE,
            8,
            out.as_mut_ptr().cast(),
        );
        check(
            "line_named",
            named != 0 && bindings() == [first, plane] && out[..2] == [B, Y] && glGetError() == 0,
        );
        glGetTextureSubImage(
            named,
            0,
            0,
            0,
            0,
            1,
            0,
            1,
            RGBA,
            UBYTE,
            16,
            out.as_mut_ptr().cast(),
        );
        check("line_height", glGetError() == 0x501);
        glTextureSubImage2D(named, 0, 0, 0, 1, 1, RGBA, UBYTE, R.as_ptr());
        let error = glGetError();
        check(
            if error == 0x500 {
                "line_wrong_named_enum"
            } else {
                "line_wrong_named"
            },
            matches!(error, 0x500 | 0x502),
        );
        glTextureSubImage1D(plane, 0, 0, 1, RGBA, UBYTE, R.as_ptr());
        let error = glGetError();
        check(
            if error == 0x500 {
                "line_wrong_plane_enum"
            } else {
                "line_wrong_plane"
            },
            matches!(error, 0x500 | 0x502),
        );
        glBindTextureUnit(1, named);
        glActiveTexture(0x84c1);
        check(
            "line_unit",
            bindings() == [named, 0] && image(0)[..4] == [B, B, Y, Y] && glGetError() == 0,
        );
        glBindTextureUnit(1, plane);
        check(
            "line_multi",
            bindings() == [named, plane] && glGetError() == 0,
        );
        glBindTextureUnit(1, 0);
        check("line_unbind", bindings() == [0, 0] && glGetError() == 0);
        glActiveTexture(0x84c0);
        glBindTexture(LINE, immutable);
        glTexStorage1D(LINE, 2, RGBA8, 2);
        let mut frozen = 0;
        glGetTexParameteriv(LINE, 0x912f, &mut frozen);
        check(
            "line_storage",
            frozen == 1 && level(1, 0x1000) == 1 && glGetError() == 0,
        );
        row(&[Y]);
        check(
            "line_frozen",
            glGetError() == 0x502 && level(0, 0x1000) == 2,
        );
        glBindTexture(LINE, attached);
        row(&[R, G, B, Y]);
        let mut fb = 0;
        glGenFramebuffers(1, &mut fb);
        glBindFramebuffer(FB, fb);
        glFramebufferTexture1D(FB, COLOR, LINE, attached, 0);
        check(
            "line_attachment",
            glCheckFramebufferStatus(FB) == 0x8cd5 && glGetError() == 0,
        );
        glBindTexture(LINE, copy);
        glCopyTexImage1D(LINE, 0, RGBA8, 0, 0, 4, 0);
        check(
            "line_copy",
            image(0)[..4] == [R, G, B, Y] && glGetError() == 0,
        );
        glCopyTexSubImage1D(LINE, 0, 0, 2, 0, 2);
        glCopyTextureSubImage1D(immutable, 0, 0, 0, 0, 2);
        check(
            "line_patch",
            image(0)[..4] == [B, Y, B, Y] && glGetError() == 0,
        );
        glBindTexture(LINE, immutable);
        check(
            "line_copy_named",
            image(0)[..2] == [R, G] && glGetError() == 0,
        );
        glBindFramebuffer(FB, 0);
        glDeleteFramebuffers(1, &fb);

        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glGetShaderiv, (u32, u32, *mut i32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glLinkProgram, (u32));
        proc!(glUseProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
        proc!(glEnableVertexAttribArray, (u32));
        proc!(glDisableVertexAttribArray, (u32));
        proc!(glDeleteShader, (u32));
        proc!(glDeleteProgram, (u32));
        let shader = |kind, src: &core::ffi::CStr| {
            let id = glCreateShader(kind);
            glShaderSource(id, 1, &src.as_ptr().cast(), null());
            glCompileShader(id);
            let mut ok = 0;
            glGetShaderiv(id, 0x8b81, &mut ok);
            (id, ok != 0)
        };
        let (vs, v) = shader(
            0x8b31,
            cr#"#version 330 core
layout(location=0) in vec2 pos;
out float s;
void main(){s=pos.x*.5+.5; gl_Position=vec4(pos,0.,1.);}"#,
        );
        let (fs, f) = shader(
            0x8b30,
            cr#"#version 330 core
uniform sampler1D strip;
in float s;
out vec4 color;
void main(){color=texture(strip,s);}"#,
        );
        let program = glCreateProgram();
        glAttachShader(program, vs);
        glAttachShader(program, fs);
        glLinkProgram(program);
        let mut linked = 0;
        glGetProgramiv(program, 0x8b82, &mut linked);
        check("line_shader", v && f && linked == 1 && glGetError() == 0);
        glDeleteShader(vs);
        glDeleteShader(fs);
        glUseProgram(program);
        let corners = [-1f32, -1., 1., -1., -1., 1., 1., 1.];
        glVertexAttribPointer(0, 2, 0x1406, 0, 0, corners.as_ptr().cast());
        glEnableVertexAttribArray(0);
        glBindTexture(LINE, named);
        filter(LINE);
        glEnable(PLANE);
        glDrawArrays(5, 0, 4);
        check("line_glsl", exact([B, B, Y, Y]) && glGetError() == 0);
        glDisable(PLANE);
        glDisableVertexAttribArray(0);
        glUseProgram(0);
        glDeleteProgram(program);
        glDeleteTextures(1, &named);
        check(
            "line_delete",
            bindings() == [0, plane] && glIsTexture(named) == 0 && glGetError() == 0,
        );

        // A list records the framebuffer address. Replaying it must
        // read the new colors and use the current 1D binding.
        let list = glGenLists(1);
        glNewList(list, 0x1300);
        glCopyTexImage1D(LINE, 0, RGBA8, 31, 11, 2, 0);
        glEndList();
        glBindTexture(LINE, first);
        glEnable(LINE);
        draw(false);
        glBindTexture(LINE, copy);
        filter(LINE);
        glCallList(list);
        glDeleteLists(list, 1);
        glClear(0x4000);
        draw(true);
        glDisable(LINE);
        glDeleteTextures(5, ids.as_ptr());
        check(
            "line_colors",
            exact([R, R, G, G]) && bindings() == [0, 0] && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(600);
        check(
            "line_front",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff00,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
