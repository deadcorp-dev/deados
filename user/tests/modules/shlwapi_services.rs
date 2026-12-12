//! Freestanding Windows and DeadOS reference probe. Each failure has its own
//! exit code. The loader must resolve all named imports and SHLWAPI ordinal 29.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::ExitProcess;

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn GetFileAttributesExW(path: *const u16, level: i32, data: *mut u32) -> i32;
}

#[cfg_attr(
    target_arch = "x86",
    link(name = "shlwapi", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "shlwapi", kind = "raw-dylib"))]
unsafe extern "system" {
    #[link_ordinal(29)]
    fn IsCharSpaceW(ch: u16) -> i32;
    fn StrChrW(text: *const u16, ch: u16) -> *mut u16;
    fn StrCmpIW(a: *const u16, b: *const u16) -> i32;
    fn StrCmpNW(a: *const u16, b: *const u16, count: i32) -> i32;
    fn StrCmpNIW(a: *const u16, b: *const u16, count: i32) -> i32;
    fn StrToIntW(text: *const u16) -> i32;
    fn StrToIntExW(text: *const u16, flags: u32, out: *mut i32) -> i32;

    fn PathAddBackslashW(path: *mut u16) -> *mut u16;
    fn PathAddExtensionW(path: *mut u16, suffix: *const u16) -> i32;
    fn PathAppendW(path: *mut u16, more: *const u16) -> i32;
    fn PathCanonicalizeW(out: *mut u16, path: *const u16) -> i32;
    fn PathCombineW(out: *mut u16, dir: *const u16, name: *const u16) -> *mut u16;
    fn PathCommonPrefixW(a: *const u16, b: *const u16, out: *mut u16) -> i32;
    fn PathFileExistsW(path: *const u16) -> i32;
    fn PathFindExtensionW(path: *const u16) -> *mut u16;
    fn PathFindFileNameA(path: *const u8) -> *mut u8;
    fn PathFindFileNameW(path: *const u16) -> *mut u16;
    fn PathIsDirectoryW(path: *const u16) -> i32;
    fn PathIsFileSpecW(path: *const u16) -> i32;
    fn PathIsNetworkPathW(path: *const u16) -> i32;
    fn PathIsRelativeW(path: *const u16) -> i32;
    fn PathIsRootW(path: *const u16) -> i32;
    fn PathIsSameRootW(a: *const u16, b: *const u16) -> i32;
    fn PathIsUNCW(path: *const u16) -> i32;
    fn PathQuoteSpacesA(path: *mut u8);
    fn PathQuoteSpacesW(path: *mut u16);
    fn PathRemoveBackslashW(path: *mut u16) -> *mut u16;
    fn PathRemoveBlanksW(path: *mut u16);
    fn PathRemoveExtensionW(path: *mut u16);
    fn PathRemoveFileSpecW(path: *mut u16) -> i32;
    fn PathStripPathW(path: *mut u16);
    fn PathStripToRootW(path: *mut u16) -> i32;
    fn PathUnquoteSpacesW(path: *mut u16);

    fn PathCreateFromUrlA(url: *const u8, path: *mut u8, count: *mut u32, flags: u32) -> i32;
    fn PathIsURLA(url: *const u8) -> i32;
    fn PathIsURLW(url: *const u16) -> i32;
    fn UrlGetPartW(url: *const u16, out: *mut u16, count: *mut u32, kind: u32, flags: u32) -> i32;
    fn UrlIsW(url: *const u16, kind: u32) -> i32;
}

const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let mut at = 0;
    while at < text.len() {
        buffer[at] = text.as_bytes()[at] as u16;
        at += 1;
    }
    buffer
}

macro_rules! w {
    ($s:literal) => {
        wide::<{ $s.len() + 1 }>($s).as_ptr()
    };
}

macro_rules! check {
    ($code:literal, $value:expr) => {
        if !$value {
            ExitProcess($code)
        }
    };
}

fn equals(output: &[u16], expected: &str) -> bool {
    output
        .iter()
        .copied()
        .take_while(|&unit| unit != 0)
        .eq(expected.encode_utf16())
}

#[inline(never)]
unsafe fn strings() {
    unsafe {
        check!(1, IsCharSpaceW(0xa0) == 1 && IsCharSpaceW(0x2028) == 0);
        let value = wide::<8>("word");
        check!(
            2,
            StrChrW(value.as_ptr(), b'r' as u16) == value.as_ptr().add(2).cast_mut()
        );
        check!(3, StrChrW(value.as_ptr(), 0).is_null());
        check!(4, StrCmpIW(w!("File"), w!("file")) == 0);
        check!(5, StrCmpNW(w!("abc"), w!("aBc"), 2) == -1);
        check!(6, StrCmpNIW(w!("Abc"), w!("aBd"), 2) == 0);
        check!(
            7,
            StrToIntW(w!("-42rest")) == -42 && StrToIntW(w!("  -42rest")) == 0
        );
        let mut result = 0;
        check!(
            8,
            StrToIntExW(w!("-0xFFtail"), 1, &mut result) == 1 && result == 255
        );
        check!(
            9,
            StrToIntExW(w!("4294967297"), 0, &mut result) == 1 && result == 1
        );
        check!(
            10,
            StrToIntExW(w!("0x"), 1, &mut result) == 0 && result == 0
        );
    }
}

#[inline(never)]
unsafe fn paths() {
    unsafe {
        let mut out = wide::<260>("old");
        check!(
            11,
            PathCanonicalizeW(out.as_mut_ptr(), w!(r"C:\a\..\b\.\x")) == 1
                && equals(&out, r"C:\b\x")
        );
        check!(
            12,
            PathCanonicalizeW(out.as_mut_ptr(), w!(r"a\..\b")) == 1 && equals(&out, r"\b")
        );
        check!(
            13,
            PathCanonicalizeW(out.as_mut_ptr(), w!("c:/a/../b")) == 1 && equals(&out, "c:/a/../b")
        );
        check!(
            14,
            PathCombineW(out.as_mut_ptr(), w!(r"C:\dir"), w!(r"\x")) == out.as_mut_ptr()
                && equals(&out, r"C:\x")
        );
        check!(
            15,
            PathCombineW(out.as_mut_ptr(), out.as_ptr(), w!("leaf")) == out.as_mut_ptr()
                && equals(&out, r"C:\x\leaf")
        );
        check!(
            16,
            PathAppendW(out.as_mut_ptr(), w!(r"\next")) == 1 && equals(&out, r"C:\x\leaf\next")
        );
        check!(
            17,
            PathRemoveFileSpecW(out.as_mut_ptr()) == 1 && equals(&out, r"C:\x\leaf")
        );
        check!(
            18,
            PathStripToRootW(out.as_mut_ptr()) == 1 && equals(&out, "C:\\")
        );
        check!(
            19,
            PathRemoveBackslashW(out.as_mut_ptr()) == out.as_mut_ptr().add(2)
                && equals(&out, "C:\\")
        );
        check!(
            20,
            PathCommonPrefixW(w!(r"C:\dir\a"), w!(r"c:\DIR\b"), out.as_mut_ptr()) == 6
                && equals(&out, r"C:\dir")
        );
        check!(
            21,
            PathCommonPrefixW(w!("first"), w!("second"), out.as_mut_ptr()) == 0 && out[0] == 0
        );
        check!(
            22,
            PathIsRootW(w!(r"\\host\share")) == 1 && PathIsRootW(w!("\\\\host\\share\\")) == 0
        );
        check!(
            23,
            PathIsRelativeW(w!("/relative")) == 1 && PathIsRelativeW(w!("C:drive")) == 0
        );
        check!(
            24,
            PathIsUNCW(w!(r"\\host\share")) == 1 && PathIsNetworkPathW(w!(r"\\host\share")) == 1
        );
        check!(
            25,
            PathIsNetworkPathW(w!("C:\\")) == 0 && PathIsUNCW(w!("//host/share")) == 0
        );
        check!(
            26,
            PathIsSameRootW(w!(r"C:\a"), w!(r"c:\b")) == 1
                && PathIsSameRootW(w!(r"C:\a"), w!("c:b")) == 0
        );
        check!(
            27,
            PathIsFileSpecW(w!("folder/file")) == 1 && PathIsFileSpecW(w!(r"folder\file")) == 0
        );
        let mut full = [b'a' as u16; 260];
        full[259] = 0;
        check!(
            28,
            PathAddBackslashW(full.as_mut_ptr()).is_null() && full[259] == 0
        );
        check!(
            29,
            PathAddExtensionW(full.as_mut_ptr(), w!(".z")) == 0 && full[258] == b'a' as u16
        );
        check!(
            30,
            PathCombineW(out.as_mut_ptr(), null(), null()).is_null() && out[0] == 0
        );
    }
}

#[inline(never)]
unsafe fn names() {
    unsafe {
        let mut out = wide::<260>(r"C:\dir\test.log");
        let path = out.as_mut_ptr();
        check!(31, PathFindFileNameW(path) == path.add(7));
        check!(32, PathFindExtensionW(path) == path.add(11));
        let ansi = b"C:\\dir\\test.log\0";
        check!(
            33,
            PathFindFileNameA(ansi.as_ptr()) == ansi.as_ptr().add(7).cast_mut()
        );
        PathStripPathW(path);
        check!(34, equals(&out, "test.log"));
        PathRemoveExtensionW(path);
        check!(35, equals(&out, "test"));
        check!(
            36,
            PathAddExtensionW(path, null()) == 1 && equals(&out, "test.exe")
        );
        check!(
            37,
            PathAddExtensionW(path, w!(".new")) == 0 && equals(&out, "test.exe")
        );
        check!(
            38,
            PathAddBackslashW(path) == path.add(9) && equals(&out, "test.exe\\")
        );
        check!(
            39,
            PathRemoveBackslashW(path) == path.add(8) && equals(&out, "test.exe")
        );
        let mut quoted = wide::<260>("   with space  ");
        PathRemoveBlanksW(quoted.as_mut_ptr());
        PathQuoteSpacesW(quoted.as_mut_ptr());
        check!(40, equals(&quoted, "\"with space\""));
        PathUnquoteSpacesW(quoted.as_mut_ptr());
        check!(41, equals(&quoted, "with space"));
        let mut ascii = [0u8; 260];
        ascii[..5].copy_from_slice(b"a b c");
        PathQuoteSpacesA(ascii.as_mut_ptr());
        check!(42, &ascii[..8] == b"\"a b c\"\0");
        check!(
            43,
            PathFileExistsW(w!(r"C:\Windows\System32\kernel32.dll")) == 1
        );
        check!(44, PathIsDirectoryW(w!(r"C:\Windows\System32")) == 16);
        check!(
            45,
            PathIsDirectoryW(w!(r"C:\Windows\System32\kernel32.dll")) == 0
        );
        check!(
            46,
            PathFileExistsW(w!(r"C:\Windows\System32\deados-shlwapi-nonexistent-43e8")) == 0
        );
        let mut attributes = [0; 9];
        check!(
            47,
            GetFileAttributesExW(
                w!(r"C:\Windows\System32\kernel32.dll"),
                0,
                attributes.as_mut_ptr()
            ) == 1
                && attributes[0] & 16 == 0
                && attributes[8] != 0
        );
    }
}

#[inline(never)]
unsafe fn urls() {
    unsafe {
        check!(
            51,
            PathIsURLA(b"https://host/path\0".as_ptr()) == 1
                && PathIsURLA(b"D:/path\0".as_ptr()) == 0
        );
        check!(
            52,
            PathIsURLW(w!("file:///C:/x")) == 1 && PathIsURLW(w!("C:/x")) == 0
        );
        check!(
            53,
            UrlIsW(w!("mailto:local@host"), 1) == 1 && UrlIsW(w!("file:///C:/x"), 3) == 1
        );
        check!(
            54,
            UrlIsW(w!("https://host/dir/"), 5) == 1 && UrlIsW(w!("https://host?q=x"), 6) == 1
        );
        let url = wide::<64>("https://u:p@ExAMPle:80/a?q=3#t");
        let mut out = wide::<260>("old");
        let mut count = 1;
        check!(
            55,
            UrlGetPartW(url.as_ptr(), out.as_mut_ptr(), &mut count, 2, 0) as u32 == 0x80004003
                && count == 8
                && equals(&out, "old")
        );
        for (kind, flags, expected) in [
            (1, 0, "https"),
            (2, 1, "https:ExAMPle"),
            (3, 0, "u"),
            (4, 0, "p"),
            (5, 0, "80"),
            (6, 0, "q=3"),
        ] {
            count = 260;
            if UrlGetPartW(url.as_ptr(), out.as_mut_ptr(), &mut count, kind, flags) != 0
                || count != expected.len() as u32
                || !equals(&out, expected)
            {
                ExitProcess(55 + kind);
            }
        }
        let mut ansi = [0u8; 260];
        count = 1;
        let file = b"file:///C:/x%20y\0";
        check!(
            62,
            PathCreateFromUrlA(file.as_ptr(), ansi.as_mut_ptr(), &mut count, 0) as u32
                == 0x80004003
                && count == 7
                && ansi[0] == 0
        );
        check!(
            63,
            PathCreateFromUrlA(file.as_ptr(), ansi.as_mut_ptr(), &mut count, 0) == 0
                && count == 6
                && &ansi[..7] == b"C:\\x y\0"
        );
        count = 260;
        check!(
            64,
            PathCreateFromUrlA(
                b"file://server/share/x\0".as_ptr(),
                ansi.as_mut_ptr(),
                &mut count,
                0
            ) == 0
                && &ansi[..17] == b"\\\\server\\share\\x\0"
        );
        check!(
            65,
            PathCreateFromUrlA(b"https://host\0".as_ptr(), ansi.as_mut_ptr(), &mut count, 0) as u32
                == 0x80070057
        );
        check!(
            66,
            UrlGetPartW(url.as_ptr(), null_mut(), &mut count, 2, 0) as u32 == 0x80070057
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        strings();
        paths();
        names();
        urls();
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, length: usize) -> *mut c_void {
    for at in 0..length {
        unsafe { dst.cast::<u8>().add(at).write_volatile(value as u8) };
    }
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(
    dst: *mut c_void,
    src: *const c_void,
    length: usize,
) -> *mut c_void {
    for at in 0..length {
        unsafe {
            dst.cast::<u8>()
                .add(at)
                .write_volatile(src.cast::<u8>().add(at).read())
        };
    }
    dst
}
