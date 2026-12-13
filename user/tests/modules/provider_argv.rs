use super::{H, record, w};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LocalFree(h: H) -> H;
}
#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CommandLineToArgvW(text: *const u16, n: *mut i32) -> *mut *mut u16;
}
unsafe fn case(text: &[u16], expected: &[&[u16]]) -> bool {
    let mut count = 0;
    let args = unsafe { CommandLineToArgvW(text.as_ptr(), &mut count) };
    if args.is_null() {
        return false;
    }
    unsafe {
        let ok = count == expected.len() as i32
            && (*args.add(expected.len())).is_null()
            && expected.iter().enumerate().all(|(i, part)| {
                let p = *args.add(i);
                !p.is_null()
                    && (0..part.len()).all(|j| *p.add(j) == part[j])
                    && *p.add(part.len()) == 0
            });
        LocalFree(args as H) == 0 && ok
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
        check!(
            "argv.spaces",
            case(&w(b" xyz  a\0"), &[&[], &w(b"xyz"), &w(b"a")])
        );
        check!(
            "argv.executable",
            case(
                &w(b"\"abc def\"ghi j\0"),
                &[&w(b"abc def"), &w(b"ghi"), &w(b"j")]
            )
        );
        check!(
            "argv.trailing",
            case(&w(b"x \"a\"\"b\" c\0"), &[&w(b"x"), &w(b"a\"b c")])
        );
        check!(
            "argv.empty",
            case(&w(b"x \"\" a\tb\0"), &[&w(b"x"), &[], &w(b"a"), &w(b"b")])
        );
        check!(
            "argv.slashes",
            case(
                &w(b"x x\\\\\"a b\" c\0"),
                &[&w(b"x"), &w(b"x\\a b"), &w(b"c")]
            )
        );
        let mut path = [0u16; 512];
        let n = super::GetModuleFileNameW(0, path.as_mut_ptr(), 512) as usize;
        check!("argv.self", n > 0 && n < 512 && case(&[0], &[&path[..n]]));
    }
    failures
}
