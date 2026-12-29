//! Attribute negotiation, share group lifetime and context-local GL state.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};

macro_rules! proc {
    ($check:ident, $name:ident, $($sig:tt)+) => {
        let address = wglGetProcAddress(concat!(stringify!($name), "\0").as_ptr());
        if address < 4 || address == usize::MAX {
            $check(stringify!($name), false);
            ExitProcess(253)
        }
        #[allow(non_snake_case)]
        let $name = core::mem::transmute::<usize, unsafe extern "system" fn $($sig)+>(address);
    }
}

#[path = "gl_context/formats.rs"]
mod formats;

unsafe fn length(names: *const u8) -> usize {
    let mut n = 0;
    while unsafe { names.add(n).read_volatile() } != 0 {
        n += 1;
    }
    n
}

unsafe fn contains(names: *const u8, name: &[u8]) -> bool {
    if names.is_null() {
        return false;
    }
    unsafe { core::slice::from_raw_parts(names, length(names)) }
        .split(|b| *b == b' ')
        .any(|v| v == name)
}

unsafe fn image(color: [u8; 4]) {
    unsafe {
        glTexParameteri(0xde1, 0x2801, 0x2600);
        glTexParameteri(0xde1, 0x2800, 0x2600);
        glTexImage2D(0xde1, 0, 0x1908, 1, 1, 0, 0x1908, 0x1401, color.as_ptr());
    }
}

unsafe fn quad(left: f32, right: f32) {
    unsafe {
        glEnable(0xde1);
        glBegin(4);
        for [x, y] in [
            [left, -1.],
            [right, -1.],
            [left, 1.],
            [left, 1.],
            [right, -1.],
            [right, 1.],
        ] {
            glVertex3f(x, y, 0.);
        }
        glEnd();
    }
}

struct Worker {
    window: Handle,
    context: Handle,
    list: u32,
}

unsafe extern "system" fn worker(arg: *mut core::ffi::c_void) -> u32 {
    // The creator keeps this record and the window alive until thread exit.
    unsafe {
        let w = &*arg.cast::<Worker>();
        let dc = GetDC(w.window);
        let mut ok =
            !dc.is_null() && wglGetCurrentContext().is_null() && wglMakeCurrent(dc, w.context) != 0;
        if ok {
            ok = glIsList(w.list) == 1;
            glDeleteLists(w.list, 1);
            glFinish();
            ok &= glGetError() == 0 && wglMakeCurrent(null_mut(), null_mut()) != 0;
        }
        u32::from(ok && ReleaseDC(w.window, dc) != 0)
    }
}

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
        proc!(check, glGetStringi, (u32, u32) -> *const u8);
        let mut count = 0;
        glGetIntegerv(0x821d, &mut count);
        let names = glGetString(0x1f03);
        let all = !names.is_null()
            && count > 0
            && (0..count as u32).all(|i| {
                let p = glGetStringi(0x1f03, i);
                if p.is_null() {
                    return false;
                }
                let name = core::slice::from_raw_parts(p, length(p));
                !name.is_empty() && !name.contains(&b' ') && contains(names, name)
            });
        check("indexed_extensions", all && glGetError() == 0);
        let end = glGetStringi(0x1f03, count as u32);
        check("extension_end", end.is_null() && glGetError() == 0x501);
        let bad = glGetStringi(0x1f00, 0);
        check("extension_enum", bad.is_null() && glGetError() == 0x500);
        proc!(check, wglGetExtensionsStringARB, (Handle) -> *const u8);
        proc!(check, wglGetExtensionsStringEXT, () -> *const u8);
        proc!(check, wglCreateContextAttribsARB, (Handle, Handle, *const i32) -> Handle);
        let arb = wglGetExtensionsStringARB(dc);
        let ext = wglGetExtensionsStringEXT();
        check(
            "context_attribs",
            contains(arb, b"WGL_ARB_create_context")
                && contains(arb, b"WGL_ARB_extensions_string")
                && contains(ext, b"WGL_EXT_extensions_string"),
        );
        check(
            "pixel_format_extension",
            contains(arb, b"WGL_ARB_pixel_format"),
        );
        formats::verify(dc, i, &mut check);
        for (label, attrs, code) in [
            ("undefined_version", [0x2091, 99, 0, 0, 0], 0x2095),
            ("bad_minor", [0x2091, 3, 0x2092, 7, 0], 0x2095),
            ("forward_legacy", [0x2094, 2, 0, 0, 0], 0x2095),
            ("bad_profile", [0x2091, 4, 0x9126, 3, 0], 0x2096),
            ("bad_attribute", [0xdead, 0, 0, 0, 0], 87),
        ] {
            SetLastError(0);
            let bad = wglCreateContextAttribsARB(dc, ctx, attrs.as_ptr());
            check(
                label,
                bad.is_null()
                    && GetLastError() & 0xffff == code
                    && wglGetCurrentContext() == ctx
                    && wglGetCurrentDC() == dc,
            );
        }
        check(
            "bad_share",
            wglCreateContextAttribsARB(dc, 0xdeadusize as Handle, null()).is_null()
                && GetLastError() == 6,
        );
        check(
            "bad_dc",
            wglCreateContextAttribsARB(null_mut(), ctx, null()).is_null() && GetLastError() == 6,
        );
        let major = *glGetString(0x1f02) - b'0';
        for version in [3, 4] {
            let high = wglCreateContextAttribsARB(dc, null_mut(), [0x2091, version, 0].as_ptr());
            let ok = if i32::from(major) >= version {
                !high.is_null() && wglDeleteContext(high) != 0
            } else {
                high.is_null() && GetLastError() & 0xffff == 2000
            };
            check(if version == 3 { "version3" } else { "version4" }, ok);
        }
        check(
            "layer",
            wglCreateLayerContext(dc, 1).is_null() && GetLastError() == 87,
        );
        let sibling = wglCreateContextAttribsARB(dc, ctx, [0x2091, 2, 0x2092, 1, 0].as_ptr());
        check(
            "version21",
            !sibling.is_null() && wglGetCurrentContext() == ctx,
        );
        check("empty_repeat", wglShareLists(ctx, sibling) != 0);
        proc!(check, glGenBuffers, (i32, *mut u32));
        proc!(check, glBindBuffer, (u32, u32));
        proc!(check, glBufferData, (u32, isize, *const u8, u32));
        proc!(check, glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(check, glDeleteBuffers, (i32, *const u32));
        proc!(check, glIsBuffer,(u32)->u8);
        proc!(check, glGenVertexArrays, (i32, *mut u32));
        proc!(check, glBindVertexArray, (u32));
        proc!(check, glIsVertexArray,(u32)->u8);
        proc!(check, glGenFramebuffers, (i32, *mut u32));
        proc!(check, glBindFramebuffer, (u32, u32));
        proc!(check, glIsFramebuffer,(u32)->u8);
        proc!(check, glGenRenderbuffers, (i32, *mut u32));
        proc!(check, glBindRenderbuffer, (u32, u32));
        proc!(check, glIsRenderbuffer,(u32)->u8);
        proc!(check, glGenSamplers, (i32, *mut u32));
        proc!(check, glIsSampler,(u32)->u8);
        proc!(check, glFenceSync, (u32,u32) -> Handle);
        proc!(check, glIsSync, (Handle)->u8);
        proc!(check, glDeleteSync, (Handle));
        let (mut tex, mut buf, mut vao, mut fb, mut rb, mut sampler) = (0, 0, 0, 0, 0, 0);
        glGenTextures(1, &mut tex);
        glBindTexture(0xde1, tex);
        image([255, 0, 0, 255]);
        glGenBuffers(1, &mut buf);
        glBindBuffer(0x8892, buf);
        glBufferData(0x8892, 4, [2, 4, 6, 8].as_ptr(), 0x88e4);
        glGenVertexArrays(1, &mut vao);
        glBindVertexArray(vao);
        glGenFramebuffers(1, &mut fb);
        glBindFramebuffer(0x8d40, fb);
        glBindFramebuffer(0x8d40, 0);
        glGenRenderbuffers(1, &mut rb);
        glBindRenderbuffer(0x8d41, rb);
        glGenSamplers(1, &mut sampler);
        let list = glGenLists(1);
        check("empty_list", list != 0 && glIsList(list) == 1);
        glNewList(list, 0x1300);
        glColor3f(1., 1., 1.);
        glEndList();
        let fence = glFenceSync(0x9117, 0);
        glFinish();
        check(
            "created",
            glIsList(list) == 1
                && glIsVertexArray(vao) == 1
                && glIsFramebuffer(fb) == 1
                && !fence.is_null()
                && glGetError() == 0,
        );
        let mut job = Worker {
            window: w,
            context: sibling,
            list: glGenLists(1),
        };
        glFinish();
        let thread = CreateThread(
            null(),
            0,
            Some(worker),
            (&raw mut job).cast(),
            0,
            null_mut(),
        );
        if thread.is_null() || WaitForSingleObject(thread, 15000) != 0 {
            check("worker", false);
            ExitProcess(252);
        }
        let mut exit = 0;
        check(
            "worker",
            GetExitCodeThread(thread, &mut exit) != 0 && exit == 1 && CloseHandle(thread) != 0,
        );
        check(
            "thread_binding",
            wglGetCurrentContext() == ctx && glIsList(job.list) == 0 && glIsList(list) == 1,
        );
        glViewport(2, 3, 39, 38);
        glEnable(0xdead);
        check(
            "switch",
            wglMakeCurrent(dc, sibling) != 0 && glGetError() == 0,
        );
        let mut viewport = [0; 4];
        glGetIntegerv(0xba2, viewport.as_mut_ptr());
        check("initial", viewport == [0, 0, 64, 64]);
        check(
            "shared_names",
            glIsTexture(tex) == 1 && glIsList(list) == 1 && glIsBuffer(buf) == 1,
        );
        check(
            "shared_objects",
            glIsSync(fence) == 1 && glIsSampler(sampler) == 1 && glIsRenderbuffer(rb) == 1,
        );
        check(
            "local_objects",
            glIsVertexArray(vao) == 0 && glIsFramebuffer(fb) == 0 && glGetError() == 0,
        );
        let mut name = -1;
        glGetIntegerv(0x8069, &mut name);
        check("binding", name == 0);
        glBindBuffer(0x8892, buf);
        let mut data = [0; 4];
        glGetBufferSubData(0x8892, 0, 4, data.as_mut_ptr());
        check("shared_data", data == [2, 4, 6, 8] && glGetError() == 0);
        glDeleteBuffers(1, &buf);
        glDeleteTextures(1, &tex);
        check("deleted", glIsTexture(tex) == 0 && glIsBuffer(buf) == 0);
        glBindTexture(0xde1, tex);
        image([0, 255, 0, 255]);
        glFinish();
        check("new_generation", glIsTexture(tex) == 1 && glGetError() == 0);
        check(
            "back",
            wglMakeCurrent(dc, ctx) != 0 && glGetError() == 0x500,
        );
        glGetIntegerv(0xba2, viewport.as_mut_ptr());
        check(
            "restored",
            viewport == [2, 3, 39, 38] && glIsVertexArray(vao) == 1 && glIsFramebuffer(fb) == 1,
        );
        data.fill(0);
        glGetBufferSubData(0x8892, 0, 4, data.as_mut_ptr());
        check("held_buffer", data == [2, 4, 6, 8] && glGetError() == 0);
        glBindBuffer(0x8892, 0);
        glViewport(0, 0, 64, 64);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        quad(-1., 0.);
        check("first_draw", glGetError() == 0);
        check(
            "unbind",
            wglMakeCurrent(null_mut(), null_mut()) != 0
                && wglGetProcAddress(c"wglGetExtensionsStringARB".as_ptr().cast()) == 0,
        );
        let third = wglCreateContextAttribsARB(dc, sibling, null());
        check(
            "default",
            !third.is_null() && wglGetCurrentContext().is_null(),
        );
        let layer = wglCreateLayerContext(dc, 0);
        check("join", !layer.is_null() && wglShareLists(third, layer) != 0);
        SetLastError(0);
        check(
            "populated_repeat",
            wglShareLists(sibling, layer) == 0 && GetLastError() == 0xc00710dd,
        );
        check("share_self", wglShareLists(third, third) != 0);
        check(
            "bad_join",
            wglShareLists(third, null_mut()) == 0 && GetLastError() == 6,
        );
        check(
            "delete_parent",
            wglDeleteContext(ctx) != 0 && wglDeleteContext(sibling) != 0,
        );
        check(
            "survivor",
            wglMakeCurrent(dc, layer) != 0
                && glIsTexture(tex) == 1
                && glIsSync(fence) == 1
                && glIsList(list) == 1,
        );
        glColor3f(0., 0., 0.);
        glCallList(list);
        glBindTexture(0xde1, tex);
        quad(0., 1.);
        static mut PIXELS: [u8; 64 * 64 * 4] = [0; 64 * 64 * 4];
        let pixels = &mut *(&raw mut PIXELS);
        glReadPixels(0, 0, 64, 64, 0x1908, 0x1401, pixels.as_mut_ptr());
        check(
            "shared_draw",
            pixels.chunks_exact(4).enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    }
            }) && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(500);
        check(
            "front",
            GetPixel(dc, 10, 30) == 0xff && GetPixel(dc, 45, 30) == 0xff00,
        );
        glDeleteLists(list, 1);
        glDeleteSync(fence);
        glDeleteTextures(1, &tex);
        check(
            "cleanup",
            wglMakeCurrent(dc, third) != 0
                && glIsList(list) == 0
                && glIsSync(fence) == 0
                && glIsTexture(tex) == 0
                && glGetError() == 0,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0
                && wglDeleteContext(layer) != 0
                && wglDeleteContext(third) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
