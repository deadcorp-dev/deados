use super::{record, w};
#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn PathMatchSpecW(name: *const u16, spec: *const u16) -> i32;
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
    macro_rules! case {
        ($key:expr,$name:expr,$pattern:expr,$matched:expr) => {{
            let n = w($name);
            let p = w($pattern);
            check!(
                $key,
                unsafe { PathMatchSpecW(n.as_ptr(), p.as_ptr()) } == $matched
            );
        }};
    }
    case!("spec.list", b"C:\\test\\a.TXT\0", b"*.jpg;  *.txt\0", 1);
    case!("spec.full", b"a\\file\0", b"file\0", 0);
    case!("spec.all", b"README\0", b"*.*\0", 1);
    case!("spec.empty", b"file\0", b"\0", 1);
    case!("spec.dot", b"file\0", b"file.*\0", 0);
    case!("spec.one", b"file\0", b"file?\0", 1);
    case!("spec.two", b"file\0", b"file??\0", 0);
    case!("spec.backtrack", b"abc.abc\0", b"*b?.a*c\0", 1);
    case!("spec.trail", b"file\0", b"file ;*.txt\0", 0);
    case!("spec.repeat", b"ab\0", b"*b**\0", 0);
    failures
}
