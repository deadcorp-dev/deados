//! OpenGL immutable storage, direct state access and mapped draws.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const PACK: u32 = 0x88eb;
const RGBA: u32 = 0x1908;
const UBYTE: u32 = 0x1401;

unsafe fn integer(name: u32) -> i32 {
    let mut value = -1;
    unsafe { glGetIntegerv(name, &mut value) };
    value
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
        macro_rules! proc {
            ($name:ident, $($sig:tt)+)=>{
                let address=wglGetProcAddress(concat!(stringify!($name),"\0").as_ptr());
                if address<4||address==usize::MAX{check(stringify!($name),false);ExitProcess(253)}
                #[allow(non_snake_case)]
                let $name=core::mem::transmute::<usize,unsafe extern "system" fn $($sig)+>(address);
            }
        }
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        proc!(glBufferStorage, (u32, isize, *const u8, u32));
        proc!(glNamedBufferStorage, (u32, isize, *const u8, u32));
        proc!(glCreateBuffers, (i32, *mut u32));
        proc!(glIsBuffer,(u32)->u8);
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glNamedBufferData, (u32, isize, *const u8, u32));
        proc!(glBufferSubData, (u32, isize, isize, *const u8));
        proc!(glNamedBufferSubData, (u32, isize, isize, *const u8));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glGetNamedBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glCopyNamedBufferSubData, (u32, u32, isize, isize, isize));
        proc!(glGetBufferParameteriv, (u32, u32, *mut i32));
        proc!(glGetNamedBufferParameteriv, (u32, u32, *mut i32));
        proc!(glGetBufferParameteri64v, (u32, u32, *mut i64));
        proc!(glGetNamedBufferParameteri64v, (u32, u32, *mut i64));
        proc!(glGetNamedBufferPointerv, (u32, u32, *mut *mut u8));
        proc!(glMapBufferRange,(u32,isize,isize,u32)->*mut u8);
        proc!(glMapNamedBufferRange,(u32,isize,isize,u32)->*mut u8);
        proc!(glMapNamedBuffer,(u32,u32)->*mut u8);
        proc!(glFlushMappedNamedBufferRange, (u32, isize, isize));
        proc!(glUnmapNamedBuffer,(u32)->u8);
        proc!(glUnmapBuffer,(u32)->u8);
        proc!(glMemoryBarrier, (u32));

        const ARRAY: u32 = 0x8892;
        const ELEMENT: u32 = 0x8893;
        const IMMUTABLE: u32 = 0x821f;
        const FLAGS: u32 = 0x8220;
        const READ: u32 = 1;
        const WRITE: u32 = 2;
        const FLUSH: u32 = 16;
        const PERSIST: u32 = 64;
        const COHERENT: u32 = 128;
        const DYNAMIC: u32 = 256;
        const CLIENT: u32 = 512;
        let param = |p| {
            let mut n = -1;
            glGetBufferParameteriv(ARRAY, p, &mut n);
            n
        };
        let named = |id, p| {
            let mut n = -1;
            glGetNamedBufferParameteriv(id, p, &mut n);
            n
        };
        let ptr = |id| {
            let mut p = 1 as *mut u8;
            glGetNamedBufferPointerv(id, 0x88bd, &mut p);
            p
        };
        let mut names = [0; 5];
        glGenBuffers(1, names.as_mut_ptr());
        let ordinary = names[0];
        check("reserved", ordinary != 0 && glIsBuffer(ordinary) == 0);
        glNamedBufferStorage(ordinary, 8, null(), 0);
        check(
            "uncreated",
            glGetError() == 0x502 && glIsBuffer(ordinary) == 0,
        );
        glCreateBuffers(4, names.as_mut_ptr().add(1));
        let [_, fixed, vertex, index, pack] = names;
        check(
            "storage_names",
            names[1..].iter().all(|id| glIsBuffer(*id) == 1)
                && integer(0x8894) == 0
                && glGetError() == 0,
        );
        glBufferStorage(ARRAY, 4, null(), 0);
        check("no_binding", glGetError() == 0x502);
        glBindBuffer(ARRAY, ordinary);
        glBufferData(ARRAY, 8, b"01234567".as_ptr(), 0x88e4);
        check(
            "mutable",
            param(IMMUTABLE) == 0
                && param(FLAGS) == (READ | WRITE | DYNAMIC) as i32
                && glGetError() == 0,
        );
        for (size, flags, label) in [
            (0, 0, "zero"),
            (-1, 0, "negative"),
            (1, FLUSH, "unknown"),
            (2, PERSIST, "no_access"),
            (3, WRITE | COHERENT, "no_persist"),
        ] {
            glBufferStorage(ARRAY, size, null(), flags);
            check(
                label,
                glGetError() == 0x501 && param(IMMUTABLE) == 0 && param(0x8764) == 8,
            );
        }
        let old = glMapNamedBuffer(ordinary, 0x88b8);
        check(
            "old_mapping",
            !old.is_null() && ptr(ordinary) == old && glGetError() == 0,
        );
        check("old_unmap", glUnmapNamedBuffer(ordinary) == 1);
        glBufferStorage(ARRAY, 12, b"abcdefghijkl".as_ptr(), READ | DYNAMIC | CLIENT);
        check(
            "replacement",
            param(IMMUTABLE) == 1
                && param(0x8765) == 0x88e8
                && param(0x8764) == 12
                && param(0x88bc) == 0
                && ptr(ordinary).is_null()
                && glGetError() == 0,
        );
        check(
            "flags",
            named(ordinary, FLAGS) == (READ | DYNAMIC | CLIENT) as i32 && glGetError() == 0,
        );
        glBufferData(ARRAY, 8, null(), 0x88e4);
        check(
            "cannot_resize",
            glGetError() == 0x502 && param(0x8764) == 12,
        );
        glNamedBufferStorage(ordinary, 1, null(), 0);
        check(
            "cannot_redefine",
            glGetError() == 0x502 && param(0x8764) == 12,
        );
        check(
            "cannot_map_write",
            glMapNamedBufferRange(ordinary, 0, 4, WRITE).is_null() && glGetError() == 0x502,
        );
        glNamedBufferSubData(ordinary, 4, 4, b"TEST".as_ptr());
        let mut bytes = [0; 12];
        glGetBufferSubData(ARRAY, 0, 12, bytes.as_mut_ptr());
        check(
            "dynamic_update",
            &bytes == b"abcdTESTijkl" && glGetError() == 0,
        );

        glNamedBufferStorage(fixed, 12, b"000000000000".as_ptr(), 0);
        check(
            "binding_unchanged",
            integer(0x8894) == ordinary as i32
                && named(fixed, FLAGS) == 0
                && named(fixed, IMMUTABLE) == 1
                && glGetError() == 0,
        );
        glNamedBufferSubData(fixed, 0, 1, b"x".as_ptr());
        check("protected", glGetError() == 0x502);
        glBindBuffer(ARRAY, fixed);
        glBufferSubData(ARRAY, 8, 1, b"x".as_ptr());
        check("protected_bound", glGetError() == 0x502);
        glNamedBufferData(fixed, 16, null(), 0x88e8);
        check("protected_resize", glGetError() == 0x502);
        glCopyNamedBufferSubData(ordinary, fixed, 4, 2, 4);
        glGetNamedBufferSubData(fixed, 0, 12, bytes.as_mut_ptr());
        check(
            "server_copy",
            &bytes == b"00TEST000000" && glGetError() == 0,
        );
        glCopyNamedBufferSubData(fixed, fixed, 2, 3, 4);
        check("copy_overlap", glGetError() == 0x501);
        glGetBufferSubData(ARRAY, 0, 12, bytes.as_mut_ptr());
        check(
            "protected_read",
            &bytes == b"00TEST000000" && glGetError() == 0,
        );
        let mut wide = -1i64;
        glGetBufferParameteri64v(ARRAY, 0x8764, &mut wide);
        check("size64", wide == 12 && glGetError() == 0);
        include!("gl_storage_indexed.rs");
        // Two disjoint vertex ranges. Write the second after submitting
        // the first. The client never overwrites an in-flight range.
        let align = integer(0x90bc);
        check("alignment", align >= 64 && glGetError() == 0);
        glNamedBufferData(vertex, 1, null(), 0x88e0);
        glBindBuffer(0x90d2, vertex);
        glBufferStorage(0x90d2, 80, null(), WRITE | PERSIST | COHERENT);
        check(
            "storage_vertex",
            named(vertex, IMMUTABLE) == 1 && glGetError() == 0,
        );
        let vp = glMapNamedBufferRange(vertex, 12, 64, WRITE | PERSIST | COHERENT);
        check(
            "persistent_map",
            !vp.is_null()
                && align >= 64
                && (vp as usize - 12) % align as usize == 0
                && ptr(vertex) == vp
                && glGetError() == 0,
        );
        if vp.is_null() {
            ExitProcess(252)
        }
        glGetNamedBufferParameteri64v(vertex, 0x9121, &mut wide);
        check(
            "map_state",
            wide == 12
                && named(vertex, 0x9120) == 64
                && named(vertex, 0x911f) == 0xc2
                && glGetError() == 0,
        );
        check(
            "double_map",
            glMapNamedBufferRange(vertex, 0, 4, WRITE).is_null()
                && glGetError() == 0x502
                && ptr(vertex) == vp,
        );
        glBindBuffer(ELEMENT, index);
        glBufferStorage(ELEMENT, 32, null(), WRITE | PERSIST);
        check(
            "coherence_denied",
            glMapBufferRange(ELEMENT, 0, 16, WRITE | PERSIST | COHERENT).is_null()
                && glGetError() == 0x502,
        );
        let ip = glMapBufferRange(ELEMENT, 4, 24, WRITE | PERSIST | FLUSH);
        check(
            "explicit_map",
            !ip.is_null() && ptr(index) == ip && glGetError() == 0,
        );
        if ip.is_null() {
            ExitProcess(251)
        }
        glFlushMappedNamedBufferRange(index, 16, 12);
        check("relative_overflow", glGetError() == 0x501);
        let ix = [0u16, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7];
        core::ptr::copy_nonoverlapping(ix.as_ptr().cast::<u8>(), ip, 24);
        glFlushMappedNamedBufferRange(index, 0, 24);
        check("flushed", glGetError() == 0);
        glBindBuffer(ARRAY, vertex);
        glVertexPointer(2, 0x1406, 0, 12 as *const u8);
        glEnableClientState(0x8074);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        for i in 0..2 {
            let l = i as f32 - 1.;
            let r = l + 1.;
            let points = [l, -1., r, -1., l, 1., r, 1.];
            core::ptr::copy_nonoverlapping(points.as_ptr().cast::<u8>(), vp.add(i * 32), 32);
            glColor3f(-l, r, 0.);
            glDrawElements(4, 6, 0x1403, (4 + i * 12) as *const u8);
            check(
                if i == 0 { "left_draw" } else { "right_draw" },
                glGetError() == 0,
            );
        }
        // Server writes to a persistent noncoherent pixel pack buffer.
        const SIZE: usize = 64 * 64 * 4 + 8;
        glBindBuffer(PACK, pack);
        glBufferStorage(PACK, SIZE as isize, null(), READ | PERSIST);
        let pixels = glMapBufferRange(PACK, 8, (SIZE - 8) as isize, READ | PERSIST);
        check("pack_map", !pixels.is_null() && glGetError() == 0);
        if pixels.is_null() {
            ExitProcess(250)
        }
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, 8 as *mut u8);
        glMemoryBarrier(0x4000);
        glFinish();
        check("pack_barrier", glGetError() == 0);
        // Finish has completed every server write into this live map.
        let frame = core::slice::from_raw_parts(pixels, SIZE - 8);
        check(
            "persistent_pixels",
            frame.chunks_exact(4).enumerate().all(|(i, p)| {
                p[..3]
                    == if i % 64 < 32 {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    }
            }),
        );
        check(
            "still_mapped",
            ptr(vertex) == vp && ptr(index) == ip && ptr(pack) == pixels,
        );
        check(
            "unmap",
            glUnmapNamedBuffer(vertex) == 1 && glUnmapBuffer(ELEMENT) == 1 && glGetError() == 0,
        );
        check(
            "pointer_cleared",
            ptr(vertex).is_null() && named(vertex, 0x88bc) == 0,
        );
        glDisableClientState(0x8074);
        glDeleteBuffers(5, names.as_ptr());
        check(
            "delete_mapped",
            glIsBuffer(pack) == 0
                && integer(0x88ed) == 0
                && integer(0x8894) == 0
                && integer(0x8895) == 0
                && integer(0x90d3) == 0
                && glGetError() == 0,
        );
        let mut untouched = 77;
        glGetNamedBufferParameteriv(0, 0x8764, &mut untouched);
        check("name_zero", untouched == 77 && glGetError() == 0x502);
        glNamedBufferStorage(pack, 8, null(), READ);
        check("deleted", glGetError() == 0x502 && glIsBuffer(pack) == 0);
        check("present", SwapBuffers(dc) != 0);
        Sleep(500);
        check(
            "front",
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
