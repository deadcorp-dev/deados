//! DirectWrite 2 fallback with a caller-owned IDWriteTextAnalysisSource.
use super::{DWriteCreateFactory, H, UNKNOWN, record, release, w};
const FACTORY1: [u32; 4] = [0x30572f99, 0x41dbdac6, 0x86046ea1, 0x6a607e30];
const FACTORY3: [u32; 4] = [0x9a1b41c3, 0x466ad3bb, 0x67fefc87, 0x653b6a55];
const FACTORY2: [u32; 4] = [0x0439fc60, 0x4994ca44, 0x9a3aee8d, 0xec32b7f7];
const SOURCE: [u32; 4] = [0x688e1a58, 0x47c85094, 0xcefbc8ad, 0x2be90aa6];
static TEXT: [u16; 4] = w(b"XABC");
static LOCALE: [u16; 6] = w(b"en-US\0");

unsafe extern "system" fn query(this: H, iid: *const [u32; 4], out: *mut H) -> i32 {
    unsafe {
        if matches!(*iid, UNKNOWN | SOURCE) {
            *out = this;
            0
        } else {
            *out = 0;
            0x80004002u32 as i32
        }
    }
}
extern "system" fn retain(_: H) -> u32 {
    2
}
extern "system" fn drop_ref(_: H) -> u32 {
    1
}
unsafe extern "system" fn text(_: H, p: u32, out: *mut *const u16, n: *mut u32) -> i32 {
    unsafe {
        *n = 4u32.saturating_sub(p);
        *out = if p < 4 {
            TEXT.as_ptr().add(p as usize)
        } else {
            core::ptr::null()
        };
    }
    0
}
unsafe extern "system" fn before(_: H, p: u32, out: *mut *const u16, n: *mut u32) -> i32 {
    unsafe {
        *n = if p <= 4 { p } else { 0 };
        *out = if *n == 0 {
            core::ptr::null()
        } else {
            TEXT.as_ptr()
        };
    }
    0
}
extern "system" fn direction(_: H) -> u32 {
    0
}
unsafe extern "system" fn locale(_: H, p: u32, n: *mut u32, out: *mut *const u16) -> i32 {
    unsafe {
        *n = 4u32.saturating_sub(p);
        *out = LOCALE.as_ptr();
    }
    0
}
unsafe extern "system" fn digits(_: H, p: u32, n: *mut u32, out: *mut H) -> i32 {
    unsafe {
        *n = 4u32.saturating_sub(p);
        *out = 0;
    }
    0
}
pub(super) unsafe fn test(name: *const u16) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$v:expr) => {{
            let ok = $v;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let (mut f, mut one, mut id, mut other) = (0, 0, 0, 0);
        check!(
            "dw-factory2",
            DWriteCreateFactory(1, FACTORY2.as_ptr(), &mut f) == 0 && f != 0
        );
        if f == 0 {
            return failures;
        }
        check!(
            "dw-factory1",
            com!(f,0,i32,*const u32=>FACTORY1.as_ptr(),*mut H=>&mut one) == 0
                && one != 0
                && com!(one,0,i32,*const u32=>UNKNOWN.as_ptr(),*mut H=>&mut id) == 0
                && id != 0
                && com!(f,0,i32,*const u32=>UNKNOWN.as_ptr(),*mut H=>&mut other) == 0
                && id == other
        );
        release(id);
        release(other);
        release(one);
        let (mut three, mut catalog, mut family) = (0, 0, 0);
        check!(
            "dw-factory3",
            com!(f,0,i32,*const u32=>FACTORY3.as_ptr(),*mut H=>&mut three) == 0 && three != 0
        );
        if three != 0 {
            check!(
                "dw-local-catalog",
                com!(three,38,i32,i32=>0,*mut H=>&mut catalog,i32=>0) == 0
                    && catalog != 0
                    && com!(catalog,8,i32,u32=>0,*mut H=>&mut family) == 0
                    && family != 0
            );
            release(catalog);
            release(three);
            if family != 0 {
                check!("dw-local-font", com!(family,9,u32,u32=>0) == 2);
                release(family);
            }
        }
        let (mut sub, mut fallback) = (0, 0);
        check!(
            "dw-no-substitution",
            com!(f,22,i32,u32=>2,*const u16=>LOCALE.as_ptr(),i32=>1,*mut H=>&mut sub) == 0
                && sub != 0
        );
        release(sub);
        check!(
            "dw-fallback",
            com!(f,26,i32,*mut H=>&mut fallback) == 0 && fallback != 0
        );
        release(f);
        if fallback != 0 {
            let table = [
                query as *const (),
                retain as _,
                drop_ref as _,
                text as _,
                before as _,
                direction as _,
                locale as _,
                digits as _,
            ];
            let source = table.as_ptr();
            let (mut n, mut font, mut scale) = (0, 0, 0.0);
            check!(
                "dw-fallback-run",
                com!(fallback,3,i32,*const *const *const ()=>&source,u32=>1,u32=>3,H=>0,
                *const u16=>name,u32=>400,u32=>0,u32=>5,*mut u32=>&mut n,*mut H=>&mut font,*mut f32=>&mut scale)
                    == 0
                    && n == 3
                    && font != 0
                    && scale > 0.0
            );
            release(fallback);
            release(font);
        }
    }
    failures
}
