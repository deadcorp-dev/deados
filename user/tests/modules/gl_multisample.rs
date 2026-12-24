//! Multisample storage, rasterization, resolves and shader sample reads.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const RB: u32 = 0x8d41;
const FB: u32 = 0x8d40;
const BOTH: u32 = 0x821a;
const READ: u32 = 0x8ca8;
const DRAW: u32 = 0x8ca9;
const COLOR: u32 = 0x8ce0;
const RGBA8: u32 = 0x8058;
const MS: u32 = 0x9100;
const MASK: u32 = 0x8e51;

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
        glViewport(0, 0, 8, 8);
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(glGenFramebuffers, (i32, *mut u32));
        proc!(glDeleteFramebuffers, (i32, *const u32));
        proc!(glBindFramebuffer, (u32, u32));
        proc!(glCheckFramebufferStatus,(u32)->u32);
        proc!(glGenRenderbuffers, (i32, *mut u32));
        proc!(glDeleteRenderbuffers, (i32, *const u32));
        proc!(glBindRenderbuffer, (u32, u32));
        proc!(glRenderbufferStorage, (u32, u32, i32, i32));
        proc!(glRenderbufferStorageMultisample, (u32, i32, u32, i32, i32));
        proc!(glGetRenderbufferParameteriv, (u32, u32, *mut i32));
        proc!(glFramebufferRenderbuffer, (u32, u32, u32, u32));
        proc!(
            glBlitFramebuffer,
            (i32, i32, i32, i32, i32, i32, i32, i32, u32, u32)
        );
        proc!(glSampleCoverage, (f32, u8));

        let state = |name| {
            let mut v = -1;
            glGetIntegerv(name, &mut v);
            v
        };
        let samples = || {
            let mut v = -1;
            glGetRenderbufferParameteriv(RB, 0x8cab, &mut v);
            v
        };
        let max = state(0x8d57);
        check(
            "ms_default",
            max >= 4 && glIsEnabled(0x809d) != 0 && glGetError() == 0,
        );
        let mut frames = [0; 2];
        let mut buffers = [0; 3];
        glGenFramebuffers(2, frames.as_mut_ptr());
        glGenRenderbuffers(3, buffers.as_mut_ptr());
        let [source, dest] = frames;
        glBindFramebuffer(FB, dest);
        glBindRenderbuffer(RB, buffers[2]);
        glRenderbufferStorage(RB, RGBA8, 8, 8);
        glFramebufferRenderbuffer(FB, COLOR, RB, buffers[2]);
        check(
            "ms_destination",
            samples() == 0 && glCheckFramebufferStatus(FB) == 0x8cd5,
        );
        glBindFramebuffer(FB, source);
        glBindRenderbuffer(RB, buffers[0]);
        glRenderbufferStorageMultisample(RB, 4, RGBA8, 8, 8);
        glFramebufferRenderbuffer(FB, COLOR, RB, buffers[0]);
        check(
            "ms_samples",
            samples() == 4 && state(0x80a8) == 1 && state(0x80a9) == 4 && glGetError() == 0,
        );
        glRenderbufferStorageMultisample(RB, -1, RGBA8, 1, 1);
        check("ms_negative", glGetError() == 0x501 && samples() == 4);
        glRenderbufferStorageMultisample(RB, max + 1, RGBA8, 1, 1);
        // GL 3.0 specifies INVALID_VALUE above MAX_SAMPLES. GL 4.6
        // specifies INVALID_OPERATION above the per-format maximum.
        let overflow = glGetError();
        let version = glGetString(0x1f02);
        let modern = !version.is_null() && *version == b'4' && *version.add(2) >= b'6';
        let expected = if modern { 0x502 } else { 0x501 };
        check("ms_overflow", overflow == expected && samples() == 4);
        glBindRenderbuffer(RB, buffers[1]);
        glRenderbufferStorage(RB, 0x88f0, 8, 8);
        glFramebufferRenderbuffer(FB, BOTH, RB, buffers[1]);
        check("ms_incomplete", glCheckFramebufferStatus(FB) == 0x8d56);
        glClear(0x4000);
        check("ms_bad_clear", glGetError() == 0x506);
        glRenderbufferStorageMultisample(RB, 4, 0x88f0, 8, 8);
        check(
            "ms_complete",
            glCheckFramebufferStatus(FB) == 0x8cd5 && glGetError() == 0,
        );
        glClearColor(0., 0., 0., 0.);
        glClear(0x4500);
        let read = |x| {
            let mut p = [42; 4];
            glReadPixels(x, 3, 1, 1, 0x1908, 0x1401, p.as_mut_ptr());
            p
        };
        check("ms_read_error", read(3) == [42; 4] && glGetError() == 0x502);
        glDisable(0xbd0);
        glEnable(0xb71);
        let rect = |right, z| {
            glBegin(6);
            glVertex3f(-1., -1., z);
            glVertex3f(right, -1., z);
            glVertex3f(right, 1., z);
            glVertex3f(-1., 1., z);
            glEnd();
        };
        glColor4f(1., 0., 0., 1.);
        rect(0.125, -0.5);
        glColor4f(0., 0., 1., 1.);
        rect(1., 0.5);
        glBindFramebuffer(DRAW, dest);
        check(
            "ms_bindings",
            state(0x80a8) == 0 && state(0x80a9) == 0 && glGetError() == 0,
        );
        glBlitFramebuffer(0, 0, 8, 8, 0, 0, 4, 8, 0x4000, 0x2600);
        check("ms_scale_error", glGetError() == 0x502);
        let resolve = || {
            glBindFramebuffer(DRAW, dest);
            glBlitFramebuffer(0, 0, 8, 8, 0, 0, 8, 8, 0x4000, 0x2600);
            glBindFramebuffer(READ, dest);
        };
        resolve();
        let half = |v: u8| v == 127 || v == 128;
        let edge = read(4);
        check(
            "ms_depth",
            read(3) == [255, 0, 0, 255] && read(5) == [0, 0, 255, 255] && glGetError() == 0,
        );
        check(
            "ms_edge",
            half(edge[0]) && edge[1] == 0 && half(edge[2]) && edge[3] == 255,
        );
        glBindFramebuffer(FB, source);
        glDisable(0xb71);
        glEnable(0x80a0);
        glClear(0x4000);
        glSampleCoverage(0.5, 0);
        glColor4f(0., 1., 0., 1.);
        rect(1., 0.);
        glSampleCoverage(0.5, 1);
        glColor4f(0., 0., 1., 1.);
        rect(1., 0.);
        resolve();
        let split = read(3);
        check(
            "ms_invert",
            state(0x80ab) == 1
                && split[0] == 0
                && half(split[1])
                && half(split[2])
                && split[3] == 255
                && glGetError() == 0,
        );
        glBindFramebuffer(FB, source);
        glSampleCoverage(0., 0);
        glDisable(0x809d);
        glColor4f(1., 0., 1., 1.);
        rect(1., 0.);
        resolve();
        check(
            "ms_disabled",
            read(3) == [255, 0, 255, 255] && glGetError() == 0,
        );
        proc!(glSampleMaski, (u32, u32));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glGetMultisamplefv, (u32, u32, *mut f32));
        proc!(glTexImage2DMultisample, (u32, i32, u32, i32, i32, u8));
        proc!(glFramebufferTexture2D, (u32, u32, u32, u32, i32));
        proc!(glActiveTexture, (u32));
        glEnable(0x809d);
        glDisable(0x80a0);
        glBindFramebuffer(FB, source);
        let mask = || {
            let mut v = 0;
            glGetIntegeri_v(0x8e52, 0, &mut v);
            v as u32
        };
        let words = state(0x8e59);
        check(
            "ms_mask_default",
            words > 0 && glIsEnabled(MASK) == 0 && mask() == u32::MAX,
        );
        glSampleMaski(words as u32, 0);
        check("ms_mask_index", glGetError() == 0x501 && mask() == u32::MAX);
        let mut positions = [[0.; 2]; 4];
        for (i, p) in positions.iter_mut().enumerate() {
            glGetMultisamplefv(0x8e50, i as u32, p.as_mut_ptr());
        }
        check(
            "ms_positions",
            positions.iter().enumerate().all(|(i, p)| {
                !positions[..i].contains(p) && p.iter().all(|x| (0.0..=1.0).contains(x))
            }) && glGetError() == 0,
        );
        glGetMultisamplefv(0x8e50, 4, positions[0].as_mut_ptr());
        check("ms_position_index", glGetError() == 0x501);
        glGetMultisamplefv(MASK, 0, positions[0].as_mut_ptr());
        check("ms_position_pname", glGetError() == 0x500);

        let mut names = [0; 3];
        glGenTextures(3, names.as_mut_ptr());
        let [ordinary, color, depth] = names;
        glActiveTexture(0x84c1);
        glBindTexture(0xde1, ordinary);
        glBindTexture(MS, color);
        check(
            "ms_independent_bindings",
            state(0x8069) == ordinary as i32 && state(0x9104) == color as i32,
        );
        glBindTexture(0xde1, color);
        check(
            "ms_bound_target",
            glGetError() == 0x502 && state(0x8069) == ordinary as i32,
        );
        let level = |key| {
            let mut v = -1;
            glGetTexLevelParameteriv(MS, 0, key, &mut v);
            v
        };
        glTexImage2DMultisample(MS, 4, RGBA8, 8, 8, 0);
        check(
            "ms_texture",
            state(0x910e) >= 4 && level(0x9106) == 4 && level(0x9107) == 0 && glGetError() == 0,
        );
        glFramebufferTexture2D(FB, COLOR, MS, color, 0);
        check(
            "ms_variable_locations",
            glCheckFramebufferStatus(FB) == 0x8d56,
        );
        glTexImage2DMultisample(MS, 4, RGBA8, 8, 8, 1);
        check(
            "ms_redefine",
            glCheckFramebufferStatus(FB) == 0x8cd5 && level(0x9107) == 1,
        );
        glTexImage2DMultisample(MS, 4, RGBA8, -1, 8, 0);
        check(
            "ms_bad_extent",
            glGetError() == 0x501 && level(0x1000) == 8 && level(0x9107) == 1,
        );
        glTexParameteri(MS, 0x2801, 0x2600);
        check("ms_no_filter", glGetError() == 0x500);
        glTexImage2DMultisample(MS, 0, RGBA8, 8, 8, 1);
        check(
            "ms_zero_samples",
            glGetError() == 0x501 && level(0x9106) == 4,
        );
        glActiveTexture(0x84c2);
        check("ms_units", state(0x9104) == 0);
        glBindTexture(MS, depth);
        glTexImage2DMultisample(MS, 4, 0x88f0, 8, 8, 1);
        glFramebufferTexture2D(FB, BOTH, MS, depth, 0);
        check(
            "ms_depth_texture",
            state(0x910f) >= 4 && glCheckFramebufferStatus(FB) == 0x8cd5 && glGetError() == 0,
        );
        glEnable(MASK);
        glEnable(0xb71);
        glSampleMaski(0, 0);
        glClear(0x4500);
        glSampleMaski(0, 0x80000005);
        check(
            "ms_mask_bits",
            mask() == 0x80000005 && glIsEnabled(MASK) != 0,
        );
        glColor4f(1., 0., 0., 1.);
        rect(1., -0.5);
        glSampleMaski(0, 0x0a);
        glColor4f(0., 0., 1., 1.);
        rect(1., 0.5);
        resolve();
        let split = read(3);
        check(
            "ms_mask_resolve",
            half(split[0])
                && split[1] == 0
                && half(split[2])
                && split[3] == 255
                && glGetError() == 0,
        );
        glDisable(MASK);
        glDisable(0xb71);

        proc!(glCreateShader,(u32)->u32);
        proc!(glShaderSource, (u32, i32, *const *const u8, *const i32));
        proc!(glCompileShader, (u32));
        proc!(glDeleteShader, (u32));
        proc!(glCreateProgram,()->u32);
        proc!(glAttachShader, (u32, u32));
        proc!(glLinkProgram, (u32));
        proc!(glGetProgramiv, (u32, u32, *mut i32));
        proc!(glUseProgram, (u32));
        proc!(glDeleteProgram, (u32));
        proc!(glGetUniformLocation,(u32,*const u8)->i32);
        proc!(glUniform1i, (i32, i32));
        let program = glCreateProgram();
        for (kind, src) in [
            (
                0x8b31,
                c"#version 150\nvoid main(){
                float x = gl_VertexID == 1 ? 3.0 : -1.0;
                float y = gl_VertexID == 2 ? 3.0 : -1.0;
                gl_Position = vec4(x,y,0.0,1.0);
            }",
            ),
            (
                0x8b30,
                c"#version 150\nuniform sampler2DMS colors;
                uniform sampler2DMS depths;
                uniform int sampleNumber;
                out vec4 result;
                void main(){
                    ivec2 p = ivec2(gl_FragCoord.xy);
                    ivec2 size = textureSize(colors);
                    vec4 c = texelFetch(colors,p,sampleNumber);
                    float z = texelFetch(depths,p,sampleNumber).r;
                    result = vec4(c.r, z, c.b, float(size.x + size.y)/16.0);
                }",
            ),
        ] {
            let shader = glCreateShader(kind);
            glShaderSource(shader, 1, &src.as_ptr().cast(), null());
            glCompileShader(shader);
            glAttachShader(program, shader);
            glDeleteShader(shader);
        }
        glLinkProgram(program);
        let mut linked = 0;
        glGetProgramiv(program, 0x8b82, &mut linked);
        check("ms_shader", linked == 1);
        if linked == 1 {
            glUseProgram(program);
            let loc = |s: &core::ffi::CStr| glGetUniformLocation(program, s.as_ptr().cast());
            glUniform1i(loc(c"colors"), 1);
            glUniform1i(loc(c"depths"), 2);
            let index = loc(c"sampleNumber");
            check("ms_uniforms", index >= 0 && glGetError() == 0);
            for (i, label) in ["ms_fetch0", "ms_fetch1", "ms_fetch2", "ms_fetch3"]
                .iter()
                .enumerate()
            {
                glUniform1i(index, i as i32);
                glDrawArrays(4, 0, 3);
                let expected = if i % 2 == 0 {
                    [255, 64, 0, 255]
                } else {
                    [0, 191, 255, 255]
                };
                check(
                    label,
                    read(0) == expected && read(7) == expected && glGetError() == 0,
                );
            }
            glUseProgram(0);
        }
        glDeleteProgram(program);
        glBindFramebuffer(FB, source);
        glDeleteTextures(3, names.as_ptr());
        check(
            "ms_delete_textures",
            state(0x9104) == 0 && glCheckFramebufferStatus(FB) == 0x8cd7 && glGetError() == 0,
        );
        glActiveTexture(0x84c1);
        check("ms_delete_units", state(0x9104) == 0 && state(0x8069) == 0);
        glActiveTexture(0x84c0);
        glBindFramebuffer(FB, 0);
        glDeleteFramebuffers(2, frames.as_ptr());
        glDeleteRenderbuffers(3, buffers.as_ptr());
        check("ms_cleanup", state(0x8ca7) == 0 && glGetError() == 0);
        check("present", SwapBuffers(dc) != 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
