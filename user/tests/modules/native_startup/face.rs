//! DirectWrite file-face lifetime through the public dwrite.h vtables.
use super::check;
type H = usize;
#[link(name = "dwrite", kind = "raw-dylib")]
unsafe extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const u32, out: *mut H) -> i32;
}
macro_rules! method {
    ($this:expr, $slot:literal, $result:ty $(,$ty:ty => $arg:expr)* $(,)?) => {{
        let table = *($this as *const *const usize);
        let f: unsafe extern "system" fn(H,$($ty),*) -> $result = core::mem::transmute(*table.add($slot));
        f($this,$($arg),*)
    }}
}
pub(super) unsafe fn run() {
    unsafe {
        let id = [0xb859ee5a, 0x4b5bd838, 0xdc1ae8a2, 0x48db937d];
        let (mut factory, mut catalog, mut family, mut font, mut original, mut file) =
            (0, 0, 0, 0, 0, 0);
        check(
            DWriteCreateFactory(0, id.as_ptr(), &mut factory) == 0 && factory != 0,
            84,
        );
        check(
            method!(factory,3,i32,*mut H=>&mut catalog,i32=>0) == 0 && catalog != 0,
            85,
        );
        let name = [84u16, 97, 104, 111, 109, 97, 0];
        let (mut index, mut found) = (0, 0);
        check(
            method!(catalog,5,i32,*const u16=>name.as_ptr(),*mut u32=>&mut index,*mut i32=>&mut found)
                == 0
                && found != 0,
            86,
        );
        check(
            method!(catalog,4,i32,u32=>index,*mut H=>&mut family) == 0 && family != 0,
            87,
        );
        check(
            method!(family,7,i32,u32=>400,u32=>5,u32=>0,*mut H=>&mut font) == 0 && font != 0,
            88,
        );
        check(
            method!(font,13,i32,*mut H=>&mut original) == 0 && original != 0,
            89,
        );
        let mut count = 1;
        check(
            method!(original,4,i32,*mut u32=>&mut count,*mut H=>&mut file) == 0
                && count == 1
                && file != 0,
            90,
        );
        let glyphs = method!(original, 9, u16);
        let mut face = 0;
        check(
            method!(factory,9,i32,u32=>1,u32=>1,*const H=>&file,u32=>0,u32=>0,*mut H=>&mut face)
                == 0
                && face != 0,
            91,
        );
        for h in [file, original, font, family, catalog, factory] {
            method!(h, 2, u32);
        }
        check(glyphs > 0 && method!(face, 9, u16) == glyphs, 92);
        let mut other = 0;
        check(
            method!(face,4,i32,*mut u32=>&mut count,*mut H=>&mut other) == 0
                && count == 1
                && other != 0,
            93,
        );
        method!(face, 2, u32);
        let mut key = core::ptr::null();
        let mut bytes = 0;
        check(
            method!(other,3,i32,*mut *const u8=>&mut key,*mut u32=>&mut bytes) == 0
                && !key.is_null()
                && bytes > 0,
            94,
        );
        method!(other, 2, u32);
    }
}
