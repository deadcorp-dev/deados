//! Windows matrix APIs, OpenGL 1.3 transpose operations and ARB aliases.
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
const T0: u32 = 0x84c0;
const T1: u32 = T0 + 1;
const MV: u32 = 0xba6;
const MVT: u32 = 0x84e3;
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];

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
        proc!(glGetInteger64v, (u32, *mut i64));
        proc!(glLoadTransposeMatrixf, (*const f32));
        proc!(glLoadTransposeMatrixd, (*const f64));
        proc!(glMultTransposeMatrixf, (*const f32));
        proc!(glMultTransposeMatrixd, (*const f64));
        proc!(glLoadTransposeMatrixfARB, (*const f32));
        proc!(glLoadTransposeMatrixdARB, (*const f64));
        proc!(glMultTransposeMatrixfARB, (*const f32));
        proc!(glMultTransposeMatrixdARB, (*const f64));
        check(
            "transpose_extension",
            contains(glGetString(0x1f03), b"GL_ARB_transpose_matrix"),
        );

        let transposed =
            |v: [f64; 16]| -> [f64; 16] { core::array::from_fn(|i| v[(i % 4) * 4 + i / 4]) };
        let same = |name, expected: [f64; 16]| {
            let mut v = [-123f64; 18];
            glGetDoublev(name, v.as_mut_ptr().add(1));
            v[0] == -123.
                && v[17] == -123.
                && v[1..17]
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (*a - b).abs() < 0.00001)
        };
        let single = |v: [f64; 16]| v.map(|x| x as f32);
        let id = [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
        ];
        // Non-affine left operand. Every row of the product matters.
        let a = [
            1., 2., 3., 4., 5., 6., 7., 8., 9., 10., 11., 12., 13., 14., 15., 16.,
        ];
        let b = [
            2., 0., 0., 0., 0., 3., 0., 0., 0., 0., -1., 0., 3., -2., 1., 1.,
        ];
        let product = [
            2., 4., 6., 8., 15., 18., 21., 24., -9., -10., -11., -12., 15., 18., 21., 24.,
        ];

        glMatrixMode(0x1700);
        glLoadMatrixd(a.as_ptr());
        check("load_double", same(MV, a) && same(MVT, transposed(a)));
        glMultMatrixf(single(b).as_ptr());
        check("postmultiply_float", same(MV, product));
        glLoadMatrixf(single(a).as_ptr());
        glMultMatrixd(b.as_ptr());
        check("postmultiply_double", same(MVT, transposed(product)));
        glLoadTransposeMatrixd(transposed(a).as_ptr());
        glMultTransposeMatrixf(single(transposed(b)).as_ptr());
        check("transpose_df", same(MV, product));
        glLoadTransposeMatrixf(single(transposed(a)).as_ptr());
        glMultTransposeMatrixd(transposed(b).as_ptr());
        check("transpose_fd", same(MVT, transposed(product)));
        glLoadTransposeMatrixdARB(transposed(a).as_ptr());
        glMultTransposeMatrixfARB(single(transposed(b)).as_ptr());
        check("transpose_arb_df", same(MV, product));
        glLoadTransposeMatrixfARB(single(transposed(a)).as_ptr());
        glMultTransposeMatrixdARB(transposed(b).as_ptr());
        check("transpose_arb_fd", same(MVT, transposed(product)));

        glLoadIdentity();
        glTranslated(1.25, -2.75, 0.25);
        let mut fractional = id;
        fractional[12..15].copy_from_slice(&[1.25, -2.75, 0.25]);
        check("translated", same(MV, fractional));
        let mut ints = [123i32; 18];
        glGetIntegerv(MVT, ints.as_mut_ptr().add(1));
        let mut rounded = id.map(|v| v as i32);
        rounded[12] = 1;
        rounded[13] = -3;
        check(
            "transpose_integer",
            ints[0] == 123
                && ints[17] == 123
                && ints[1..17] == transposed(rounded.map(f64::from)).map(|v| v as i32),
        );
        let mut wide = [123i64; 18];
        glGetInteger64v(MV, wide.as_mut_ptr().add(1));
        check(
            "matrix_integer64",
            wide[0] == 123 && wide[17] == 123 && wide[1..17] == rounded.map(i64::from),
        );
        let mut flags = [2u8; 18];
        glGetBooleanv(MVT, flags.as_mut_ptr().add(1));
        check(
            "transpose_boolean",
            flags[0] == 2
                && flags[17] == 2
                && flags[1..17] == transposed(fractional).map(|v| u8::from(v != 0.)),
        );
        let mut floats = [123f32; 18];
        glGetFloatv(MVT, floats.as_mut_ptr().add(1));
        check(
            "transpose_float",
            floats[0] == 123.
                && floats[17] == 123.
                && floats[1..17] == single(transposed(fractional)),
        );
        check("query_errors", glGetError() == 0);

        glPushMatrix();
        glScaled(2., -3., 4.);
        glRotated(90., 0., 0., 2.);
        check(
            "scale_rotate",
            same(
                MV,
                [
                    0., -3., 0., 0., -2., 0., 0., 0., 0., 0., 4., 0., 1.25, -2.75, 0.25, 1.,
                ],
            ),
        );
        glPopMatrix();
        check("stack_restored", same(MV, fractional));
        glBegin(4);
        glMultMatrixf(single(a).as_ptr());
        glEnd();
        check(
            "multiply_inside",
            glGetError() == 0x502 && same(MV, fractional),
        );
        glBegin(4);
        glLoadTransposeMatrixd(transposed(b).as_ptr());
        glEnd();
        check(
            "transpose_inside",
            glGetError() == 0x502 && same(MV, fractional),
        );
        glBegin(4);
        glScalef(2., 3., 4.);
        glEnd();
        check(
            "scale_inside",
            glGetError() == 0x502 && same(MV, fractional),
        );

        glMatrixMode(0x1701);
        glLoadTransposeMatrixf(single(transposed(a)).as_ptr());
        check(
            "projection",
            same(0xba7, a) && same(0x84e4, transposed(a)) && same(MV, fractional),
        );
        glLoadIdentity();
        glMatrixMode(0x1702);
        glActiveTexture(T1);
        glPushMatrix();
        glMultTransposeMatrixdARB(transposed(b).as_ptr());
        check("texture_one", same(0xba8, b) && same(0x84e5, transposed(b)));
        glActiveTexture(T0);
        check("texture_zero", same(0x84e5, id));
        glActiveTexture(T1);
        glPopMatrix();
        check("texture_pop", same(0xba8, id));
        glActiveTexture(T0);

        // List compilation copies the array, but multiplication uses the
        // matrix selected when the caller executes the list.
        let list = glGenLists(1);
        let mut operand = transposed(b);
        glNewList(list, 0x1300);
        glMultTransposeMatrixd(operand.as_ptr());
        glEndList();
        operand.fill(0.);
        check(
            "compile_only",
            list != 0 && glIsList(list) != 0 && same(0xba8, id),
        );
        glMatrixMode(0x1700);
        glLoadMatrixd(a.as_ptr());
        glCallList(list);
        check("replay_current", same(MV, product) && operand[0] == 0.);
        glDeleteLists(list, 1);
        check("delete_list", glIsList(list) == 0 && glGetError() == 0);

        // Draw two full-height strips. Reverse them by changing the
        // projection, then cancel that reflection in modelview.
        let draw = || {
            glColor3ubv(RED.as_ptr());
            glRecti(-1, -1, 1, 1);
            glTranslatef(2., 0., 0.);
            glColor3ubv(GREEN.as_ptr());
            glRecti(-1, -1, 1, 1);
        };
        glLoadIdentity();
        glTranslated(-0.5, 0., 0.);
        glScalef(0.5, 1., 1.);
        glPushMatrix();
        draw();
        check("matrix_strips", strips(RED, GREEN));
        glPopMatrix();
        glMatrixMode(0x1701);
        glScaled(-1., 1., 1.);
        glMatrixMode(0x1700);
        draw();
        check("matrix_mirror", strips(GREEN, RED));
        let mut mirror = id;
        mirror[0] = -1.;
        let mut transform = id;
        transform[0] = 0.5;
        transform[12] = -0.5;
        glLoadTransposeMatrixf(single(transposed(mirror)).as_ptr());
        glMultTransposeMatrixd(transposed(transform).as_ptr());
        draw();
        check("transform_colors", strips(RED, GREEN));
        check("transform_errors", glGetError() == 0);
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
