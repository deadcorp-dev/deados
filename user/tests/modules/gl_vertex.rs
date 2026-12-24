//! Separate vertex formats and buffer bindings in a WGL compatibility context. Run the same PE on both systems.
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
        proc!(glGenVertexArrays, (i32, *mut u32));
        proc!(glBindVertexArray, (u32));
        proc!(glDeleteVertexArrays, (i32, *const u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glVertexAttribPointer, (u32, i32, u32, u8, i32, *const u8));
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

        proc!(glCreateVertexArrays, (i32, *mut u32));
        proc!(glIsVertexArray,(u32)->u8);
        proc!(glCreateBuffers, (i32, *mut u32));
        proc!(glIsBuffer,(u32)->u8);
        proc!(glNamedBufferData, (u32, isize, *const u8, u32));
        proc!(glGetVertexArrayiv, (u32, u32, *mut i32));
        proc!(glGetVertexArrayIndexediv, (u32, u32, u32, *mut i32));
        proc!(glGetVertexArrayIndexed64iv, (u32, u32, u32, *mut i64));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glGetInteger64i_v, (u32, u32, *mut i64));
        proc!(glGetVertexAttribiv, (u32, u32, *mut i32));
        proc!(glGetVertexAttribPointerv, (u32, u32, *mut *const u8));
        proc!(glVertexArrayElementBuffer, (u32, u32));
        proc!(glVertexArrayVertexBuffer, (u32, u32, u32, isize, i32));
        proc!(
            glVertexArrayVertexBuffers,
            (u32, u32, i32, *const u32, *const isize, *const i32)
        );
        proc!(glVertexArrayAttribFormat, (u32, u32, i32, u32, u8, u32));
        proc!(glVertexArrayAttribIFormat, (u32, u32, i32, u32, u32));
        proc!(glVertexArrayAttribLFormat, (u32, u32, i32, u32, u32));
        proc!(glVertexArrayAttribBinding, (u32, u32, u32));
        proc!(glVertexArrayBindingDivisor, (u32, u32, u32));
        proc!(glEnableVertexArrayAttrib, (u32, u32));
        proc!(glDisableVertexArrayAttrib, (u32, u32));
        proc!(glVertexAttribFormat, (u32, i32, u32, u8, u32));
        proc!(glVertexAttribIFormat, (u32, i32, u32, u32));
        proc!(glVertexAttribLFormat, (u32, i32, u32, u32));
        proc!(glVertexAttribBinding, (u32, u32));
        proc!(glVertexBindingDivisor, (u32, u32));
        proc!(glBindVertexBuffer, (u32, u32, isize, i32));
        proc!(
            glBindVertexBuffers,
            (u32, i32, *const u32, *const isize, *const i32)
        );
        proc!(glVertexAttribDivisor, (u32, u32));
        proc!(glVertexAttribIPointer, (u32, i32, u32, i32, *const u8));
        proc!(glVertexAttribLPointer, (u32, i32, u32, i32, *const u8));
        proc!(glDrawElementsInstanced, (u32, i32, u32, *const u8, i32));

        const VAO: u32 = 0x85b5;
        const ARRAY: u32 = 0x8892;
        const ELEMENT: u32 = 0x8895;
        const FLOAT: u32 = 0x1406;
        const SHORT: u32 = 0x1402;
        const DOUBLE: u32 = 0x140a;
        const BINDING: u32 = 0x82d4;
        const RELATIVE: u32 = 0x82d5;
        const DIVISOR: u32 = 0x82d6;
        const OFFSET: u32 = 0x82d7;
        const STRIDE: u32 = 0x82d8;
        const BUFFER: u32 = 0x8f4f;
        const ENABLED: u32 = 0x8622;
        const INTEGER: u32 = 0x88fd;
        const LONG: u32 = 0x874e;
        const ATTRIB_BUFFER: u32 = 0x889f;
        const ATTRIB_STRIDE: u32 = 0x8624;
        const ATTRIB_DIVISOR: u32 = 0x88fe;
        let integer = |key| {
            let mut n = -1;
            glGetIntegerv(key, &mut n);
            n
        };
        let indexed = |key, i| {
            let mut n = -1;
            glGetIntegeri_v(key, i, &mut n);
            n
        };
        let attrib = |i, key| {
            let mut n = -1;
            glGetVertexAttribiv(i, key, &mut n);
            n
        };
        let pointer = |i| {
            let mut p = null();
            glGetVertexAttribPointerv(i, 0x8645, &mut p);
            p as usize
        };
        let element = |vao| {
            let mut n = -1;
            glGetVertexArrayiv(vao, ELEMENT, &mut n);
            n
        };
        let named = |vao, i, key| {
            let mut n = -1;
            glGetVertexArrayIndexediv(vao, i, key, &mut n);
            n
        };
        let offset = |vao, i| {
            let mut n = -1;
            glGetVertexArrayIndexed64iv(vao, i, OFFSET, &mut n);
            n
        };
        let limit = integer(0x82da);
        let stride = integer(0x82e5);
        let relative = integer(0x82d9);
        check(
            "vertex_limits",
            limit >= 16 && stride >= 2048 && relative >= 2047 && glGetError() == 0,
        );
        let mut arrays = [0; 2];
        glCreateVertexArrays(2, arrays.as_mut_ptr());
        let [a, b] = arrays;
        check(
            "vertex_names",
            a != b && glIsVertexArray(a) != 0 && glIsVertexArray(b) != 0 && integer(VAO) == 0,
        );
        let mut pending = 0;
        glGenVertexArrays(1, &mut pending);
        check(
            "reserved",
            glIsVertexArray(pending) == 0 && glGetError() == 0,
        );
        glDeleteVertexArrays(1, &pending);
        glEnableVertexArrayAttrib(pending, 2);
        check("deleted_error", glGetError() == 0x502);
        check(
            "vertex_initial",
            element(b) == 0
                && named(b, 4, ENABLED) == 0
                && named(b, 4, ATTRIB_BUFFER) == 0
                && named(b, 4, ATTRIB_STRIDE) == 0
                && offset(b, 4) == 0
                && glGetError() == 0,
        );
        glBindVertexArray(a);
        check(
            "binding_initial",
            indexed(BUFFER, 4) == 0
                && indexed(DIVISOR, 4) == 0
                && indexed(STRIDE, 4) == 16
                && attrib(4, BINDING) == 4
                && glGetError() == 0,
        );
        let mut buffers = [0; 5];
        glCreateBuffers(5, buffers.as_mut_ptr());
        let [mesh, step, indices, halves, packed] = buffers;
        check(
            "vertex_buffers",
            buffers.iter().all(|&n| glIsBuffer(n) != 0),
        );
        glBindBuffer(ARRAY, mesh);
        glVertexAttribPointer(2, 2, FLOAT, 0, 0, 8usize as *const u8);
        check(
            "tight_pointer",
            indexed(STRIDE, 2) == 8
                && indexed(OFFSET, 2) == 8
                && attrib(2, ATTRIB_STRIDE) == 0
                && pointer(2) == 8
                && glGetError() == 0,
        );
        glVertexAttribFormat(2, 4, BYTE, 1, 7);
        glVertexAttribBinding(2, 5);
        glBindVertexBuffer(5, step, 24, 32);
        glVertexBindingDivisor(5, 3);
        check(
            "separate_state",
            attrib(2, BINDING) == 5
                && attrib(2, RELATIVE) == 7
                && attrib(2, ATTRIB_BUFFER) == step as i32
                && attrib(2, ATTRIB_DIVISOR) == 3
                && indexed(STRIDE, 5) == 32
                && attrib(2, ATTRIB_STRIDE) == 0
                && pointer(2) == 8
                && glGetError() == 0,
        );
        glVertexAttribDivisor(2, 7);
        check(
            "divisor_remap",
            attrib(2, BINDING) == 2
                && indexed(DIVISOR, 2) == 7
                && indexed(DIVISOR, 5) == 3
                && attrib(2, ATTRIB_BUFFER) == mesh as i32
                && attrib(2, RELATIVE) == 7
                && glGetError() == 0,
        );
        glVertexAttribBinding(2, 5);
        glVertexAttribIPointer(2, 2, SHORT, 0, null());
        check(
            "integer_pointer",
            attrib(2, BINDING) == 2
                && attrib(2, RELATIVE) == 0
                && attrib(2, INTEGER) == 1
                && indexed(STRIDE, 2) == 4
                && attrib(2, ATTRIB_DIVISOR) == 7
                && glGetError() == 0,
        );
        glVertexAttribLPointer(3, 3, DOUBLE, 0, null());
        check(
            "long_pointer",
            attrib(3, LONG) == 1 && indexed(STRIDE, 3) == 24 && glGetError() == 0,
        );
        glVertexAttribLFormat(3, 2, DOUBLE, 8);
        glVertexArrayAttribLFormat(b, 3, 3, DOUBLE, 16);
        check(
            "long_format",
            attrib(3, RELATIVE) == 8
                && named(b, 3, LONG) == 1
                && named(b, 3, RELATIVE) == 16
                && glGetError() == 0,
        );
        glVertexAttribIFormat(3, 2, FLOAT, 0);
        check("bad_integer", glGetError() == 0x500 && attrib(3, LONG) == 1);
        glVertexAttribFormat(3, 3, 0x8368, 1, 0);
        check("bad_packed", glGetError() == 0x502);
        glVertexAttribFormat(3, 4, FLOAT, 0, relative as u32 + 1);
        check("bad_relative", glGetError() == 0x501);
        glVertexAttribBinding(3, limit as u32);
        check("bad_binding", glGetError() == 0x501);
        glBindVertexBuffer(5, mesh, -1, 4);
        check(
            "negative_offset",
            glGetError() == 0x501 && indexed(OFFSET, 5) == 24,
        );
        glBindVertexBuffer(5, mesh, 8, stride + 1);
        check(
            "bad_stride",
            glGetError() == 0x501 && indexed(STRIDE, 5) == 32,
        );
        glBindVertexBuffers(limit as u32 - 1, 2, null(), null(), null());
        check("bad_range", glGetError() == 0x502);
        glBindVertexBuffers(
            4,
            3,
            [step, mesh, indices].as_ptr(),
            [2, -1, 0].as_ptr(),
            [0, 16, 6].as_ptr(),
        );
        check(
            "partial_bind",
            glGetError() == 0x501
                && indexed(BUFFER, 4) == step as i32
                && indexed(STRIDE, 4) == 0
                && indexed(OFFSET, 5) == 24
                && indexed(BUFFER, 6) == indices as i32,
        );
        glBindVertexBuffers(4, 3, null(), null(), null());
        check(
            "reset_bindings",
            indexed(BUFFER, 4) == 0
                && indexed(OFFSET, 5) == 0
                && indexed(STRIDE, 6) == 16
                && indexed(DIVISOR, 5) == 3
                && glGetError() == 0,
        );
        let wide = if size_of::<isize>() == 8 {
            0x1_0000_0004i64 as isize
        } else {
            0x7000_0004
        };
        glVertexArrayVertexBuffer(b, 9, mesh, wide, 16);
        check(
            "wide_named",
            offset(b, 9) == wide as i64 && glGetError() == 0,
        );
        glBindVertexBuffer(9, mesh, wide, 16);
        let mut bytes = 0;
        glGetInteger64i_v(OFFSET, 9, &mut bytes);
        check("wide_current", bytes == wide as i64 && glGetError() == 0);

        // A sixteen-byte base offset, then a four-byte tag before each corner.
        let vertices = [
            [0u32; 4],
            [0, (-1f32).to_bits(), (-1f32).to_bits(), 0xff00ffff],
            [0, 0, (-1f32).to_bits(), 0xff00ffff],
            [0, (-1f32).to_bits(), 1f32.to_bits(), 0xff00ffff],
            [0, 0, 1f32.to_bits(), 0xff00ffff],
        ];
        let instances = [0i16, 0, 1, 0, 0, 1];
        let order = [0u8, 1, 2, 2, 1, 3];
        let half = [0xbc00u16, 0xbc00, 0, 0xbc00, 0xbc00, 0x3c00, 0, 0x3c00];
        let mask = 0xc00fffffu32;
        for (id, len, p) in [
            (mesh, 80, vertices.as_ptr().cast::<u8>()),
            (step, 12, instances.as_ptr().cast()),
            (indices, 6, order.as_ptr()),
            (halves, 16, half.as_ptr().cast()),
            (packed, 4, (&raw const mask).cast()),
        ] {
            glNamedBufferData(id, len, p, 0x88e4);
        }
        glVertexArrayVertexBuffer(b, 11, step, 4, 8);
        check(
            "named_stride",
            named(b, 11, STRIDE) == 8 && offset(b, 11) == 4 && glGetError() == 0,
        );
        glVertexArrayElementBuffer(b, indices);
        glVertexArrayVertexBuffers(
            b,
            5,
            2,
            [mesh, step].as_ptr(),
            [16, 4].as_ptr(),
            [16, 4].as_ptr(),
        );
        glVertexArrayAttribFormat(b, 2, 2, FLOAT, 0, 4);
        glVertexArrayAttribFormat(b, 4, 4, BYTE, 1, 12);
        // This Intel ICD applies the named integer format to the current
        // array. Exercise that call with its target current on both systems.
        glBindVertexArray(b);
        glVertexArrayAttribIFormat(b, 7, 2, SHORT, 0);
        glBindVertexArray(a);
        glVertexArrayBindingDivisor(b, 6, 1);
        for (attr, binding) in [(2, 5), (4, 5), (7, 6)] {
            glVertexArrayAttribBinding(b, attr, binding);
            glEnableVertexArrayAttrib(b, attr);
        }
        check("vertex_setup", glGetError() == 0);
        glDisableVertexArrayAttrib(b, 4);
        check(
            "named_disable",
            named(b, 2, ENABLED) == 1 && named(b, 4, ENABLED) == 0,
        );
        glEnableVertexArrayAttrib(b, 4);
        check(
            "named_layout",
            element(b) == indices as i32
                && named(b, 2, RELATIVE) == 4
                && named(b, 4, RELATIVE) == 12
                && named(b, 4, 0x886a) == 1
                && named(b, 7, INTEGER) == 1
                && named(b, 7, ATTRIB_DIVISOR) == 1
                && glGetError() == 0,
        );
        check(
            "named_isolation",
            integer(VAO) == a as i32
                && integer(0x8894) == mesh as i32
                && integer(ELEMENT) == 0
                && attrib(2, INTEGER) == 1
                && attrib(4, ENABLED) == 0
                && glGetError() == 0,
        );
        check("vertex_shader",compile(vs,c"#version 150\nin vec2 corner; in vec4 mask; in ivec2 pair; out vec4 paint; void main(){gl_Position=vec4(corner+vec2(float(gl_InstanceID),0.0),0.0,1.0); paint=mask*vec4(float(pair.x),float(pair.y),0.0,1.0);}"));
        check(
            "vertex_fragment",
            compile(
                fs,
                c"#version 150\nin vec4 paint; out vec4 result; void main(){result=paint;}",
            ),
        );
        glAttachShader(program, vs);
        glAttachShader(program, fs);
        for (i, key) in [(2, c"corner"), (4, c"mask"), (7, c"pair")] {
            glBindAttribLocation(program, i, key.as_ptr().cast());
        }
        glLinkProgram(program);
        let mut linked = 0;
        glGetProgramiv(program, 0x8b82, &mut linked);
        check("vertex_link", linked == 1);
        if linked != 1 {
            ExitProcess(252)
        }
        glUseProgram(program);
        glDeleteShader(vs);
        glDeleteShader(fs);
        glBindVertexArray(b);
        check(
            "active_layout",
            attrib(2, BINDING) == 5
                && attrib(4, BINDING) == 5
                && attrib(7, BINDING) == 6
                && indexed(OFFSET, 5) == 16
                && indexed(DIVISOR, 6) == 1
                && integer(ELEMENT) == indices as i32
                && glGetError() == 0,
        );
        glViewport(0, 0, 64, 32);
        glDrawElementsInstanced(4, 6, BYTE, null(), 2);
        check("vertex_lower", glGetError() == 0);
        // Keep the new sources alive only through an inactive array.
        glBindVertexBuffers(
            5,
            3,
            [halves, step, packed].as_ptr(),
            [0, 4, 0].as_ptr(),
            [4, 4, 0].as_ptr(),
        );
        glVertexAttribFormat(2, 2, 0x140b, 0, 0);
        glVertexAttribBinding(4, 7);
        glVertexAttribFormat(4, 4, 0x8368, 1, 0);
        glVertexAttribIFormat(7, 2, SHORT, 0);
        check(
            "constant_stride",
            indexed(STRIDE, 7) == 0
                && attrib(4, ATTRIB_BUFFER) == packed as i32
                && glGetError() == 0,
        );
        glBindVertexArray(a);
        glDeleteBuffers(5, buffers.as_ptr());
        check(
            "active_detach",
            integer(0x8894) == 0
                && indexed(BUFFER, 2) == 0
                && glIsBuffer(halves) == 0
                && glGetError() == 0,
        );
        glBindVertexArray(b);
        glViewport(0, 32, 64, 32);
        glDrawElementsInstanced(4, 6, BYTE, null(), 2);
        check("vertex_upper", glGetError() == 0);
        glDeleteVertexArrays(2, arrays.as_ptr());
        check(
            "vertex_delete",
            integer(VAO) == 0
                && glIsVertexArray(a) == 0
                && glIsVertexArray(b) == 0
                && glGetError() == 0,
        );
        glUseProgram(0);
        glDeleteProgram(program);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        let pixels = &mut *(&raw mut FRAME);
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
        check("interleaved_colors", good(&pixels[..2048]));
        check("packed_colors", good(&pixels[2048..]) && glGetError() == 0);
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
