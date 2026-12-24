//! Conventional OpenGL texture units, client arrays and light maps through WGL.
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
const TEX: u32 = 0xde1;
const T0: u32 = 0x84c0;
const T1: u32 = T0 + 1;
const ARRAY: u32 = 0x8078;
const FLOAT: u32 = 0x1406;
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

unsafe fn contains(names: *const u8, name: &[u8]) -> bool {
    if names.is_null() {
        return false;
    }
    let mut n = 0;
    while unsafe { names.add(n).read_volatile() } != 0 {
        n += 1;
    }
    unsafe { core::slice::from_raw_parts(names, n) }
        .split(|b| *b == b' ')
        .any(|v| v == name)
}

unsafe fn strips(left: [u8; 3], right: [u8; 3]) -> bool {
    let mut row = [[0u8; 4]; 64];
    unsafe { glReadPixels(0, 32, 64, 1, RGBA, BYTE, row.as_mut_ptr().cast()) }
    row.iter()
        .enumerate()
        .all(|(i, p)| p[..3] == if i < 32 { left } else { right })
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
        proc!(glActiveTexture, (u32));
        proc!(glActiveTextureARB, (u32));
        proc!(glClientActiveTexture, (u32));
        proc!(glClientActiveTextureARB, (u32));
        proc!(glMultiTexCoord1s, (u32, i16));
        proc!(glMultiTexCoord2fARB, (u32, f32, f32));
        proc!(glMultiTexCoord3iv, (u32, *const i32));
        proc!(glMultiTexCoord4dvARB, (u32, *const f64));
        proc!(glGenBuffers, (i32, *mut u32));
        proc!(glBindBuffer, (u32, u32));
        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glDeleteBuffers, (i32, *const u32));
        check(
            "multi_extension",
            contains(glGetString(0x1f03), b"GL_ARB_multitexture"),
        );
        let mut complete = true;
        for n in b'1'..=b'4' {
            for ty in b"dfis" {
                for suffix in [b"".as_slice(), b"v", b"ARB", b"vARB"] {
                    let mut key = [0u8; 24];
                    let prefix = b"glMultiTexCoord";
                    let i = prefix.len();
                    key[..i].copy_from_slice(prefix);
                    key[i] = n;
                    key[i + 1] = *ty;
                    key[i + 2..i + 2 + suffix.len()].copy_from_slice(suffix);
                    let addr = wglGetProcAddress(key.as_ptr());
                    complete &= addr >= 4 && addr != usize::MAX;
                }
            }
        }
        check("multi_entry_points", complete);
        let integer = |name| {
            let mut value = -1;
            glGetIntegerv(name, &mut value);
            value
        };
        let coords = || {
            let mut result = [0.; 4];
            glGetFloatv(0xb03, result.as_mut_ptr());
            result
        };
        let offset = || {
            let mut m = [0.; 16];
            glGetFloatv(0xba8, m.as_mut_ptr());
            m[12]
        };
        let env = || {
            let mut result = 0;
            glGetTexEnviv(0x2300, 0x2200, &mut result);
            result
        };
        check("multi_limits", integer(0x84e2) >= 8 && integer(0x8871) >= 8);
        check(
            "multi_initial",
            integer(0x84e0) == T0 as i32
                && integer(0x84e1) == T0 as i32
                && integer(0x8088) == 4
                && integer(0x8089) == FLOAT as i32
                && integer(0x808a) == 0
                && integer(0x889a) == 0,
        );
        glActiveTextureARB(T1);
        glTexCoord4sv([2i16, -3, 5, 6].as_ptr());
        glMultiTexCoord1s(T1, -7);
        check("multi_default_components", coords() == [-7., 0., 0., 1.]);
        glMultiTexCoord3iv(T1, [1, 2, -3].as_ptr());
        check("multi_integer", coords() == [1., 2., -3., 1.]);
        glActiveTexture(T0);
        check("multi_unit_zero", coords() == [2., -3., 5., 6.]);
        glEnable(TEX);
        glTexEnvi(0x2300, 0x2200, 0x1e01);
        glActiveTexture(T1);
        check(
            "multi_independent_enable",
            glIsEnabled(TEX) == 0 && env() == 0x2100,
        );
        glEnable(TEX);
        glEnable(0xc60);
        glMatrixMode(0x1702);
        glPushMatrix();
        glTranslatef(0.5, 0., 0.);
        glActiveTextureARB(T0);
        check(
            "multi_matrix_zero",
            integer(0xba5) == 1 && offset() == 0. && glIsEnabled(0xc60) == 0 && env() == 0x1e01,
        );
        glActiveTexture(T1);
        check(
            "multi_matrix_one",
            integer(0xba5) == 2 && offset() == 0.5 && glIsEnabled(0xc60) != 0,
        );
        glDisable(0xc60);
        glPopMatrix();
        glClientActiveTextureARB(T0);
        check(
            "multi_selectors",
            integer(0x84e0) == T1 as i32 && integer(0x84e1) == T0 as i32 && glGetError() == 0,
        );
        glActiveTexture(T0 - 1);
        check(
            "multi_bad_server",
            glGetError() == 0x500 && integer(0x84e0) == T1 as i32,
        );
        glClientActiveTexture(T0 - 1);
        check(
            "multi_bad_client",
            glGetError() == 0x500 && integer(0x84e1) == T0 as i32,
        );

        let mut ids = [0u32; 3];
        glGenTextures(3, ids.as_mut_ptr());
        let upload = |unit, name, data: [u8; 8]| {
            glActiveTexture(unit);
            glBindTexture(TEX, name);
            glTexParameteri(TEX, 0x2801, 0x2600);
            glTexParameteri(TEX, 0x2800, 0x2600);
            glTexImage2D(TEX, 0, RGBA as i32, 2, 1, 0, RGBA, BYTE, data.as_ptr());
        };
        upload(T0, ids[0], [255, 255, 0, 255, 0, 255, 255, 255]);
        upload(T1, ids[1], [255, 0, 255, 255, 0, 255, 0, 255]);
        let quad = || {
            glBegin(7);
            glTexCoord1d(0.75);
            glMultiTexCoord2fARB(T1, 0.25, 0.5);
            glVertex2f(-1., -1.);
            glVertex2f(1., -1.);
            glVertex2f(1., 1.);
            glVertex2f(-1., 1.);
            glEnd();
        };
        // A sparse third stage adds yellow to the product (blue).
        glActiveTexture(T0 + 7);
        glBindTexture(TEX, ids[0]);
        glEnable(TEX);
        glTexEnviv(0x2300, 0x2200, [0x104].as_ptr());
        glMultiTexCoord1s(T0 + 7, 0);
        quad();
        check("multi_three", strips([255; 3], [255; 3]));
        // INTENSITY adds to alpha as well. A product would fail this test.
        glBindTexture(TEX, ids[2]);
        glTexImage2D(
            TEX,
            0,
            0x804b,
            1,
            1,
            0,
            RGBA,
            BYTE,
            [64, 64, 64, 255].as_ptr(),
        );
        glEnable(0xbc0);
        glAlphaFunc(0x204, 0.9);
        quad();
        check("multi_add_intensity", strips([64, 64, 255], [64, 64, 255]));
        glDisable(0xbc0);
        glDisable(TEX);
        glActiveTexture(T1);
        let set = |name, value| glTexEnvi(0x2300, name, value);
        let get = |name| {
            let mut value = -1;
            glGetTexEnviv(0x2300, name, &mut value);
            value
        };
        let constant = || {
            let mut result = [0.; 4];
            glGetTexEnvfv(0x2300, 0x2201, result.as_mut_ptr());
            result
        };
        check(
            "multi_combine_defaults",
            get(0x8571) == 0x2100
                && get(0x8572) == 0x2100
                && get(0x8580) == 0x1702
                && get(0x8581) == 0x8578
                && get(0x8582) == 0x8576
                && get(0x8592) == 0x302
                && get(0x8598) == 0x302
                && constant() == [0.; 4],
        );
        glTexEnvf(0x2300, 0x8573, 3.);
        check(
            "multi_scale_error",
            glGetError() == 0x501 && get(0x8573) == 1,
        );
        set(0x8598, 0x300);
        check(
            "multi_operand_error",
            glGetError() == 0x500 && get(0x8598) == 0x302,
        );
        glTexEnvfv(0x2300, 0x2201, [1., 0., 0., 0.25].as_ptr());
        check("multi_env_color", constant() == [1., 0., 0., 0.25]);
        set(0x2200, 0xbe2);
        quad();
        check("multi_blend", strips([255, 255, 0], [255, 255, 0]));
        set(0x2200, 0x8570);
        set(0x8571, 0x8575);
        set(0x8572, 0x1e01);
        set(0x8588, 0x8576);
        glEnable(0xbc0);
        glAlphaFunc(0x201, 0.4);
        quad();
        check("multi_interpolate", strips([64, 191, 255], [64, 191, 255]));
        glDisable(0xbc0);

        // First stage explicitly reads the later unit's magenta texel.
        // Second stage subtracts cyan from the previous result.
        glActiveTexture(T0);
        check("multi_constant_isolation", constant() == [0.; 4]);
        set(0x2200, 0x8570);
        set(0x8571, 0x1e01);
        set(0x8580, T1 as i32);
        glActiveTexture(T1);
        set(0x8571, 0x84e7);
        set(0x8580, 0x8578);
        set(0x8581, T0 as i32);
        quad();
        check("multi_crossbar", strips(RED, RED));
        // DOT3_RGBA replaces the separate alpha result as well as RGB.
        set(0x8571, 0x86af);
        set(0x8581, 0x1702);
        glEnable(0xbc0);
        glAlphaFunc(0x204, 0.9);
        quad();
        check("multi_dot_rgba", strips([255; 3], [255; 3]));
        glDisable(0xbc0);
        glActiveTexture(T0);
        set(0x2200, 0x1e01);
        glActiveTexture(T1);
        glColor3f(0.25, 0., 0.5);
        glTexEnvfv(0x2300, 0x2201, [0.5, 0.75, 0., 0.25].as_ptr());
        set(0x8571, 0x8574);
        set(0x8580, 0x8577);
        set(0x8581, 0x8576);
        set(0x8573, 2);
        quad();
        check("multi_signed_scale", strips([128, 128, 0], [128, 128, 0]));
        set(0x8573, 1);
        set(0x8580, 0x8578);
        set(0x8581, 0x1702);
        set(0x8588, 0x1702);
        set(0x8571, 0x104);
        set(0x8572, 0x104);
        quad();
        check("multi_rgba_sum", strips([255; 3], [255; 3]));
        set(0x8571, 0x2100);
        set(0x8572, 0x2100);
        quad();
        check("multi_combined_product", strips(BLUE, BLUE));

        // Two coordinates on one image. Only the alpha product (about
        // 0.126) passes LESS here. Neither texel alone would pass.
        upload(T0, ids[2], [64, 128, 64, 64, 192, 64, 64, 128]);
        glActiveTexture(T1);
        glBindTexture(TEX, ids[2]);
        glEnable(0xbc0);
        // The two samples have alpha 64/255 and 128/255. Only their
        // product with primary alpha 0.5 passes LESS at 0.09.
        glActiveTexture(T0);
        set(0x2200, 0x2100);
        glColor4f(0.5, 0.75, 0.25, 0.5);
        glActiveTexture(T1);
        set(0x2200, 0x2100);
        glAlphaFunc(0x201, 0.09);
        quad();
        check("multi_tinted", strips([24, 24, 4], [24, 24, 4]));
        glColor4f(0., 0., 0., 1.);
        quad();
        check("multi_tinted_alpha", strips([24, 24, 4], [24, 24, 4]));
        glActiveTexture(T0);
        set(0x2200, 0x1e01);
        glActiveTexture(T1);
        glAlphaFunc(0x201, 0.2);
        set(0x2200, 0x104);
        quad();
        check("multi_add_rgba", strips([255, 192, 128], [255, 192, 128]));
        // The explicit combiner now samples the right texel twice.
        glTranslatef(0.5, 0., 0.);
        glAlphaFunc(0x201, 0.4);
        set(0x2200, 0x8570);
        set(0x8571, 0x104);
        quad();
        check(
            "multi_add_product",
            strips([255, 128, 128], [255, 128, 128]),
        );
        glDisable(0xbc0);
        glLoadIdentity();
        glActiveTexture(T0);
        glBindTexture(TEX, ids[0]);
        glActiveTexture(T1);
        glBindTexture(TEX, ids[1]);
        glColor3f(1., 1., 1.);
        set(0x2200, 0x2100);
        quad();
        check("multi_product", strips(BLUE, BLUE));
        glTranslatef(0.5, 0., 0.);
        quad();
        check("multi_translated", strips(GREEN, GREEN));
        glLoadIdentity();

        // Each varying coordinate advances two texels per pixel. The
        // constant coordinates still address cyan and magenta at level 0.
        let minify = |first: bool, second: bool| {
            glBegin(7);
            for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                let s = (x + 1.) * 32.;
                glMultiTexCoord2fARB(T0, if first { s } else { 0.75 }, 0.5);
                glMultiTexCoord2fARB(T1, if second { s } else { 0.25 }, 0.5);
                glVertex2f(x, y);
            }
            glEnd();
        };
        let mip = |color: [u8; 4]| {
            glTexImage2D(TEX, 1, RGBA as i32, 1, 1, 0, RGBA, BYTE, color.as_ptr());
            glTexParameteri(TEX, 0x2801, 0x2700);
        };
        mip([255; 4]);
        minify(false, true);
        check("multi_mip_second", strips([0, 255, 255], [0, 255, 255]));
        glActiveTexture(T0);
        mip([255, 255, 0, 255]);
        minify(true, false);
        check("multi_mip_independent", strips(RED, RED));
        minify(true, true);
        check("multi_mip_both", strips([255, 255, 0], [255, 255, 0]));
        // Constant coordinates have no footprint. Force fractional minima
        // on cyan -> yellow and magenta -> white independently.
        glTexParameteri(TEX, 0x2801, 0x2703);
        glTexParameterf(TEX, 0x813a, 0.25);
        minify(false, false);
        check("multi_blend_first", strips([64, 0, 191], [64, 0, 191]));
        glActiveTexture(T1);
        glTexParameteri(TEX, 0x2801, 0x2702);
        glTexParameterf(TEX, 0x813a, 0.5);
        minify(false, false);
        check("multi_blend_both", strips([64, 128, 191], [64, 128, 191]));
        glTexParameterf(TEX, 0x813a, -1000.);
        glTexParameterf(TEX, 0x813b, 0.75);
        glTranslatef(-0.25, 0., 0.);
        glActiveTexture(T0);
        glTexParameterf(TEX, 0x813a, -1000.);
        glTexParameteri(TEX, 0x2801, 0x2700);
        minify(false, true);
        check("multi_blend_second", strips([0, 191, 255], [0, 191, 255]));
        glActiveTexture(T1);
        // Keep the entire footprint past the right edge. The second
        // read still blends green toward white at its 0.75 ceiling.
        glTranslatef(2., 0., 0.);
        glTexParameteri(TEX, 0x2802, 0x8743);
        minify(false, true);
        check("multi_once_mip", strips([0, 255, 191], [0, 255, 191]));
        glLoadIdentity();
        glTexParameteri(TEX, 0x2802, 0x2901);
        glTexParameterf(TEX, 0x813b, 1000.);
        glTexParameteri(TEX, 0x2801, 0x2600);
        minify(true, false);
        check("multi_mip_first", strips(RED, RED));
        glActiveTexture(T0);
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexParameteri(TEX, 0x2802, 0x8743);
        glTranslatef(-2.625, 0., 0.);
        minify(false, false);
        check("multi_once_first", strips(BLUE, BLUE));
        glActiveTexture(T1);
        glTexParameteri(TEX, 0x2802, 0x8743);
        glTranslatef(-2.125, 0., 0.);
        minify(false, false);
        check("multi_once_both", strips(GREEN, GREEN));

        // Both U coordinates are -1.875. Legacy clamp gives half of
        // the first texel and half of each unit's own border.
        let address = |unit, mode, color: [f32; 4]| {
            glActiveTexture(unit);
            glTexParameteri(TEX, 0x2800, 0x2601);
            glTexParameteri(TEX, 0x2801, 0x2601);
            glTexParameteri(TEX, 0x2802, mode);
            glTexParameterfv(TEX, 0x1004, color.as_ptr());
        };
        address(T0, 0x2900, [0., 0., 1., 1.]);
        address(T1, 0x2900, [0., 1., 0., 1.]);
        minify(false, false);
        check("multi_clamped", strips([64; 3], [64; 3]));
        address(T0, 0x812d, [1., 1., 0., 1.]);
        address(T1, 0x812d, [0., 1., 1., 1.]);
        minify(false, false);
        check("multi_edges", strips(GREEN, GREEN));
        address(T1, 0x812d, [0.; 4]);
        minify(false, false);
        check("multi_edge_zero", strips([0; 3], [0; 3]));
        for unit in [T1, T0] {
            glActiveTexture(unit);
            glLoadIdentity();
            glTexParameteri(TEX, 0x2800, 0x2600);
            glTexParameteri(TEX, 0x2801, 0x2600);
            glTexParameteri(TEX, 0x2802, 0x2901);
            glTexParameterfv(TEX, 0x1004, [0.; 4].as_ptr());
        }
        check("multi_address_restore", glGetError() == 0);
        glDisable(TEX);
        quad();
        check("multi_single_high", strips([255, 0, 255], [255, 0, 255]));
        glEnable(TEX);

        // List compilation captures coordinate values and server selection.
        let id = glGenLists(1);
        let mut captured = [0.75, 0.5, 0., 1.];
        glNewList(id, 0x1300);
        glActiveTextureARB(T1);
        glMultiTexCoord4dvARB(T1, captured.as_ptr());
        glEndList();
        check("multi_compile", integer(0x84e0) == T0 as i32);
        captured[0] = 0.25;
        glMultiTexCoord4dvARB(T1, captured.as_ptr());
        glCallList(id);
        glDeleteLists(id, 1);
        check(
            "multi_replay",
            integer(0x84e0) == T1 as i32 && coords() == [0.75, 0.5, 0., 1.],
        );

        let xy = [
            [-1f32, -1.],
            [0., -1.],
            [0., 1.],
            [-1., 1.],
            [0., -1.],
            [1., -1.],
            [1., 1.],
            [0., 1.],
        ];
        glVertexPointer(2, FLOAT, 0, xy.as_ptr().cast());
        glEnableClientState(0x8074);
        let uv0 = [0.75f32, 0.75, 0.75, 0.75, 0.25, 0.25, 0.25, 0.25];
        glClientActiveTexture(T0);
        glTexCoordPointer(1, FLOAT, 0, uv0.as_ptr().cast());
        glEnableClientState(ARRAY);
        glClientActiveTextureARB(T1);
        check("multi_array_isolation", glIsEnabled(ARRAY) == 0);
        let uv1 = [
            [0.25f32, 0.5, 0.],
            [0.25, 0.5, 0.],
            [0.25, 0.5, 0.],
            [0.25, 0.5, 0.],
            [0.75, 0.5, 0.],
            [0.75, 0.5, 0.],
            [0.75, 0.5, 0.],
            [0.75, 0.5, 0.],
        ];
        let mut buffer = 0;
        glGenBuffers(1, &mut buffer);
        glBindBuffer(0x8892, buffer);
        glBufferData(
            0x8892,
            core::mem::size_of_val(&uv1) as isize,
            uv1.as_ptr().cast(),
            0x88e4,
        );
        glTexCoordPointer(2, FLOAT, 12, null());
        glEnableClientState(ARRAY);
        glBindBuffer(0x8892, 0);
        check(
            "multi_buffer",
            integer(0x889a) == buffer as i32 && integer(0x808a) == 12 && integer(0x8088) == 2,
        );
        glClientActiveTexture(T0);
        let mut ptr = null_mut();
        glGetPointerv(0x8092, &mut ptr);
        check(
            "multi_client_pointer",
            ptr.cast_const() == uv0.as_ptr().cast()
                && integer(0x889a) == 0
                && integer(0x808a) == 0
                && integer(0x8088) == 1,
        );
        glDrawArrays(7, 0, 8);
        check("multi_arrays", strips(BLUE, GREEN));
        glDisableClientState(ARRAY);
        glTexCoord1f(0.25);
        glDrawElements(7, 8, BYTE, [0, 1, 2, 3, 4, 5, 6, 7].as_ptr());
        check("multi_colors", strips(RED, GREEN));
        glClientActiveTexture(T1);
        glDisableClientState(ARRAY);
        glDisableClientState(0x8074);
        glDeleteBuffers(1, &buffer);
        check("multi_delete_buffer", integer(0x889a) == 0);
        glDeleteTextures(3, ids.as_ptr());
        let mut detached = true;
        for unit in [T0, T1, T0 + 7] {
            glActiveTexture(unit);
            detached &= integer(0x8069) == 0;
        }
        check("multi_delete_textures", detached);
        check("multi_errors", glGetError() == 0);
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
