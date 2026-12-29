//! GL 3.2 sync objects, context ownership and completion of queued work.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const COMPLETE: u32 = 0x9117;
const SIGNALED: i32 = 0x9119;
const ALREADY: u32 = 0x911a;
const SATISFIED: u32 = 0x911c;
const FAILED: u32 = 0x911d;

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
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(glGenQueries, (i32, *mut u32));
        proc!(glBeginQuery, (u32, u32));
        proc!(glEndQuery, (u32));
        proc!(glDeleteQueries, (i32, *const u32));
        proc!(glBeginConditionalRender, (u32, u32));
        proc!(glEndConditionalRender, ());
        proc!(glFenceSync, (u32, u32) -> Handle);
        proc!(glIsSync, (Handle) -> u8);
        proc!(glDeleteSync, (Handle));
        proc!(glClientWaitSync, (Handle, u32, u64) -> u32);
        proc!(glWaitSync, (Handle, u32, u64));
        proc!(glGetSynciv, (Handle, u32, i32, *mut i32, *mut i32));
        proc!(glGetInteger64v, (u32, *mut i64));
        check(
            "condition",
            glFenceSync(0, 0).is_null() && glGetError() == 0x500,
        );
        check(
            "flags",
            glFenceSync(COMPLETE, 1).is_null() && glGetError() == 0x501,
        );
        glDeleteSync(null_mut());
        check("null", glIsSync(null_mut()) == 0 && glGetError() == 0);
        let mut limit = -2;
        glGetInteger64v(0x9111, &mut limit);
        check("limit", limit != -2 && glGetError() == 0);
        let mut viewport = [-1; 5];
        glGetInteger64v(0xba2, viewport.as_mut_ptr());
        check("wide", viewport == [0, 0, 64, 64, -1] && glGetError() == 0);

        let mut query = 0;
        glGenQueries(1, &mut query);
        glEndConditionalRender();
        check("unmatched", glGetError() == 0x502);
        glBeginConditionalRender(0, 0x8e13);
        check("missing", glGetError() == 0x501);
        glBeginQuery(0x8914, query);
        glBeginConditionalRender(query, 0x8e13);
        check("active", glGetError() == 0x502);
        glEndQuery(0x8914);
        glBeginConditionalRender(query, 0);
        check("bad_mode", glGetError() == 0x500);
        glBeginConditionalRender(query, 0x8e17);
        check("inverted", glGetError() == 0);
        glEnable(0xb71);
        glClearColor(0., 0., 0., 1.);
        glClear(0x4100);
        // An immediate triangle selects the retained frame path before
        // the display list. Check its uncovered corner after both draws.
        glBegin(4);
        glColor3f(0., 1., 0.);
        glVertex3f(-1., -1., 0.5);
        glVertex3f(1., -1., 0.5);
        glVertex3f(-1., 1., 0.5);
        glEnd();
        glEndConditionalRender();
        glFlush();
        check("flush", glGetError() == 0);
        let list = glGenLists(1);
        glNewList(list, 0x1300);
        glBegin(4);
        glColor3f(1., 0., 0.);
        for [x, y] in [
            [-0.8, -0.8],
            [0.8, -0.8],
            [0.8, 0.8],
            [-0.8, -0.8],
            [0.8, 0.8],
            [-0.8, 0.8],
        ] {
            glVertex3f(x, y, 0.);
        }
        glEnd();
        glEndList();
        glCallList(list);
        let fence = glFenceSync(COMPLETE, 0);
        check(
            "fence",
            !fence.is_null() && glIsSync(fence) == 1 && glGetError() == 0,
        );
        let result = glClientWaitSync(fence, 1, 5_000_000_000);
        check(
            "wait",
            matches!(result, ALREADY | SATISFIED) && glGetError() == 0,
        );
        check(
            "poll",
            glClientWaitSync(fence, 0, 0) == ALREADY && glGetError() == 0,
        );
        glWaitSync(fence, 0, u64::MAX);
        check("server", glGetError() == 0);
        glBeginConditionalRender(query, 0x8e13);
        check("predicate", glGetError() == 0);
        glBeginConditionalRender(query, 0x8e17);
        check("nested", glGetError() == 0x502);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4100);
        glCallList(list);
        glBegin(4);
        glColor3f(0., 0., 1.);
        glVertex3f(-1., -1., -0.5);
        glVertex3f(1., -1., -0.5);
        glVertex3f(-1., 1., -0.5);
        glEnd();
        glEndConditionalRender();
        glDeleteQueries(1, &query);
        check("discard", glGetError() == 0);
        // Keep the queued color intact. On VirGL the two draws and two
        // depth clears must reach four separate submissions.
        glClear(0x100);
        glFinish();
        check("finish", glGetError() == 0);
        glClear(0x100);
        let mut pixel = [0; 4];
        glReadPixels(32, 24, 1, 1, 0x1908, 0x1401, pixel.as_mut_ptr());
        check("draw", pixel[..3] == [255, 0, 0] && glGetError() == 0);
        glReadPixels(3, 3, 1, 1, 0x1908, 0x1401, pixel.as_mut_ptr());
        check("background", pixel[..3] == [0, 255, 0] && glGetError() == 0);
        glDeleteLists(list, 1);
        for (label, pname, expected) in [
            ("type", 0x9112, 0x9116),
            ("condition_value", 0x9113, COMPLETE as i32),
            ("status", 0x9114, SIGNALED),
            ("flags_value", 0x9115, 0),
        ] {
            let mut n = -1;
            let mut values = [-1; 2];
            glGetSynciv(fence, pname, 2, &mut n, values.as_mut_ptr());
            check(
                label,
                n == 1 && values == [expected, -1] && glGetError() == 0,
            );
        }
        let (mut n, mut value) = (-1, -1);
        glGetSynciv(fence, 0x9114, 0, &mut n, &mut value);
        check("empty", n == 0 && value == -1 && glGetError() == 0);
        glGetSynciv(fence, 0x9114, 1, null_mut(), &mut value);
        check("optional", value == SIGNALED && glGetError() == 0);
        (n, value) = (-1, -1);
        glGetSynciv(fence, 0, 1, &mut n, &mut value);
        check("property", glGetError() == 0x500 && n == -1 && value == -1);
        check(
            "bad_client",
            glClientWaitSync(fence, 2, 0) == FAILED && glGetError() == 0x501,
        );
        glWaitSync(fence, 1, u64::MAX);
        check("bad_server", glGetError() == 0x501);
        glWaitSync(fence, 0, 0);
        check("timeout", glGetError() == 0x501);
        let second = wglCreateContext(dc);
        if !second.is_null() && wglMakeCurrent(dc, second) != 0 {
            check("isolated", glIsSync(fence) == 0 && glGetError() == 0);
            let other = glFenceSync(COMPLETE, 0);
            check(
                "second",
                !other.is_null() && glIsSync(other) == 1 && glGetError() == 0,
            );
            check(
                "restore",
                wglMakeCurrent(dc, ctx) != 0 && glIsSync(fence) == 1,
            );
            check("other_release", wglDeleteContext(second) != 0);
        } else {
            check("second", false);
        }
        glDeleteSync(fence);
        check("deleted", glIsSync(fence) == 0 && glGetError() == 0);
        check(
            "stale",
            glClientWaitSync(fence, 0, 0) == FAILED && glGetError() == 0x501,
        );
        glGetSynciv(fence, 0x9114, 1, &mut n, &mut value);
        check("stale_get", glGetError() == 0x501 && n == -1 && value == -1);
        glDeleteSync(fence);
        check("double_delete", glGetError() == 0x501);
        check("present", SwapBuffers(dc) != 0);
        Sleep(500);
        // GDI uses a top-left origin. The green corner is bottom-left.
        check(
            "front",
            GetPixel(dc, 32, 39) == 0xff
                && GetPixel(dc, 3, 60) == 0xff00
                && GetPixel(dc, 60, 3) == 0,
        );
        check("hide", ShowWindow(w, 0) != 0);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        check("hidden", SwapBuffers(dc) != 0 && glGetError() == 0);
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
