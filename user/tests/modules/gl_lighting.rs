//! Fixed-function lighting, material state and lit triangles on Windows and DeadOS.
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
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];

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
        const FRONT: u32 = 0x404;
        const BACK: u32 = 0x405;
        const BOTH: u32 = 0x408;
        const L0: u32 = 0x4000;
        const L7: u32 = L0 + 7;
        const GLOBAL: u32 = 0xb53;
        const LOCAL: u32 = 0xb51;
        const TWO: u32 = 0xb52;
        const AMBIENT: u32 = 0x1200;
        const DIFFUSE: u32 = 0x1201;
        const SPECULAR: u32 = 0x1202;
        const POSITION: u32 = 0x1203;
        const SPOT: u32 = 0x1204;
        const EXPONENT: u32 = 0x1205;
        const CUTOFF: u32 = 0x1206;
        const CONSTANT: u32 = 0x1207;
        const LINEAR: u32 = 0x1208;
        const QUADRATIC: u32 = 0x1209;
        const EMISSION: u32 = 0x1600;
        const SHINE: u32 = 0x1601;
        const AD: u32 = 0x1602;
        const INDEXES: u32 = 0x1603;
        const WHITE: [f32; 4] = [1.; 4];
        const BLACK: [f32; 4] = [0., 0., 0., 1.];
        const R: [f32; 4] = [1., 0., 0., 1.];
        const G: [f32; 4] = [0., 1., 0., 1.];
        const MAX: i32 = i32::MAX;

        let light = |id, name| {
            let mut out = [23.; 5];
            glGetLightfv(id, name, out.as_mut_ptr());
            out
        };
        let material = |face, name| {
            let mut out = [23.; 5];
            glGetMaterialfv(face, name, out.as_mut_ptr());
            out
        };
        let int = |name| {
            let mut out = -1;
            glGetIntegerv(name, &mut out);
            out
        };
        check("lights", int(0xd31) >= 8);
        check(
            "light_initial",
            light(L0, DIFFUSE) == [1., 1., 1., 1., 23.]
                && light(L7, SPECULAR) == [0., 0., 0., 1., 23.],
        );
        check(
            "light_defaults",
            light(L7, SPOT) == [0., 0., -1., 23., 23.]
                && light(L7, CUTOFF) == [180., 23., 23., 23., 23.]
                && light(L7, CONSTANT)[0] == 1.,
        );
        check(
            "material_initial",
            material(FRONT, AMBIENT) == [0.2, 0.2, 0.2, 1., 23.]
                && material(BACK, DIFFUSE) == [0.8, 0.8, 0.8, 1., 23.],
        );
        check(
            "indexes_initial",
            material(FRONT, INDEXES) == [0., 1., 1., 23., 23.],
        );
        check(
            "model_initial",
            int(LOCAL) == 0
                && int(TWO) == 0
                && int(0xb55) == BOTH as i32
                && int(0xb56) == AD as i32,
        );
        for id in L0..=L7 {
            check("light_off", glIsEnabled(id) == 0);
            glEnable(id);
            check("light_on", glIsEnabled(id) != 0 && int(id) == 1);
            glDisable(id);
        }
        check("light_enable_errors", glGetError() == 0);

        glPushMatrix();
        glTranslatef(10., 20., 30.);
        glScalef(2., 3., 4.);
        glLightiv(L7, POSITION, [1, -2, 3, 1].as_ptr());
        glLightfv(L7, SPOT, [1., 1., -1.].as_ptr());
        glPopMatrix();
        check(
            "position_eye",
            light(L7, POSITION) == [12., 14., 42., 1., 23.],
        );
        check("direction_eye", light(L7, SPOT) == [2., 3., -4., 23., 23.]);
        glLightfv(L7, POSITION, [-2.5, -1.7, -0.3, 0.].as_ptr());
        let mut integers = [23; 5];
        glGetLightiv(L7, POSITION, integers.as_mut_ptr());
        check("position_round", integers == [-3, -2, 0, 0, 23]);
        glLightiv(L7, AMBIENT, [i32::MIN, 0, 1 << 30, MAX].as_ptr());
        check(
            "light_signed",
            light(L7, AMBIENT) == [-1., 0., 0.5, 1., 23.],
        );
        glGetLightiv(L7, AMBIENT, integers.as_mut_ptr());
        check("light_scaled", integers == [-MAX, 0, 1 << 30, MAX, 23]);
        glLightfv(L7, AMBIENT, BLACK.as_ptr());
        glLighti(L7, EXPONENT, 128);
        glLightiv(L7, CUTOFF, [90].as_ptr());
        glLightfv(L7, LINEAR, [0.25].as_ptr());
        glLightf(L7, QUADRATIC, 1.7);
        check(
            "light_ranges",
            light(L7, EXPONENT)[0] == 128.
                && light(L7, CUTOFF)[0] == 90.
                && light(L7, LINEAR)[0] == 0.25,
        );
        integers = [23; 5];
        glGetLightiv(L7, QUADRATIC, integers.as_mut_ptr());
        check("light_scalar_width", integers == [2, 23, 23, 23, 23]);
        glLighti(L7, CUTOFF, 180);
        glLightModeliv(GLOBAL, [MAX, 0, 1 << 30, MAX].as_ptr());
        let mut model = [23.; 5];
        glGetFloatv(GLOBAL, model.as_mut_ptr());
        check("model_ambient", model == [1., 0., 0.5, 1., 23.]);
        glLightModelf(LOCAL, -1.);
        glLightModeliv(TWO, [1].as_ptr());
        check("model_flags", int(LOCAL) == 1 && int(TWO) == 1);
        glLightModeli(LOCAL, 0);
        glLightModelfv(TWO, [0.].as_ptr());
        glMaterialiv(BOTH, EMISSION, [0, 1 << 30, MAX, MAX].as_ptr());
        glMateriali(FRONT, SHINE, 128);
        glMaterialf(BACK, SHINE, 7.25);
        glMaterialiv(BACK, INDEXES, [2, 3, 5].as_ptr());
        check(
            "material_scalar",
            material(FRONT, SHINE) == [128., 23., 23., 23., 23.]
                && material(BACK, SHINE)[0] == 7.25,
        );
        check(
            "material_indexes",
            material(BACK, INDEXES) == [2., 3., 5., 23., 23.],
        );
        glGetMaterialiv(FRONT, EMISSION, integers.as_mut_ptr());
        // Emission contributes only RGB. The tested ICD does not
        // preserve its alpha on the integer input path. Check all four
        // channels separately on diffuse, which supplies the lit alpha.
        check(
            "emission_rgb",
            integers[..3] == [0, 1 << 30, MAX] && integers[4] == 23,
        );
        glMaterialiv(BOTH, DIFFUSE, [0, 1 << 30, MAX, 1 << 29].as_ptr());
        glGetMaterialiv(FRONT, DIFFUSE, integers.as_mut_ptr());
        check(
            "material_scaled",
            integers == [0, 1 << 30, MAX, 1 << 29, 23],
        );
        glFogiv(0xb66, [MAX, 0, 1 << 30, MAX].as_ptr());
        glGetFloatv(0xb66, model.as_mut_ptr());
        check("fog_signed", model == [1., 0., 0.5, 1., 23.]);
        check("state_errors", glGetError() == 0);

        glLighti(L7, CUTOFF, 91);
        check(
            "cutoff_error",
            glGetError() == 0x501 && light(L7, CUTOFF)[0] == 180.,
        );
        glLightf(L7, EXPONENT, -1.);
        check(
            "exponent_error",
            glGetError() == 0x501 && light(L7, EXPONENT)[0] == 128.,
        );
        glLighti(L7, LINEAR, -1);
        check(
            "attenuation_error",
            glGetError() == 0x501 && light(L7, LINEAR)[0] == 0.25,
        );
        glMaterialf(FRONT, SHINE, 129.);
        check(
            "shine_error",
            glGetError() == 0x501 && material(FRONT, SHINE)[0] == 128.,
        );
        glLightModelf(GLOBAL, 1.);
        check("model_scalar_error", glGetError() == 0x500);
        glLighti(L0, POSITION, 1);
        check("light_scalar_error", glGetError() == 0x500);
        glMateriali(FRONT, AD, 1);
        check("material_scalar_error", glGetError() == 0x500);
        check(
            "material_get_face",
            material(BOTH, DIFFUSE) == [23.; 5] && glGetError() == 0x500,
        );
        check(
            "material_get_name",
            material(FRONT, AD) == [23.; 5] && glGetError() == 0x500,
        );
        check(
            "light_get_name",
            light(L0, SHINE) == [23.; 5] && glGetError() == 0x500,
        );
        check(
            "light_get_id",
            light(L0 + int(0xd31) as u32, POSITION) == [23.; 5] && glGetError() == 0x500,
        );
        glBegin(4);
        glMaterialfv(BOTH, EMISSION, BLACK.as_ptr());
        glEnd();
        check(
            "material_inside",
            glGetError() == 0 && material(BACK, EMISSION)[..4] == BLACK,
        );
        glBegin(4);
        glLightf(L0, EXPONENT, 5.);
        glEnd();
        check(
            "light_inside",
            glGetError() == 0x502 && light(L0, EXPONENT)[0] == 0.,
        );
        glBegin(4);
        let invalid = material(FRONT, AMBIENT);
        glEnd();
        check("query_inside", glGetError() == 0x502 && invalid == [23.; 5]);

        glColorMaterial(FRONT, DIFFUSE);
        glColor4f(0.25, 0.5, 0.75, 0.5);
        glEnable(0xb57);
        glMaterialfv(BOTH, AD, R.as_ptr());
        check(
            "tracking_partial",
            material(FRONT, DIFFUSE) == [0.25, 0.5, 0.75, 0.5, 23.]
                && material(FRONT, AMBIENT)[..4] == R
                && material(BACK, DIFFUSE)[..4] == R,
        );
        glColorMaterial(BACK, SPECULAR);
        glColor4f(0., 1., 0., 1.);
        glDisable(0xb57);
        glColor4f(1., 0., 0., 0.);
        check(
            "tracking_persist",
            material(BACK, SPECULAR)[..4] == G && material(FRONT, DIFFUSE)[3] == 0.5,
        );
        glMaterialfv(BOTH, SPECULAR, BLACK.as_ptr());
        glMateriali(BOTH, SHINE, 0);
        let list = glGenLists(1);
        glNewList(list, 0x1300);
        glLightiv(L7, POSITION, [0, 0, 2, 0].as_ptr());
        glLightfv(L7, DIFFUSE, G.as_ptr());
        glEndList();
        check(
            "list_compile",
            list != 0 && light(L7, DIFFUSE)[..4] == BLACK,
        );
        glPushMatrix();
        glScalef(1., 1., 3.);
        glCallList(list);
        glPopMatrix();
        glDeleteLists(list, 1);
        check(
            "list_execute",
            light(L7, POSITION) == [0., 0., 6., 0., 23.]
                && light(L7, DIFFUSE)[..4] == G
                && glIsList(list) == 0
                && glGetError() == 0,
        );

        glDisable(0xbd0);
        glLightModelfv(GLOBAL, BLACK.as_ptr());
        glNormal3f(0., 0., 1.);
        glEnable(0xb50);
        glEnable(L0);
        glEnable(0xbc0);
        glAlphaFunc(0x204, 0.5);
        let full = || glRecti(-1, -1, 1, 1);
        glMaterialfv(BOTH, AD, R.as_ptr());
        full();
        glColor4f(1., 1., 1., 1.);
        glMaterialfv(BOTH, AD, [0., 1., 0., 0.].as_ptr());
        full();
        check("lit_alpha", strips(RED, RED));
        glDisable(0xbc0);
        glMaterialfv(BOTH, AD, WHITE.as_ptr());
        glLightfv(L0, DIFFUSE, R.as_ptr());
        glRecti(-1, -1, 0, 1);
        glEnable(L7);
        glRecti(0, -1, 1, 1);
        check("lit_sum", strips(RED, [255, 255, 0]));
        glDisable(L7);
        glLightfv(L0, DIFFUSE, BLACK.as_ptr());
        glLightfv(L0, AMBIENT, [0., 0., 0.4, 1.].as_ptr());
        glMaterialfv(FRONT, EMISSION, G.as_ptr());
        full();
        check("ambient_emission", strips([0, 255, 102], [0, 255, 102]));
        glLightfv(L0, AMBIENT, BLACK.as_ptr());
        glMaterialfv(BOTH, EMISSION, BLACK.as_ptr());

        // Red runs from 128.125 to 0.625 in byte units. Rounding the
        // endpoints before interpolation would move the step to x=32.
        glLightfv(L0, DIFFUSE, [0.5, 0., 0., 1.].as_ptr());
        glMaterialfv(FRONT, EMISSION, [0.625 / 255., 0., 0., 1.].as_ptr());
        let positions = [[-1f32, -1.], [-1., 1.], [1., -1.], [1., 1.]];
        let normals = [[0f32, 0., 1.], [0., 0., 1.], [0., 0., -1.], [0., 0., -1.]];
        glEnableClientState(0x8074);
        glEnableClientState(0x8075);
        glVertexPointer(2, 0x1406, 0, positions.as_ptr().cast());
        glNormalPointer(0x1406, 0, normals.as_ptr().cast());
        glDrawArrays(5, 0, 4);
        glDisableClientState(0x8075);
        glDisableClientState(0x8074);
        static mut FRAME: [[u8; 4]; 4096] = [[0; 4]; 4096];
        let pixels = &mut *(&raw mut FRAME);
        glReadPixels(0, 0, 64, 64, RGBA, BYTE, pixels.as_mut_ptr().cast());
        check(
            "lit_gradient",
            pixels.iter().enumerate().all(|(i, p)| {
                let x = (i % 64) as u8;
                p[..3] == [127 - 2 * x + u8::from(x >= 48), 0, 0]
            }),
        );
        glMaterialfv(FRONT, EMISSION, BLACK.as_ptr());
        glNormal3f(0., 0., 1.);
        glPushMatrix();
        glScalef(1., 1., 2.);
        glRecti(-1, -1, 0, 1);
        glEnable(0xba1);
        glRecti(0, -1, 1, 1);
        glDisable(0xba1);
        glPopMatrix();
        check("lit_scaled", strips([64, 0, 0], [128, 0, 0]));

        // The last material in the primitive cannot recolor earlier vertices.
        glLightfv(L0, DIFFUSE, WHITE.as_ptr());
        glMaterialfv(FRONT, DIFFUSE, R.as_ptr());
        glBegin(5);
        glVertex2f(-1., -1.);
        glVertex2f(-1., 1.);
        glMaterialfv(FRONT, DIFFUSE, G.as_ptr());
        glVertex2f(1., -1.);
        glVertex2f(1., 1.);
        glEnd();
        glReadPixels(0, 0, 64, 64, RGBA, BYTE, pixels.as_mut_ptr().cast());
        check(
            "lit_material_change",
            pixels.iter().enumerate().all(|(i, p)| {
                let g = ((2 * (i % 64) + 1) * 255 + 64) / 128;
                p[..3] == [255 - g as u8, g as u8, 0]
            }),
        );
        glMaterialfv(BOTH, AD, WHITE.as_ptr());

        // Each corner is 1.5 units from the light. The Lambert term
        // and cosine of the spot angle are both 1/3.
        glLightfv(L0, DIFFUSE, [0.9, 0., 0., 1.].as_ptr());
        glLightfv(L0, POSITION, [0., 0., 0.5, 1.].as_ptr());
        glLighti(L0, CONSTANT, 0);
        glLighti(L0, LINEAR, 1);
        full();
        check("attenuated", strips([51, 0, 0], [51, 0, 0]));
        glLighti(L0, CUTOFF, 90);
        glLighti(L0, EXPONENT, 1);
        full();
        check("spot_inside", strips([17, 0, 0], [17, 0, 0]));
        glLighti(L0, CUTOFF, 60);
        full();
        check("spot_outside", strips([0; 3], [0; 3]));
        glLighti(L0, CUTOFF, 180);
        glLightiv(L0, POSITION, [0, 0, 1, 0].as_ptr());
        glLightfv(L0, DIFFUSE, BLACK.as_ptr());
        glMaterialfv(FRONT, SPECULAR, [0., 0., 0.8, 1.].as_ptr());
        glMateriali(FRONT, SHINE, 2);
        full();
        check("specular", strips([0, 0, 204], [0, 0, 204]));
        glLightModeli(LOCAL, 1);
        full();
        check("local_viewer", strips([0, 0, 102], [0, 0, 102]));
        glLightModeli(LOCAL, 0);
        glLightModeli(TWO, 1);
        glMaterialfv(FRONT, SPECULAR, BLACK.as_ptr());
        glLightfv(L0, DIFFUSE, WHITE.as_ptr());
        glMaterialfv(FRONT, AD, R.as_ptr());
        glMaterialfv(BACK, AD, G.as_ptr());
        glShadeModel(0x1d00);
        glRecti(-1, -1, 0, 1);
        glNormal3f(0., 0., -1.);
        glRecti(1, -1, 0, 1);
        check("lighting_colors", strips(RED, GREEN));
        check("lighting_errors", glGetError() == 0);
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
