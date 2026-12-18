//! Render the same reset frame with the host's Win32 OpenGL implementation.
//! Build outside target/user so Windows resolves its own OpenGL provider.
//! See docs/audits/gears.md.
#[path = "../user/gears/src/scene.rs"]
mod scene;
use std::ptr::{null, null_mut};
use win32::{opengl32::*, *};
#[link(name = "opengl32", kind = "raw-dylib")]
unsafe extern "system" {
    fn glReadPixels(x: i32, y: i32, w: i32, h: i32, format: u32, ty: u32, p: *mut u8);
}
fn main() {
    unsafe {
        let class: Vec<_> = "STATIC\0".encode_utf16().collect();
        let w = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x86000000,
            0,
            0,
            300,
            300,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!w.is_null());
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
        assert!(i > 0);
        assert_ne!(SetPixelFormat(dc, i, &fmt), 0);
        let ctx = wglCreateContext(dc);
        assert!(!ctx.is_null());
        assert_ne!(wglMakeCurrent(dc, ctx), 0);
        assert_eq!(wglGetCurrentContext(), ctx);
        assert_eq!(wglGetCurrentDC(), dc);
        println!(
            "renderer {:?}",
            std::ffi::CStr::from_ptr(glGetString(0x1f01).cast())
        );
        let base = scene::init();
        assert_ne!(base, 0);
        scene::reshape(300, 300);
        let mut mipmap = 0;
        for (mode, file) in [
            (0, "gl-reference"),
            (1, "gl-nearest"),
            (2, "gl-linear"),
            (3, "gl-mipmap"),
        ] {
            if mode == 3 {
                assert!(scene::mipmap(&mut mipmap));
            } else {
                scene::texture(mode);
            }
            scene::draw(base, 0., 20., 30.);
            assert_eq!(glGetError(), 0);
            let mut rgb = vec![0u8; 300 * 300 * 3];
            glReadPixels(0, 0, 300, 300, 0x1907, 0x1401, rgb.as_mut_ptr());
            assert_eq!(glGetError(), 0);
            assert_ne!(SwapBuffers(dc), 0);
            let mut data = b"P6\n300 300\n255\n".to_vec();
            for row in rgb.chunks(900).rev() {
                data.extend(row)
            }
            std::fs::write(format!("target/{file}.ppm"), data).unwrap();
        }
        glDeleteTextures(1, &mipmap);
        glDeleteLists(base, 3);
        assert_eq!(glGetError(), 0);
        assert_ne!(wglMakeCurrent(null_mut(), null_mut()), 0);
        assert_ne!(wglDeleteContext(ctx), 0);
        assert_ne!(ReleaseDC(w, dc), 0);
        assert_ne!(DestroyWindow(w), 0);
        println!("ok")
    }
}
