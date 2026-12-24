//! WGL_ARB_pixel_format checks against the device's own GDI descriptor.
use super::*;

pub(super) unsafe fn verify(dc: Handle, index: i32, check: &mut impl FnMut(&str, bool)) {
    unsafe {
        proc!(check, wglGetPixelFormatAttribivARB, (Handle,i32,i32,u32,*const i32,*mut i32)->i32);
        proc!(check, wglGetPixelFormatAttribfvARB, (Handle,i32,i32,u32,*const i32,*mut f32)->i32);
        proc!(check, wglChoosePixelFormatARB, (Handle,*const i32,*const f32,u32,*mut i32,*mut u32)->i32);
        let mut p = PixelFormatDescriptor::default();
        check(
            "descriptor",
            DescribePixelFormat(dc, index, 40, &mut p) > 0 && GetPixelFormat(dc) == index,
        );
        let mut total = 0;
        check(
            "format_count",
            wglGetPixelFormatAttribivARB(dc, 0, 1, 1, &0x2000, &mut total) != 0 && total >= index,
        );
        let attrs = [
            0x2001, 0x2010, 0x2011, 0x2013, 0x2014, 0x2015, 0x2016, 0x2017, 0x2018, 0x2019, 0x201a,
            0x201b, 0x2022, 0x2023,
        ];
        let count = attrs.len() as u32;
        let mut values = [-1; 15];
        let mut floats = [-1.; 15];
        let ok =
            wglGetPixelFormatAttribivARB(dc, index, 0, count, attrs.as_ptr(), values.as_mut_ptr());
        check(
            "format_properties",
            ok != 0 && values[..4] == [1, 1, 1, 0x202b] && values[14] == -1,
        );
        let bits = [
            p.color_bits,
            p.red_bits,
            p.red_shift,
            p.green_bits,
            p.green_shift,
            p.blue_bits,
            p.blue_shift,
            p.alpha_bits,
            p.depth_bits,
            p.stencil_bits,
        ];
        check(
            "format_bits",
            values[4..14]
                .iter()
                .zip(bits)
                .all(|(&v, b)| v == i32::from(b)),
        );
        check(
            "format_floats",
            wglGetPixelFormatAttribfvARB(dc, index, 0, count, attrs.as_ptr(), floats.as_mut_ptr())
                != 0
                && floats.iter().zip(values).all(|(&f, v)| f == v as f32),
        );
        let mut accel = 0;
        let expected = match p.flags & 0x1040 {
            0x40 => 0x2025,
            0x1040 => 0x2026,
            _ => 0x2027,
        };
        check(
            "format_driver",
            wglGetPixelFormatAttribivARB(dc, index, 0, 1, &0x2003, &mut accel) != 0
                && accel == expected,
        );
        for (label, fmt, layer, key) in [
            ("format_index_error", total + 1, 0, 0x2010),
            ("format_plane_error", index, 1, 0x2015),
            ("format_key_error", index, 0, 0xdead),
        ] {
            SetLastError(0);
            check(
                label,
                wglGetPixelFormatAttribivARB(dc, fmt, layer, 1, &key, &mut accel) == 0
                    && GetLastError() & 0xffff == 13,
            );
        }
        let mut out = [-1; 2];
        let mut n = 55;
        check(
            "format_any",
            wglChoosePixelFormatARB(dc, null(), null(), 1, out.as_mut_ptr(), &mut n) != 0
                && n == 1
                && out[0] > 0
                && out[0] <= total
                && out[1] == -1,
        );
        check(
            "format_capacity",
            wglChoosePixelFormatARB(dc, null(), null(), 0, out.as_mut_ptr(), &mut n) != 0 && n == 0,
        );
        out[0] = -1;
        check(
            "format_none",
            wglChoosePixelFormatARB(
                dc,
                [0x2014, 222, 0].as_ptr(),
                null(),
                1,
                out.as_mut_ptr(),
                &mut n,
            ) != 0
                && n == 0
                && out[0] == -1,
        );
        check(
            "format_float_none",
            wglChoosePixelFormatARB(
                dc,
                null(),
                [0x2022 as f32, 33., 0.].as_ptr(),
                1,
                out.as_mut_ptr(),
                &mut n,
            ) != 0
                && n == 0,
        );
        check(
            "format_repeat",
            wglChoosePixelFormatARB(
                dc,
                [0x2014, 222, 0].as_ptr(),
                [0x2014 as f32, 16., 0.].as_ptr(),
                1,
                out.as_mut_ptr(),
                &mut n,
            ) != 0
                && n == 1,
        );
        check(
            "format_ignored",
            wglChoosePixelFormatARB(
                dc,
                [0x2016, 75, 0].as_ptr(),
                null(),
                1,
                out.as_mut_ptr(),
                &mut n,
            ) != 0
                && n == 1,
        );
        for (label, key, value) in [
            ("choose_key_error", 0xdead, 0),
            ("choose_enum_error", 0x2013, 1),
        ] {
            SetLastError(0);
            check(
                label,
                wglChoosePixelFormatARB(
                    dc,
                    [key, value, 0].as_ptr(),
                    null(),
                    1,
                    out.as_mut_ptr(),
                    &mut n,
                ) == 0
                    && GetLastError() & 0xffff == 13,
            );
        }
        check(
            "choose_dc_error",
            wglChoosePixelFormatARB(null_mut(), null(), null(), 1, out.as_mut_ptr(), &mut n) == 0
                && GetLastError() & 0xffff == 6,
        );

        // A temporary legacy context supplies the procedures used on a
        // new window that has no pixel format or GL context yet.
        let class = [83u16, 84, 65, 84, 73, 67, 0];
        let w = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            32,
            32,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        let next = GetDC(w);
        let attrs = [
            0x2001, 1, 0x2010, 1, 0x2011, 1, 0x2013, 0x202b, 0x2014, 24, 0x2022, 16, 0,
        ];
        let ok = !w.is_null()
            && !next.is_null()
            && GetPixelFormat(next) == 0
            && wglChoosePixelFormatARB(next, attrs.as_ptr(), null(), 1, out.as_mut_ptr(), &mut n)
                != 0
            && n == 1
            && out[0] > 0
            && out[1] == -1
            && DescribePixelFormat(next, out[0], 40, &mut p) > 0
            && p.flags & 0x25 == 0x25
            && p.color_bits >= 24
            && p.depth_bits >= 16
            && p.pixel_type == 0;
        check("choose_window", ok);
        check(
            "set_chosen",
            ok && SetPixelFormat(next, out[0], &p) != 0 && GetPixelFormat(next) == out[0],
        );
        check(
            "chosen_release",
            ReleaseDC(w, next) != 0 && DestroyWindow(w) != 0 && wglGetCurrentDC() == dc,
        );
    }
}
