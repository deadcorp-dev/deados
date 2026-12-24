//! GL 3.3 sampler objects, GL 4.4 multi-bind and GL 4.5 sampler creation.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const BINDING: u32 = 0x8919;
const MAG: u32 = 0x2800;
const MIN: u32 = 0x2801;
const S: u32 = 0x2802;
const BORDER: u32 = 0x1004;
const TEX: u32 = 0xde1;
const POINT: i32 = 0x2600;
const LINEAR: i32 = 0x2601;
const EDGE: i32 = 0x812f;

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
        proc!(glGenSamplers, (i32, *mut u32));
        proc!(glDeleteSamplers, (i32, *const u32));
        proc!(glIsSampler, (u32) -> u8);
        proc!(glBindSampler, (u32, u32));
        proc!(glSamplerParameteri, (u32, u32, i32));
        proc!(glSamplerParameterf, (u32, u32, f32));
        proc!(glSamplerParameteriv, (u32, u32, *const i32));
        proc!(glSamplerParameterfv, (u32, u32, *const f32));
        proc!(glSamplerParameterIiv, (u32, u32, *const i32));
        proc!(glSamplerParameterIuiv, (u32, u32, *const u32));
        proc!(glGetSamplerParameteriv, (u32, u32, *mut i32));
        proc!(glGetSamplerParameterfv, (u32, u32, *mut f32));
        proc!(glGetSamplerParameterIiv, (u32, u32, *mut i32));
        proc!(glGetSamplerParameterIuiv, (u32, u32, *mut u32));
        proc!(glGetIntegeri_v, (u32, u32, *mut i32));
        proc!(glGetInteger64i_v, (u32, u32, *mut i64));
        proc!(glActiveTexture, (u32));

        let mut names = [0, 0, 91];
        glGenSamplers(-1, names.as_mut_ptr());
        check("negative_gen", glGetError() == 0x501 && names[0] == 0);
        glGenSamplers(2, names.as_mut_ptr());
        let [a, b, guard] = names;
        check(
            "sampler_names",
            a != 0 && b != 0 && a != b && guard == 91 && glGetError() == 0,
        );
        check(
            "is_sampler",
            glIsSampler(0) == 0 && glIsSampler(a) == 1 && glIsSampler(b) == 1 && glGetError() == 0,
        );
        let mut v = -1;
        glGetIntegerv(BINDING, &mut v);
        check("empty", v == 0 && glGetError() == 0);
        for (label, pname, value) in [
            ("min", MIN, 0x2702),
            ("mag", MAG, LINEAR),
            ("s", S, 0x2901),
            ("t", 0x2803, 0x2901),
            ("r", 0x8072, 0x2901),
            ("min_lod", 0x813a, -1000),
            ("max_lod", 0x813b, 1000),
            ("bias", 0x8501, 0),
            ("compare_mode", 0x884c, 0),
            ("compare_func", 0x884d, 0x203),
        ] {
            let mut out = [-1; 2];
            glGetSamplerParameteriv(a, pname, out.as_mut_ptr());
            check(label, out == [value, -1] && glGetError() == 0);
        }
        let mut rgba = [-1.; 5];
        glGetSamplerParameterfv(a, BORDER, rgba.as_mut_ptr());
        check(
            "default_border",
            rgba == [0., 0., 0., 0., -1.] && glGetError() == 0,
        );
        let signed = [-7, 0, 1, i32::MAX];
        glSamplerParameterIiv(b, BORDER, signed.as_ptr());
        let mut ints = [-1; 4];
        glGetSamplerParameterIiv(b, BORDER, ints.as_mut_ptr());
        check("signed", ints == signed && glGetError() == 0);
        let unsigned = [u32::MAX, 0, 1, 1 << 31];
        glSamplerParameterIuiv(b, BORDER, unsigned.as_ptr());
        let mut uints = [0; 4];
        glGetSamplerParameterIuiv(b, BORDER, uints.as_mut_ptr());
        check("unsigned", uints == unsigned && glGetError() == 0);
        glSamplerParameteriv(b, BORDER, [i32::MAX, 0, -i32::MAX, i32::MAX].as_ptr());
        glGetSamplerParameterfv(b, BORDER, rgba.as_mut_ptr());
        check(
            "normalized",
            rgba[0] == 1.
                && rgba[1].abs() < 0.00001
                && rgba[2] == -1.
                && rgba[3] == 1.
                && glGetError() == 0,
        );
        glSamplerParameterfv(b, BORDER, [0.25, 0.5, 0.75, 1.].as_ptr());
        glGetSamplerParameterfv(b, BORDER, rgba.as_mut_ptr());
        check(
            "float_border",
            rgba == [0.25, 0.5, 0.75, 1., -1.] && glGetError() == 0,
        );
        glSamplerParameterf(b, 0x813a, -0.75);
        glSamplerParameterfv(b, 0x8501, &1.25);
        glGetSamplerParameterfv(b, 0x813a, &mut rgba[0]);
        glGetSamplerParameterfv(b, 0x8501, &mut rgba[1]);
        check("lod", rgba[..2] == [-0.75, 1.25] && glGetError() == 0);
        glSamplerParameterf(b, 0x813a, -1000.);
        glSamplerParameterf(b, 0x8501, 0.);
        glSamplerParameteri(b, 0x884c, 0x884e);
        glSamplerParameteri(b, 0x884d, 0x204);
        glGetSamplerParameteriv(b, 0x884c, &mut v);
        glGetSamplerParameteriv(b, 0x884d, &mut ints[0]);
        check(
            "compare",
            v == 0x884e && ints[0] == 0x204 && glGetError() == 0,
        );
        glSamplerParameteri(b, 0x884c, 0);
        glSamplerParameteri(b, 0x8072, 0x8370);
        glGetSamplerParameteriv(b, 0x8072, &mut v);
        check("mirror", v == 0x8370 && glGetError() == 0);

        glSamplerParameteri(a, MAG, 0x2702);
        check("bad_filter", glGetError() == 0x500);
        glGetSamplerParameteriv(a, MAG, &mut v);
        check("unchanged", v == LINEAR && glGetError() == 0);
        glSamplerParameteri(a, 0x813c, 0);
        check("texture_only", glGetError() == 0x500);
        glGetSamplerParameteriv(a, 0x813d, &mut v);
        check("bad_query", glGetError() == 0x500 && v == LINEAR);
        glSamplerParameteri(0, MAG, POINT);
        check("zero", glGetError() == 0x502);
        glBindSampler(0, a);
        glBindSampler(3, b);
        glGetIntegerv(BINDING, &mut v);
        check("active", v as u32 == a && glGetError() == 0);
        glActiveTexture(0x84c3);
        glGetIntegerv(BINDING, &mut v);
        check("unit", v as u32 == b && glGetError() == 0);
        glGetIntegeri_v(BINDING, 0, &mut v);
        check("indexed", v as u32 == a && glGetError() == 0);
        let mut wide = -1;
        glGetInteger64i_v(BINDING, 3, &mut wide);
        check("wide", wide == b as i64 && glGetError() == 0);
        let mut limit = 0;
        glGetIntegerv(0x8b4d, &mut limit);
        glBindSampler(limit as u32, a);
        check("bad_unit", limit > 3 && glGetError() == 0x501);
        glBindSampler((limit - 1) as u32, b);
        glGetIntegeri_v(BINDING, (limit - 1) as u32, &mut v);
        check("last_index", v as u32 == b && glGetError() == 0);
        glActiveTexture(0x84c0);
        glBindSampler(0, u32::MAX);
        check("bad_name", glGetError() == 0x502);
        glGetIntegerv(BINDING, &mut v);
        check("still_bound", v as u32 == a && glGetError() == 0);

        // Start with an incomplete mip chain. Both samplers select level zero.
        let mut tex = 0;
        glGenTextures(1, &mut tex);
        glBindTexture(TEX, tex);
        glTexImage2D(
            TEX,
            0,
            0x1908,
            2,
            1,
            0,
            0x1908,
            0x1401,
            [255, 0, 0, 255, 0, 255, 0, 255].as_ptr(),
        );
        glTexParameteri(TEX, MAG, POINT);
        glSamplerParameteri(a, MIN, POINT);
        glSamplerParameteriv(a, MAG, &POINT);
        glSamplerParameteri(b, MIN, LINEAR);
        glSamplerParameteri(b, S, EDGE);
        glGetTexParameteriv(TEX, MIN, &mut v);
        check("texture_unchanged", v == 0x2702 && glGetError() == 0);
        glEnable(TEX);
        glClearColor(0., 0., 0., 1.);
        glClear(0x4100);
        glColor3f(1., 1., 1.);
        let strip = |x: f32, u: f32, slope: f32, vertical: f32| {
            glBegin(4);
            for [dx, y] in [
                [0., -1.],
                [0.5, -1.],
                [0.5, 1.],
                [0., -1.],
                [0.5, 1.],
                [0., 1.],
            ] {
                glTexCoord2f(u + slope * dx, 0.5 + vertical * dx);
                glVertex3f(x + dx, y, 0.);
            }
            glEnd();
        };
        let draw = |x, u, slope| strip(x, u, slope, 0.);
        draw(-1., 1.25, 0.);
        glBindSampler(0, b);
        draw(-0.5, 1.25, 0.);
        glTexParameteri(TEX, MIN, POINT);
        glTexParameteri(TEX, S, EDGE);
        draw(0., 0.5, 0.);
        glBindSampler(0, 0);
        draw(0.5, 1.25, 0.);
        check("draw", glGetError() == 0);
        for (x, label, red, green) in [
            (8, "repeat", 255, 0),
            (24, "edge", 0, 255),
            (40, "linear", 128, 128),
            (56, "unbind", 0, 255),
        ] {
            let mut pixel = [0u8; 4];
            glReadPixels(x, 20, 1, 1, 0x1908, 0x1401, pixel.as_mut_ptr());
            check(
                label,
                pixel[0].abs_diff(red) <= 1
                    && pixel[1].abs_diff(green) <= 1
                    && pixel[2] == 0
                    && glGetError() == 0,
            );
        }
        // A second level adds blue. The first two gradients cover two
        // texels per pixel. The last covers half a texel per pixel.
        glTexImage2D(
            TEX,
            1,
            0x1908,
            1,
            1,
            0,
            0x1908,
            0x1401,
            [0, 0, 255, 255].as_ptr(),
        );
        glViewport(0, 32, 64, 32);
        glBindSampler(0, a);
        glSamplerParameteri(a, MIN, 0x2700);
        draw(-1., 0.25, 32.);
        glSamplerParameterf(a, 0x8501, -2.);
        draw(-0.5, 0.25, 32.);
        glSamplerParameteri(a, S, 0x812d);
        draw(0., 1.25, 0.);
        glSamplerParameteri(a, S, 0x2901);
        glSamplerParameterf(a, 0x8501, 2.);
        draw(0.5, 0., 8.);
        glViewport(0, 56, 64, 8);
        glSamplerParameterf(a, 0x8501, 0.);
        glSamplerParameteri(a, S, 0x8370);
        draw(-1., -0.75, 0.);
        draw(-0.5, 1.75, 0.);
        // The last two strips sample the green edge and blue mip.
        // One texel per pixel with +0.5 bias gives LOD 0.5. Two
        // texels per pixel with -0.75 bias gives LOD 0.25.
        glSamplerParameteri(a, S, EDGE);
        glSamplerParameteri(a, MIN, 0x2702);
        glSamplerParameterf(a, 0x8501, 0.5);
        draw(0., 0.625, 16.);
        glSamplerParameterf(a, 0x8501, -0.75);
        draw(0.5, 0.625, 32.);
        // Clamp after bias. Reuse the image across fractional clamps,
        // nearest-mip selection and a maximum of exactly zero.
        glViewport(0, 0, 64, 8);
        glSamplerParameterf(a, 0x813a, 0.75);
        draw(-1., 0.625, 32.);
        glSamplerParameterf(a, 0x8501, 0.5);
        glSamplerParameterf(a, 0x813a, 0.);
        glSamplerParameterf(a, 0x813b, 0.25);
        draw(-0.5, 0.625, 16.);
        glSamplerParameteri(a, MIN, 0x2700);
        glSamplerParameterf(a, 0x8501, 0.);
        glSamplerParameterf(a, 0x813b, 0.);
        draw(0., 0.625, 32.);
        glSamplerParameterf(a, 0x813b, 1.);
        glSamplerParameterf(a, 0x813a, 1.);
        draw(0.5, 0.625, 0.);
        // Change just the base. At U = 0.625 the nearest texel is
        // green (224) and a linear read gives red 60, green 168.
        // V varies by one texel per pixel without changing the row.
        glTexSubImage2D(
            TEX,
            0,
            0,
            0,
            2,
            1,
            0x1908,
            0x1401,
            [240, 0, 0, 255, 0, 224, 0, 255].as_ptr(),
        );
        glViewport(0, 8, 64, 8);
        glSamplerParameterf(a, 0x813a, 0.);
        glSamplerParameteri(a, MAG, LINEAR);
        strip(-1., 0.625, 0., 32.);
        glSamplerParameterf(a, 0x8501, 0.25);
        strip(-0.5, 0.625, 0., 32.);
        glSamplerParameteri(a, MIN, 0x2702);
        strip(0., 0.625, 0., 32.);
        glSamplerParameterf(a, 0x813b, 0.);
        strip(0.5, 0.625, 0., 32.);
        glViewport(0, 24, 64, 8);
        glSamplerParameteri(a, MIN, 0x2703);
        glSamplerParameteri(a, MAG, POINT);
        strip(-1., 0.625, 0., 32.);
        glSamplerParameterf(a, 0x813b, 1.);
        strip(-0.5, 0.625, 0., 32.);
        glSamplerParameterf(a, 0x8501, -0.25);
        strip(0., 0.625, 0., 32.);
        glSamplerParameterf(a, 0x813a, 0.25);
        strip(0.5, 0.625, 0., 32.);
        // Change just the color between draws. Linear sampling at
        // U=0 averages the first border with the red texel.
        glViewport(0, 32, 64, 8);
        glSamplerParameterf(a, 0x813a, 0.);
        glSamplerParameterf(a, 0x8501, 0.);
        glSamplerParameteri(a, S, 0x812d);
        let first = [32., 128., 72., 255.].map(|x| x / 255.);
        let second = [176., 50., 100., 255.].map(|x| x / 255.);
        glSamplerParameterfv(a, BORDER, first.as_ptr());
        draw(-1., -1., 0.);
        glSamplerParameterfv(a, BORDER, second.as_ptr());
        draw(-0.5, 2., 0.);
        glSamplerParameterfv(a, BORDER, first.as_ptr());
        draw(0., 2., 0.);
        glSamplerParameteri(a, MAG, LINEAR);
        draw(0.5, 0., 0.);
        // Mirror only the negative tile and hold the final texel beyond it.
        // On the last strip U stays outside but its slope still selects blue.
        glViewport(0, 40, 64, 4);
        glSamplerParameteri(a, S, 0x8743);
        glGetSamplerParameteriv(a, S, &mut v);
        glTexParameteri(TEX, S, 0x8743);
        glGetTexParameteriv(TEX, S, &mut ints[0]);
        check(
            "once_query",
            v == 0x8743 && ints[0] == 0x8743 && glGetError() == 0,
        );
        glSamplerParameteri(a, MAG, POINT);
        draw(-1., -0.75, 0.);
        draw(-0.5, 1.75, 0.);
        glSamplerParameteri(a, MAG, LINEAR);
        draw(0., -0.625, 0.);
        draw(0.5, -2., -32.);
        // Unlike CLAMP_TO_BORDER, legacy CLAMP never loses the edge texel.
        glViewport(0, 44, 64, 4);
        glSamplerParameteri(a, MIN, LINEAR);
        glSamplerParameteri(a, S, 0x2900);
        draw(-1., -1., 0.);
        glSamplerParameterfv(a, BORDER, second.as_ptr());
        draw(-0.5, 2., 0.);
        glSamplerParameterfv(a, BORDER, first.as_ptr());
        draw(0., 2., 0.);
        draw(0.5, 0., 0.);
        for (x, bottom, label, rgb) in [
            (0, 40, "once_negative", [0, 224, 0]),
            (16, 40, "once_positive", [0, 224, 0]),
            (32, 40, "once_linear", [60, 168, 0]),
            (48, 40, "once_gradient", [0, 0, 255]),
            (0, 44, "clamp_left", [136, 64, 36]),
            (16, 44, "clamp_changed", [88, 137, 50]),
            (32, 44, "clamp_restored", [16, 176, 36]),
            (48, 44, "clamp_at_zero", [136, 64, 36]),
            (0, 32, "color_border", [32, 128, 72]),
            (16, 32, "color_changed", [176, 50, 100]),
            (32, 32, "color_restored", [32, 128, 72]),
            (48, 32, "color_filtered", [136, 64, 36]),
            (32, 56, "mip_half", [0, 128, 128]),
            (48, 56, "mip_quarter", [0, 191, 64]),
            (0, 0, "mip_min_lod", [0, 64, 191]),
            (16, 0, "mip_max_lod", [0, 191, 64]),
            (32, 0, "mip_base_only", [0, 255, 0]),
            (48, 0, "mip_last_only", [0, 0, 255]),
            (0, 8, "mixed_zero", [60, 168, 0]),
            (16, 8, "mixed_nearest", [0, 224, 0]),
            (32, 8, "mixed_point_mip", [0, 168, 64]),
            (48, 8, "mixed_max_zero", [60, 168, 0]),
            (0, 24, "mixed_max_point", [0, 224, 0]),
            (16, 24, "mixed_linear_mip", [45, 126, 64]),
            (32, 24, "mixed_negative", [0, 224, 0]),
            (48, 24, "mixed_min_quarter", [45, 126, 64]),
        ] {
            let mut ok = true;
            let mut row = [0u8; 64];
            let rows = if bottom == 40 || bottom == 44 { 4 } else { 8 };
            for y in bottom..bottom + rows {
                glReadPixels(x, y, 16, 1, 0x1908, 0x1401, row.as_mut_ptr());
                ok &= row.chunks_exact(4).all(|p| p[..3] == rgb);
            }
            check(label, ok && glGetError() == 0);
        }
        for (x, y, label, rgb) in [
            (8, 48, "minified", [0, 0, 255]),
            (24, 48, "negative_bias", [0, 255, 0]),
            (40, 48, "border", [0, 0, 0]),
            (56, 48, "positive_bias", [0, 0, 255]),
            (8, 60, "mirror_negative", [0, 255, 0]),
            (24, 60, "mirror_positive", [255, 0, 0]),
        ] {
            let mut pixel = [0u8; 4];
            glReadPixels(x, y, 1, 1, 0x1908, 0x1401, pixel.as_mut_ptr());
            check(label, pixel[..3] == rgb && glGetError() == 0);
        }
        // Texture parameters remain independently queryable while bound.
        glSamplerParameterf(a, 0x8501, 2.);
        glTexParameterf(TEX, 0x8501, -1.25);
        glGetTexParameterfv(TEX, 0x8501, &mut rgba[0]);
        glGetSamplerParameterfv(a, 0x8501, &mut rgba[1]);
        check(
            "separate_bias",
            rgba[..2] == [-1.25, 2.] && glGetError() == 0,
        );
        glTexParameterfv(TEX, BORDER, [1., 0.25, 0., 1.].as_ptr());
        glGetTexParameterfv(TEX, BORDER, rgba.as_mut_ptr());
        check(
            "texture_border",
            rgba == [1., 0.25, 0., 1., -1.] && glGetError() == 0,
        );
        glBindSampler(0, b);
        glDeleteSamplers(-1, &b);
        check(
            "negative_delete",
            glGetError() == 0x501 && glIsSampler(b) == 1,
        );
        glDeleteSamplers(4, [0, b, b, u32::MAX].as_ptr());
        glGetIntegerv(BINDING, &mut v);
        glGetIntegeri_v(BINDING, 3, &mut ints[0]);
        check(
            "delete_bound",
            v == 0
                && ints[0] == 0
                && glIsSampler(b) == 0
                && glIsSampler(a) == 1
                && glGetError() == 0,
        );
        glBindSampler(0, b);
        check("stale", glGetError() == 0x502);
        glGetSamplerParameteriv(b, MAG, &mut v);
        check("stale_get", glGetError() == 0x502 && v == 0);
        proc!(glBindSamplers, (u32, i32, *const u32));
        proc!(glCreateSamplers, (i32, *mut u32));
        let mut extra = [0, 0, 91];
        glCreateSamplers(-1, extra.as_mut_ptr());
        check("negative_create", glGetError() == 0x501 && extra[0] == 0);
        glCreateSamplers(2, extra.as_mut_ptr());
        let [c, d, guard] = extra;
        check(
            "created",
            guard == 91
                && c != d
                && c != a
                && d != a
                && glIsSampler(c) == 1
                && glIsSampler(d) == 1
                && glGetError() == 0,
        );
        glGetSamplerParameteriv(c, MIN, &mut v);
        check("created_filter", v == 0x2702 && glGetError() == 0);
        let bindings = || {
            let mut ids = [-1; 3];
            for i in 0..3 {
                glGetIntegeri_v(BINDING, 2 + i, &mut ids[i as usize]);
            }
            ids.map(|id| id as u32)
        };
        glBindSamplers(2, 3, [c, a, d].as_ptr());
        glGetIntegerv(0x84e0, &mut v);
        check(
            "multi_bind",
            bindings() == [c, a, d] && v == 0x84c0 && glGetError() == 0,
        );
        glBindSamplers(2, 3, [d, u32::MAX, 0].as_ptr());
        check("multi_error", glGetError() == 0x502);
        check(
            "multi_partial",
            bindings() == [d, a, 0] && glGetError() == 0,
        );
        glBindSamplers(2, 3, null());
        check("multi_reset", bindings() == [0; 3] && glGetError() == 0);
        glBindSamplers((limit - 1) as u32, 2, [d, c].as_ptr());
        check("multi_range", glGetError() == 0x502);
        glGetIntegeri_v(BINDING, (limit - 1) as u32, &mut v);
        check("multi_preserved", v == 0 && glGetError() == 0);
        glBindSamplers(2, 0, null());
        check("multi_empty", glGetError() == 0);
        glDeleteSamplers(2, extra.as_ptr());
        glDeleteSamplers(1, &a);
        glDeleteTextures(1, &tex);
        check("present", SwapBuffers(dc) != 0 && glGetError() == 0);
        Sleep(500);
        check(
            "front",
            GetPixel(dc, 8, 43) == 0xff
                && GetPixel(dc, 24, 43) == 0xff00
                && GetPixel(dc, 56, 43) == 0xff00
                && GetPixel(dc, 8, 17) == 0x244088
                && GetPixel(dc, 24, 17) == 0x328958
                && GetPixel(dc, 40, 17) == 0x24b010
                && GetPixel(dc, 56, 17) == 0x244088
                && GetPixel(dc, 8, 21) == 0xe000
                && GetPixel(dc, 24, 21) == 0xe000
                && GetPixel(dc, 40, 21) == 0xa83c
                && GetPixel(dc, 56, 21) == 0xff0000
                && GetPixel(dc, 8, 15) == 0xff0000
                && GetPixel(dc, 24, 15) == 0xff00
                && GetPixel(dc, 40, 15) == 0
                && GetPixel(dc, 56, 15) == 0xff0000
                && GetPixel(dc, 8, 3) == 0xff00
                && GetPixel(dc, 24, 3) == 0xff
                && GetPixel(dc, 40, 3) == 0x808000
                && GetPixel(dc, 56, 3) == 0x40bf00
                && GetPixel(dc, 8, 59) == 0xbf4000
                && GetPixel(dc, 24, 59) == 0x40bf00
                && GetPixel(dc, 40, 59) == 0xff00
                && GetPixel(dc, 56, 59) == 0xff0000
                && GetPixel(dc, 8, 51) == 0x00a83c
                && GetPixel(dc, 24, 51) == 0x00e000
                && GetPixel(dc, 40, 51) == 0x40a800
                && GetPixel(dc, 56, 51) == 0x00a83c
                && GetPixel(dc, 8, 35) == 0x00e000
                && GetPixel(dc, 24, 35) == 0x407e2d
                && GetPixel(dc, 40, 35) == 0x00e000
                && GetPixel(dc, 56, 35) == 0x407e2d
                && GetPixel(dc, 8, 27) == 0x488020
                && GetPixel(dc, 24, 27) == 0x6432b0
                && GetPixel(dc, 40, 27) == 0x488020
                && GetPixel(dc, 56, 27) == 0x244088,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
