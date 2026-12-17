//! Exercise the public DirectWrite vtables. No drawing or font
//! installation is needed. Family names are read from each local catalog.
use super::{H, record, w};
use core::ptr::null;
#[link(name = "dwrite", kind = "raw-dylib")]
unsafe extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const u32, out: *mut H) -> i32;
}
const FACTORY: [u32; 4] = [0xb859ee5a, 0x4b5bd838, 0xdc1ae8a2, 0x48db937d];
const UNKNOWN: [u32; 4] = [0, 0, 0xc0, 0x46000000];
// AMD64 slots and signatures from dwrite.h. Every call passes the interface
// pointer first, even methods returning an integer or floating point value.
macro_rules! com{
    ($obj:expr,$index:expr,$ret:ty $(,$ty:ty => $arg:expr)* $(,)?)=>{
        {
            let this=$obj;
            let table=*(this as *const *const usize);
            let f:unsafe extern "system" fn(H,$($ty),*)->$ret=core::mem::transmute(*table.add($index));
            f(this,$($arg),*)
        }
    }
}
#[path = "dwrite_custom.rs"]
mod custom;
#[path = "dwrite_fallback.rs"]
mod fallback;
unsafe fn release(h: H) {
    if h != 0 {
        unsafe { com!(h, 2, u32) };
    }
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let (mut shared, mut another, mut isolated, mut other) = (0, 0, 0, 0);
        check!(
            "dw-shared",
            DWriteCreateFactory(0, FACTORY.as_ptr(), &mut shared) == 0
                && shared != 0
                && DWriteCreateFactory(0, FACTORY.as_ptr(), &mut another) == 0
                && another == shared
        );
        if shared == 0 {
            return failures + 1;
        }
        check!(
            "dw-isolated",
            DWriteCreateFactory(1, FACTORY.as_ptr(), &mut isolated) == 0
                && isolated != 0
                && isolated != shared
        );
        // Compare canonical IUnknown pointers, not the address of a
        // different interface on the same COM object.
        let mut identity = 0;
        check!(
            "dw-identity",
            com!(shared,0,i32,*const u32=>UNKNOWN.as_ptr(),*mut H=>&mut other) == 0
                && other != 0
                && com!(another,0,i32,*const u32=>UNKNOWN.as_ptr(),*mut H=>&mut identity) == 0
                && identity == other
        );
        release(identity);
        release(other);
        other = 1;
        check!(
            "dw-interface",
            com!(shared,0,i32,*const u32=>[0;4].as_ptr(),*mut H=>&mut other)
                == 0x80004002u32 as i32
                && other == 0
        );
        let mut rendering = 0;
        check!(
            "dw-render",
            com!(shared,12,i32,f32=>1.9,f32=>0.7,f32=>0.6,u32=>1,u32=>4,*mut H=>&mut rendering)
                == 0
                && rendering != 0
        );
        if rendering != 0 {
            check!(
                "dw-render-values",
                com!(rendering, 3, f32) == 1.9
                    && com!(rendering, 4, f32) == 0.7
                    && com!(rendering, 5, f32) == 0.6
                    && com!(rendering, 6, u32) == 1
                    && com!(rendering, 7, u32) == 4
            );
            release(rendering);
        }
        let mut typography = 0;
        let mut feature = 0u64;
        let kern = 0x100000000 | u32::from_le_bytes(*b"kern") as u64;
        check!(
            "dw-features",
            com!(shared,16,i32,*mut H=>&mut typography) == 0
                && typography != 0
                && com!(typography,3,i32,u64=>kern) == 0
                && com!(typography, 4, u32) == 1
                && com!(typography,5,i32,u32=>0,*mut u64=>&mut feature) == 0
                && feature == kern
        );
        release(typography);
        let mut catalog = 0;
        check!(
            "dw-collection",
            com!(shared,3,i32,*mut H=>&mut catalog,i32=>0) == 0
                && catalog != 0
                && com!(catalog, 3, u32) > 0
        );
        if catalog != 0 {
            failures += installed(shared, catalog);
            release(catalog);
        }
        release(another);
        release(isolated);
        release(shared);
    }
    failures
}

unsafe fn installed(factory: H, catalog: H) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut family = 0;
        let mut names = 0;
        let mut name = [0u16; 256];
        let mut n = 0;
        let mut index = 0;
        let mut yes = 0;
        check!(
            "dw-family",
            com!(catalog,4,i32,u32=>0,*mut H=>&mut family) == 0
                && family != 0
                && com!(family, 4, u32) > 0
        );
        if family == 0 {
            return failures + 1;
        }
        check!(
            "dw-names",
            com!(family,6,i32,*mut H=>&mut names) == 0
                && names != 0
                && com!(names, 3, u32) > 0
                && com!(names,7,i32,u32=>0,*mut u32=>&mut n) == 0
                && n > 0
                && n < 256
                && com!(names,8,i32,u32=>0,*mut u16=>name.as_mut_ptr(),u32=>256) == 0
                && name[n as usize] == 0
        );
        release(names);
        failures += fallback::test(name.as_ptr());
        check!(
            "dw-lookup",
            com!(catalog,5,i32,*const u16=>name.as_ptr(),*mut u32=>&mut index,*mut i32=>&mut yes)
                == 0
                && yes != 0
                && index < com!(catalog, 3, u32)
        );
        check!(
            "dw-not-found",
            com!(catalog,5,i32,*const u16=>w(b"DeadOS Probe Absent 9230\0").as_ptr(),*mut u32=>&mut index,*mut i32=>&mut yes)
                == 0
                && yes == 0
                && index == u32::MAX
        );
        let mut format = 0;
        check!(
            "dw-format",
            com!(factory,15,i32,*const u16=>name.as_ptr(),H=>catalog,u32=>400,u32=>0,u32=>5,f32=>15.0,*const u16=>w(b"en-US\0").as_ptr(),*mut H=>&mut format)
                == 0
                && format != 0
        );
        if format != 0 {
            let mut buffer = [0u16; 256];
            check!(
                "dw-format-name",
                com!(format, 20, u32) == n
                    && com!(format,21,i32,*mut u16=>buffer.as_mut_ptr(),u32=>256) == 0
                    && (0..n as usize).all(|i| buffer[i] == name[i])
            );
            check!(
                "dw-format-values",
                com!(format, 22, u32) == 400
                    && com!(format, 23, u32) == 0
                    && com!(format, 24, u32) == 5
                    && com!(format, 25, f32) == 15.0
                    && com!(format, 26, u32) == 5
            );
            check!(
                "dw-format-set",
                com!(format,3,i32,u32=>2) == 0
                    && com!(format, 11, u32) == 2
                    && com!(format,8,i32,f32=>12.5) == 0
                    && com!(format, 16, f32) == 12.5
            );
            release(format);
        }
        let mut font = 0;
        check!(
            "dw-matching",
            com!(family,7,i32,u32=>400,u32=>5,u32=>0,*mut H=>&mut font) == 0 && font != 0
        );
        release(family);
        if font == 0 {
            return failures + 1;
        }
        let mut metrics = [0u16; 10];
        com!(font,11,(),*mut u16=>metrics.as_mut_ptr());
        check!("dw-metrics", metrics[0] >= 16 && metrics[1] > 0);
        check!(
            "dw-coverage",
            com!(font,12,i32,u32=>65,*mut i32=>&mut yes) == 0
        );
        let mut face = 0;
        check!(
            "dw-face",
            com!(font,13,i32,*mut H=>&mut face) == 0 && face != 0
        );
        release(font);
        if face == 0 {
            return failures + 1;
        }
        let mut glyph = 0;
        let total = com!(face, 9, u16);
        check!(
            "dw-index",
            total > 0
                && com!(face,11,i32,*const u32=>&65,u32=>1,*mut u16=>&mut glyph) == 0
                && glyph < total
                && (glyph != 0) == (yes != 0)
        );
        let mut gm = [0i32; 7];
        check!(
            "dw-advance",
            com!(face,10,i32,*const u16=>&glyph,u32=>1,*mut i32=>gm.as_mut_ptr(),i32=>0) == 0
                && gm[1] > 0
        );
        let mut aligned = [0u16; 10];
        check!(
            "dw-gdi-metrics",
            com!(face,16,i32,f32=>16.0,f32=>1.0,H=>0,*mut u16=>aligned.as_mut_ptr()) == 0
                && aligned[0] == metrics[0]
                && aligned[1] > 0
        );
        check!(
            "dw-gdi-glyph",
            com!(face,17,i32,f32=>16.0,f32=>1.0,H=>0,i32=>0,
            *const u16=>&glyph,u32=>1,*mut i32=>gm.as_mut_ptr(),i32=>0)
                == 0
                && gm[1] > 0
        );
        check!(
            "dw-gdi-natural",
            com!(face,17,i32,f32=>16.0,f32=>1.25,H=>0,i32=>1,
            *const u16=>&glyph,u32=>1,*mut i32=>gm.as_mut_ptr(),i32=>0)
                == 0
                && gm[1] > 0
        );
        let mut mode = 0;
        record(
            "dw-recommended",
            com!(face,15,i32,f32=>16.0,f32=>1.0,u32=>0,H=>0,*mut u32=>&mut mode) as u32,
        );
        let mut params = 0;
        check!(
            "dw-rec-mode",
            com!(factory,10,i32,*mut H=>&mut params) == 0
                && params != 0
                && com!(face,15,i32,f32=>16.0,f32=>1.0,u32=>0,H=>params,*mut u32=>&mut mode) == 0
                && (1..=6).contains(&mode)
        );
        release(params);
        #[repr(C)]
        struct Run {
            face: H,
            em: f32,
            count: u32,
            ids: *const u16,
            widths: *const f32,
            offsets: H,
            sideways: i32,
            bidi: u32,
        }
        let run = Run {
            face,
            em: 20.0,
            count: 1,
            ids: &glyph,
            widths: &12.0,
            offsets: 0,
            sideways: 0,
            bidi: 0,
        };
        let mut analysis = 0;
        check!(
            "dw-run",
            com!(factory,23,i32,*const Run=>&run,f32=>1.0,H=>0,u32=>4,u32=>0,f32=>4.0,f32=>24.0,*mut H=>&mut analysis)
                == 0
                && analysis != 0
        );
        if analysis != 0 {
            let mut rect = [1i32; 4];
            check!(
                "dw-run-empty",
                com!(analysis,3,i32,u32=>0,*mut i32=>rect.as_mut_ptr()) == 0 && rect == [0; 4]
            );
            let hr = com!(analysis,3,i32,u32=>1,*mut i32=>rect.as_mut_ptr());
            let [l, t, r, b] = rect;
            let size = (r - l) * (b - t) * 3;
            let mut pixels = [0u8; 8192];
            check!(
                "dw-run-bounds",
                hr == 0 && l < r && t < b && t < 24 && r > 4 && size > 0 && size < 8192
            );
            if size > 0 && size < 8192 {
                check!(
                    "dw-run-short",
                    com!(analysis,4,i32,u32=>1,*const i32=>rect.as_ptr(),*mut u8=>pixels.as_mut_ptr(),u32=>(size-1) as u32)
                        < 0
                );
                check!(
                    "dw-run-ink",
                    com!(analysis,4,i32,u32=>1,*const i32=>rect.as_ptr(),*mut u8=>pixels.as_mut_ptr(),u32=>size as u32)
                        == 0
                        && pixels[..size as usize].iter().any(|&v| v > 0)
                        && pixels[size as usize] == 0
                );
                let mut row = [0u8; 1024];
                let crop = [l + 1, t, r, t + 1];
                let width = ((r - l - 1) * 3) as usize;
                check!(
                    "dw-run-crop",
                    width > 0
                        && width < row.len()
                        && com!(analysis,4,i32,u32=>1,*const i32=>crop.as_ptr(),*mut u8=>row.as_mut_ptr(),u32=>width as u32)
                            == 0
                        && row[..width] == pixels[3..3 + width]
                );
                row.fill(0x5a);
                let outside = [r + 1, b + 1, r + 3, b + 3];
                check!(
                    "dw-run-outside",
                    com!(analysis,4,i32,u32=>1,*const i32=>outside.as_ptr(),*mut u8=>row.as_mut_ptr(),u32=>12)
                        == 0
                        && row[..12] == [0; 12]
                        && row[12] == 0x5a
                );
            }
            release(analysis);
        }
        let slant = [1.0f32, 0.0, -0.25, 1.0, 6.0, 0.0];
        let mut tilted = 0;
        check!(
            "dw-run-shear",
            com!(factory,23,i32,*const Run=>&run,f32=>1.0,*const f32=>slant.as_ptr(),u32=>4,u32=>0,f32=>4.0,f32=>24.0,*mut H=>&mut tilted)
                == 0
                && tilted != 0
        );
        if tilted != 0 {
            let mut area = [0i32; 4];
            let mut pixels = [0u8; 8192];
            check!(
                "dw-run-shear-ink",
                com!(tilted,3,i32,u32=>1,*mut i32=>area.as_mut_ptr()) == 0
                    && area[0] < area[2]
                    && area[1] < area[3]
                    && area[1] < 24
                    && com!(tilted,4,i32,u32=>1,*const i32=>area.as_ptr(),*mut u8=>pixels.as_mut_ptr(),u32=>8192)
                        == 0
                    && pixels.iter().any(|&v| v != 0)
            );
            release(tilted);
        }
        let mut table: *const u8 = null();
        let mut context = 0;
        let tag = u32::from_le_bytes(*b"head");
        check!(
            "dw-table",
            com!(face,12,i32,u32=>tag,*mut *const u8=>&mut table,*mut u32=>&mut n,*mut H=>&mut context,*mut i32=>&mut yes)
                == 0
                && yes != 0
                && n >= 54
                && !table.is_null()
                && u16::from_be_bytes([*table.add(18), *table.add(19)]) == metrics[0]
        );
        if yes != 0 {
            com!(face,13,(),H=>context)
        }
        let mut retrieved = 0;
        check!(
            "dw-face-lookup",
            com!(catalog,6,i32,H=>face,*mut H=>&mut retrieved) == 0 && retrieved != 0
        );
        let mut file = 0;
        let mut count = 0;
        check!(
            "dw-file-count",
            com!(face,4,i32,*mut u32=>&mut count,*mut H=>core::ptr::null_mut()) == 0 && count == 1
        );
        let mut empty = 0;
        check!(
            "dw-file-short",
            com!(face,4,i32,*mut u32=>&mut empty,*mut H=>&mut file) < 0 && file == 0
        );
        check!(
            "dw-file",
            com!(face,4,i32,*mut u32=>&mut count,*mut H=>&mut file) == 0 && file != 0
        );
        release(face);
        release(retrieved);
        if file == 0 {
            return failures + 1;
        }
        let (mut file_type, mut face_type, mut faces) = (0, 0, 0);
        check!(
            "dw-file-analyze",
            com!(file,5,i32,*mut i32=>&mut yes,*mut u32=>&mut file_type,
                *mut u32=>&mut face_type,*mut u32=>&mut faces)
                == 0
                && yes != 0
                && file_type != 0
                && faces != 0
        );
        let (mut key, mut loader, mut stream) = (null::<u8>(), 0, 0);
        check!(
            "dw-file-key",
            com!(file,3,i32,*mut *const u8=>&mut key,*mut u32=>&mut n) == 0
                && !key.is_null()
                && n != 0
        );
        check!(
            "dw-file-loader",
            com!(file,4,i32,*mut H=>&mut loader) == 0 && loader != 0
        );
        if loader == 0 || key.is_null() {
            release(file);
            release(loader);
            return failures + 1;
        }
        check!(
            "dw-stream",
            com!(loader,3,i32,*const u8=>key,u32=>n,*mut H=>&mut stream) == 0 && stream != 0
        );
        release(loader);
        release(file);
        if stream == 0 {
            return failures + 1;
        }
        let mut bytes = 0u64;
        check!(
            "dw-stream-size",
            com!(stream,5,i32,*mut u64=>&mut bytes) == 0 && bytes >= 12
        );
        let mut start = null::<u8>();
        context = 0;
        let hr = com!(stream,3,i32,*mut *const u8=>&mut start,u64=>0,u64=>12,*mut H=>&mut context);
        check!(
            "dw-stream-header",
            hr == 0
                && !start.is_null()
                && matches!(
                    core::slice::from_raw_parts(start, 4),
                    b"\0\x01\0\0" | b"OTTO" | b"ttcf"
                )
        );
        if hr == 0 {
            com!(stream,4,(),H=>context);
        }
        check!(
            "dw-stream-past-end",
            com!(stream,3,i32,*mut *const u8=>&mut start,u64=>bytes,u64=>1,*mut H=>&mut context)
                < 0
        );
        if file_type == 2 && faces == 1 {
            failures += custom::test(stream);
        }
        release(stream);
    }
    failures
}

#[unsafe(no_mangle)]
static _fltused: i32 = 0;
