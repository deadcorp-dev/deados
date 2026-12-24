//! GL pixel pack and unpack buffers, strided uploads and bounded readback.
#![no_std]
#![no_main]
use core::ptr::{null, null_mut};
use win32::{opengl32::*, *};
const PACK: u32 = 0x88eb;
const UNPACK: u32 = 0x88ec;
const TEX: u32 = 0xde1;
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
        let mut names = [0; 2];
        glGenBuffers(2, names.as_mut_ptr());
        check(
            "pixel_buffers",
            names[0] != 0 && names[0] != names[1] && glGetError() == 0,
        );
        check(
            "pixel_defaults",
            integer(0x88ed) == 0 && integer(0x88ef) == 0 && glGetError() == 0,
        );
        glBindBuffer(UNPACK, names[0]);
        glBindBuffer(PACK, names[1]);
        check(
            "pixel_bindings",
            integer(0x88ed) == names[1] as i32
                && integer(0x88ef) == names[0] as i32
                && glGetError() == 0,
        );
        glPixelStorei(0xcf2, 4);
        check("row_length", integer(0xcf2) == 4 && glGetError() == 0);

        proc!(glBufferData, (u32, isize, *const u8, u32));
        proc!(glBufferSubData, (u32, isize, isize, *const u8));
        proc!(glGetBufferSubData, (u32, isize, isize, *mut u8));
        proc!(glMapBufferRange,(u32,isize,isize,u32)->*mut u8);
        proc!(glUnmapBuffer,(u32)->u8);
        proc!(glReadnPixels, (i32, i32, i32, i32, u32, u32, i32, *mut u8));
        proc!(glGetnTexImageARB, (u32, i32, u32, u32, i32, *mut u8));
        proc!(
            glCompressedTexImage2D,
            (u32, i32, u32, i32, i32, i32, i32, *const u8)
        );
        proc!(
            glCompressedTexSubImage2D,
            (u32, i32, i32, i32, i32, i32, u32, i32, *const u8)
        );
        proc!(glGetCompressedTexImage, (u32, i32, *mut u8));
        proc!(glGetnCompressedTexImage, (u32, i32, i32, *mut u8));
        proc!(glGetBufferParameterivARB, (u32, u32, *mut i32));
        proc!(glBindBufferARB, (u32, u32));
        proc!(glIsBufferARB,(u32)->u8);
        proc!(glBufferDataARB, (u32, isize, *const u8, u32));
        proc!(glGetBufferSubDataARB, (u32, isize, isize, *mut u8));
        proc!(glMapBufferARB,(u32,u32)->*mut u8);
        proc!(glUnmapBufferARB,(u32)->u8);
        proc!(glGetBufferPointervARB, (u32, u32, *mut *mut u8));
        proc!(glGenBuffersARB, (i32, *mut u32));
        proc!(glDeleteBuffersARB, (i32, *const u32));
        proc!(glBufferSubDataARB, (u32, isize, isize, *const u8));
        let offset = |n: usize| n as *mut u8;
        let mut tex = 0;
        glGenTextures(1, &mut tex);
        glBindTexture(TEX, tex);
        glPixelStorei(0xcf2, -1);
        check("negative_row", glGetError() == 0x501 && integer(0xcf2) == 4);
        glPixelStorei(0xd05, 3);
        check(
            "bad_alignment",
            glGetError() == 0x501 && integer(0xd05) == 4,
        );
        glPixelStoref(0xcf3, 0.8);
        glPixelStorei(0xcf4, 1);
        glPixelStorei(0x806d, 2);
        glPixelStorei(0x806e, 9);
        glPixelStorei(0xcf1, 1);
        check(
            "unpack_state",
            integer(0xcf3) == 1
                && integer(0xcf4) == 1
                && integer(0x806d) == 2
                && integer(0x806e) == 9
                && integer(0xcf1) == 1
                && glGetError() == 0,
        );
        glPixelStorei(0x806d, 0);
        glPixelStorei(0x806e, 0);
        // 4-byte offset, one 16-byte row, one pixel, two rows of 8 bytes.
        let mut source = [0xadu8; 48];
        source[24..32].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        source[40..48].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        glBufferData(UNPACK, 48, source.as_ptr(), 0x88e0);
        glTexImage2D(TEX, 0, 0x8058, 2, 2, 0, RGBA, UBYTE, offset(4));
        check("strided_upload", glGetError() == 0);
        let mut n = 0;
        glGetBufferParameterivARB(UNPACK, 0x8764, &mut n);
        check(
            "arb_state",
            n == 48 && glIsBufferARB(names[0]) == 1 && glGetError() == 0,
        );
        glPixelStorei(0xd05, 8);
        glPixelStorei(0xd02, 3);
        glPixelStorei(0xd03, 1);
        glPixelStorei(0xd04, 1);
        let marker = [0xacu8; 64];
        glBufferDataARB(PACK, 47, marker.as_ptr(), 0x88e1);
        glGetTexImage(TEX, 0, RGBA, UBYTE, offset(3));
        let mut result = [0u8; 64];
        glGetBufferSubDataARB(PACK, 0, 47, result.as_mut_ptr());
        let mut expected = marker;
        expected[23..31].copy_from_slice(&source[24..32]);
        expected[39..47].copy_from_slice(&source[40..48]);
        check(
            "strided_download",
            result[..47] == expected[..47] && glGetError() == 0,
        );
        glTexSubImage2D(TEX, 0, 0, 0, 2, 2, RGBA, UBYTE, offset(5));
        check("short_upload", glGetError() == 0x502);
        glGetTexImage(TEX, 0, RGBA, UBYTE, offset(4));
        check("short_download", glGetError() == 0x502);
        glGetBufferSubData(PACK, 0, 47, result.as_mut_ptr());
        check(
            "download_unchanged",
            result[..47] == expected[..47] && glGetError() == 0,
        );
        glBindBuffer(PACK, 0);
        for key in [
            0xcf1, 0xcf2, 0xcf3, 0xcf4, 0x806d, 0x806e, 0xd02, 0xd03, 0xd04,
        ] {
            glPixelStorei(key, 0);
        }
        glPixelStorei(0xd05, 4);
        let mut bytes = [0u8; 32];
        glGetnTexImageARB(TEX, 0, RGBA, UBYTE, 16, bytes.as_mut_ptr());
        check(
            "upload_unchanged",
            bytes[..8] == source[24..32] && bytes[8..16] == source[40..48] && glGetError() == 0,
        );
        let ptr = glMapBufferARB(UNPACK, 0x88b8);
        let mut current = null_mut();
        glGetBufferPointervARB(UNPACK, 0x88bd, &mut current);
        check(
            "mapped_source",
            !ptr.is_null() && current == ptr && glGetError() == 0,
        );
        glTexImage2D(TEX, 0, 0x8058, 1, 1, 0, RGBA, UBYTE, null());
        check("mapped_upload", glGetError() == 0x502);
        check(
            "source_unmap",
            glUnmapBufferARB(UNPACK) == 1 && glGetError() == 0,
        );
        glBindBufferARB(PACK, names[1]);
        let ptr = glMapBufferRange(PACK, 0, 8, 2);
        glGetTexImage(TEX, 0, RGBA, UBYTE, null_mut());
        check("mapped_download", !ptr.is_null() && glGetError() == 0x502);
        glReadPixels(0, 0, 1, 1, RGBA, UBYTE, null_mut());
        check("mapped_read", glGetError() == 0x502);
        check("dest_unmap", glUnmapBuffer(PACK) == 1 && glGetError() == 0);
        glTexImage2D(TEX, 0, 0x81a5, 1, 1, 0, 0x1902, 0x1403, offset(1));
        check("unaligned_upload", glGetError() == 0x502);
        glReadPixels(0, 0, 1, 1, 0x1902, 0x1403, offset(1));
        check("unaligned_read", glGetError() == 0x502);
        glReadPixels(0, 0, 2, 2, RGBA, UBYTE, offset(32));
        check("read_overrun", glGetError() == 0x502);
        glReadPixels(0, 0, 0, 1, RGBA, UBYTE, offset(49));
        check("zero_width", glGetError() == 0);
        glReadnPixels(0, 0, 1, 1, RGBA, UBYTE, 3, null_mut());
        check("bounded_pack", glGetError() == 0x502);
        // BGR floats use four-byte data even though each pixel takes
        // twelve bytes. Row two ends exactly at the end of the PBO.
        glBufferData(PACK, 64, marker.as_ptr(), 0x88e1);
        glPixelStorei(0xd02, 3);
        glGetTexImage(TEX, 0, 0x80e0, 0x1406, offset(2));
        check("float_alignment", glGetError() == 0x502);
        glGetTexImage(TEX, 0, 0x80e0, 0x1406, offset(8));
        check("float_overrun", glGetError() == 0x502);
        glGetBufferSubData(PACK, 0, 64, result.as_mut_ptr());
        check("float_unchanged", result == marker && glGetError() == 0);
        glGetTexImage(TEX, 0, 0x80e0, 0x1406, offset(4));
        glGetBufferSubData(PACK, 0, 64, result.as_mut_ptr());
        let mut exact = result[..4] == marker[..4] && result[28..40] == marker[28..40];
        for i in 0..4 {
            for j in 0..3 {
                let at = 4 + 36 * (i / 2) + 12 * (i % 2) + 4 * j;
                let b = f32::from_le_bytes(result[at..at + 4].try_into().unwrap());
                exact &= (b - (4 * i + 3 - j) as f32 / 255.).abs() < 0.000001;
            }
        }
        check("float_pack", exact && glGetError() == 0);
        glPixelStorei(0xd02, 0);
        // Restore the 47-byte limit for the compressed overrun below.
        glBufferData(PACK, 47, marker.as_ptr(), 0x88e1);
        glBindBuffer(PACK, 0);
        glReadnPixels(0, 0, 1, 1, RGBA, UBYTE, -1, bytes.as_mut_ptr());
        check("negative_capacity", glGetError() == 0x501);
        glReadnPixels(0, 0, 1, 1, RGBA, UBYTE, 3, bytes.as_mut_ptr());
        check("bounded_client", glGetError() == 0x502);
        glGetTexImage(TEX, 0, 0x1902, 0x1406, bytes.as_mut_ptr());
        check("plane_mismatch", glGetError() == 0x502);
        glGetTexImage(TEX, -1, RGBA, UBYTE, bytes.as_mut_ptr());
        check("negative_level", glGetError() == 0x501);
        let rgb = [11, 21, 31, 0, 0, 0, 0, 0, 41, 51, 61];
        glBufferData(UNPACK, 11, rgb.as_ptr(), 0x88e0);
        glPixelStorei(0xcf5, 8);
        glTexImage2D(TEX, 0, 0x8058, 1, 2, 0, 0x80e0, UBYTE, null());
        glGetTexImage(TEX, 0, RGBA, UBYTE, bytes.as_mut_ptr());
        check(
            "last_row",
            bytes[..8] == [31, 21, 11, 255, 61, 51, 41, 255] && glGetError() == 0,
        );
        glPixelStorei(0xcf5, 4);
        glBindBuffer(UNPACK, 0);
        glPixelStorei(0xd02, 3);
        glPixelStorei(0xd04, 1);
        bytes.fill(0x76);
        glGetTexImage(TEX, 0, 0x80e1, 0x8367, bytes.as_mut_ptr());
        check(
            "client_stride",
            bytes[..4] == [0x76; 4]
                && bytes[4..8] == [11, 21, 31, 255]
                && bytes[8..16] == [0x76; 8]
                && bytes[16..20] == [41, 51, 61, 255]
                && glGetError() == 0,
        );
        glPixelStorei(0xd02, 0);
        glPixelStorei(0xd04, 0);
        for (internal, color) in [
            (0x1906, [0, 0, 0, 44]),
            (0x1909, [11, 0, 0, 255]),
            (0x190a, [11, 0, 0, 44]),
            (0x8049, [11, 0, 0, 255]),
        ] {
            glTexImage2D(
                TEX,
                0,
                internal,
                1,
                1,
                0,
                RGBA,
                UBYTE,
                [11, 22, 33, 44].as_ptr(),
            );
            glGetTexImage(TEX, 0, RGBA, UBYTE, bytes.as_mut_ptr());
            check(
                match internal {
                    0x1906 => "alpha",
                    0x1909 => "luminance",
                    0x190a => "luminance_alpha",
                    _ => "intensity",
                },
                bytes[..4] == color && glGetError() == 0,
            );
        }

        glBindBuffer(UNPACK, names[0]);
        glBindBuffer(PACK, names[1]);
        let packed = [0xa7u8, 255, 255, 255, 0x31, 0, 0, 0];
        glBufferData(UNPACK, 8, packed.as_ptr(), 0x88e0);
        glTexImage2D(TEX, 0, 0x88f0, 2, 1, 0, 0x84f9, 0x84fa, null());
        glGetTexImage(TEX, 0, 0x84f9, 0x84fa, offset(4));
        glGetBufferSubData(PACK, 4, 8, bytes.as_mut_ptr());
        check("packed_planes", bytes[..8] == packed && glGetError() == 0);
        glGetTexImage(TEX, 0, 0x1902, 0x1403, null_mut());
        glGetBufferSubData(PACK, 0, 4, bytes.as_mut_ptr());
        check(
            "depth_plane",
            bytes[..4] == [255, 255, 0, 0] && glGetError() == 0,
        );
        glGetTexImage(TEX, 0, 0x1901, UBYTE, null_mut());
        glGetBufferSubData(PACK, 0, 2, bytes.as_mut_ptr());
        check(
            "stencil_plane",
            bytes[..2] == [0xa7, 0x31] && glGetError() == 0,
        );
        glTexImage2D(TEX, 0, 0x8cad, 1, 1, 0, 0x84f9, 0x8dad, offset(4));
        check("wide_overrun", glGetError() == 0x502);

        // The driver applies scalar byte swapping on the client path.
        let swap = [0x12u8, 0x34, 0x56, 0x78];
        glBindBuffer(PACK, 0);
        glBindBuffer(UNPACK, 0);
        glPixelStorei(0xcf0, 1);
        glTexImage2D(TEX, 0, 0x81a5, 2, 1, 0, 0x1902, 0x1403, swap.as_ptr());
        glPixelStorei(0xcf0, 0);
        glGetTexImage(TEX, 0, 0x1902, 0x1403, bytes.as_mut_ptr());
        check(
            "unpack_swap",
            bytes[..4] == [0x34, 0x12, 0x78, 0x56] && glGetError() == 0,
        );
        glPixelStorei(0xd00, 1);
        glGetTexImage(TEX, 0, 0x1902, 0x1403, bytes.as_mut_ptr());
        check("pack_swap", bytes[..4] == swap && glGetError() == 0);
        glPixelStorei(0xd00, 0);
        glBindBuffer(PACK, names[1]);
        glBindBuffer(UNPACK, names[0]);

        // Transfer one complete BC1 block at an aligned byte offset.
        let bc1 = [0u8, 248, 0, 0, 0, 0, 0, 0, 224, 7, 0, 0, 0, 0, 0, 0];
        glBufferData(UNPACK, 16, bc1.as_ptr(), 0x88e0);
        glCompressedTexImage2D(TEX, 0, 0x83f1, 4, 4, 0, 8, null());
        glGetCompressedTexImage(TEX, 0, offset(8));
        glGetBufferSubData(PACK, 8, 8, bytes.as_mut_ptr());
        check("compressed", bytes[..8] == bc1[..8] && glGetError() == 0);
        glCompressedTexSubImage2D(TEX, 0, 0, 0, 4, 4, 0x83f1, 8, offset(8));
        glGetnCompressedTexImage(TEX, 0, 8, null_mut());
        glGetBufferSubData(PACK, 0, 8, bytes.as_mut_ptr());
        check(
            "compressed_update",
            bytes[..8] == bc1[8..] && glGetError() == 0,
        );
        glCompressedTexSubImage2D(TEX, 0, 0, 0, 4, 4, 0x83f1, 8, offset(9));
        check("compressed_source_overrun", glGetError() == 0x502);
        glGetCompressedTexImage(TEX, 0, offset(40));
        check("compressed_dest_overrun", glGetError() == 0x502);
        glBindBuffer(PACK, 0);
        glGetnCompressedTexImage(TEX, 0, 7, bytes.as_mut_ptr());
        check("compressed_capacity", glGetError() == 0x502);
        glGetTexImage(TEX, 0, RGBA, UBYTE, result.as_mut_ptr());
        check(
            "expanded",
            result.chunks_exact(4).all(|p| p == [0, 255, 0, 255]) && glGetError() == 0,
        );
        // Draw from two versions of the same PBO-backed texture, then
        // read directly into a padded PBO and inspect the mapped bytes.
        glBufferData(UNPACK, 8, null(), 0x88e0);
        glBufferSubDataARB(UNPACK, 0, 4, [0, 0, 255, 255].as_ptr());
        glBufferSubData(UNPACK, 4, 4, [0, 255, 0, 255].as_ptr());
        glTexParameteri(TEX, 0x2801, 0x2600);
        glTexParameteri(TEX, 0x2800, 0x2600);
        glTexImage2D(TEX, 0, 0x8058, 1, 1, 0, 0x80e1, 0x8367, null());
        glEnable(TEX);
        glClearColor(0., 0., 1., 1.);
        glClear(0x4000);
        for left in [-1., 0.] {
            if left == 0. {
                glTexSubImage2D(TEX, 0, 0, 0, 1, 1, RGBA, UBYTE, offset(4));
            }
            glBegin(4);
            let right = left + 1.;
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
        check("draw", glGetError() == 0);
        glBindBuffer(PACK, names[1]);
        const PITCH: usize = 68 * 4;
        const SKIP: usize = 16;
        const SIZE: usize = SKIP + 63 * PITCH + 64 * 4;
        glBufferData(PACK, SIZE as isize, null(), 0x88e1);
        let write = glMapBufferRange(PACK, 0, SIZE as isize, 2);
        if write.is_null() {
            check("map_write", false);
            ExitProcess(252)
        }
        // The entire pack store is mapped writable.
        write.write_bytes(0xb3, SIZE);
        check("map_write", glUnmapBuffer(PACK) == 1 && glGetError() == 0);
        glPixelStorei(0xd02, 68);
        glPixelStorei(0xd04, 2);
        glReadPixels(0, 0, 64, 64, RGBA, UBYTE, offset(8));
        check("read_frame", glGetError() == 0);
        let read = glMapBufferRange(PACK, 0, SIZE as isize, 1);
        if read.is_null() {
            check("map_read", false);
            ExitProcess(251)
        }
        // Inspect only the active read mapping, including every skipped byte.
        let frame = core::slice::from_raw_parts(read, SIZE);
        let mut pixels = true;
        let mut gaps = frame[..SKIP].iter().all(|v| *v == 0xb3);
        for (i, row) in frame[SKIP..].chunks(PITCH).enumerate() {
            for (x, p) in row[..256].chunks_exact(4).enumerate() {
                pixels &= p[..3] == if x < 32 { [255, 0, 0] } else { [0, 255, 0] };
            }
            if i < 63 {
                gaps &= row[256..].iter().all(|v| *v == 0xb3);
            }
        }
        check("pixel_colors", pixels);
        check("pixel_padding", gaps);
        check("map_read", glUnmapBuffer(PACK) == 1 && glGetError() == 0);
        glPixelStorei(0xd02, 0);
        glPixelStorei(0xd04, 0);
        glReadPixels(31, 0, 2, 1, 0x80e1, 0x1406, offset(4));
        let mut floats = [0f32; 8];
        glGetBufferSubData(PACK, 4, 32, floats.as_mut_ptr().cast());
        check(
            "float_frame",
            floats[..3] == [0., 0., 1.] && floats[4..7] == [0., 1., 0.] && glGetError() == 0,
        );
        check("present", SwapBuffers(dc) != 0);
        Sleep(500);
        check(
            "front",
            GetPixel(dc, 12, 16) == 0xff && GetPixel(dc, 48, 16) == 0xff00,
        );
        glDeleteTextures(1, &tex);
        glBindBuffer(PACK, names[0]);
        glDeleteBuffers(2, names.as_ptr());
        check(
            "unbind_both",
            integer(0x88ed) == 0 && integer(0x88ef) == 0 && glGetError() == 0,
        );
        let mut other = 0;
        glGenBuffersARB(1, &mut other);
        glBindBufferARB(PACK, other);
        glDeleteBuffersARB(1, &other);
        check(
            "arb_delete",
            other != 0 && integer(0x88ed) == 0 && glIsBufferARB(other) == 0 && glGetError() == 0,
        );
        check(
            "release",
            wglMakeCurrent(null_mut(), null_mut()) != 0 && wglDeleteContext(ctx) != 0,
        );
        check("destroy", ReleaseDC(w, dc) != 0 && DestroyWindow(w) != 0);
        ExitProcess(failures)
    }
}
