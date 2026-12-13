//! OLE Automation ownership, lengths and array bounds.
use super::{H, record};
#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SysAllocStringByteLen(p: *const u8, n: u32) -> H;
    fn SysStringByteLen(p: H) -> u32;
    fn SysStringLen(p: H) -> u32;
    fn SysFreeString(p: H);
    fn VarBstrCmp(a: H, b: H, locale: u32, flags: u32) -> i32;
    fn VariantCopy(out: *mut H, src: *const H) -> i32;
    fn VariantClear(v: *mut H) -> i32;
    fn SafeArrayCreateVector(t: u16, lower: i32, n: u32) -> H;
    fn SafeArrayDestroy(a: H) -> i32;
    fn SafeArrayGetLBound(a: H, d: u32, out: *mut i32) -> i32;
    fn SafeArrayGetUBound(a: H, d: u32, out: *mut i32) -> i32;
    fn SafeArrayGetDim(a: H) -> u32;
    fn SafeArrayGetVartype(a: H, out: *mut u16) -> i32;
    fn SafeArrayPutElement(a: H, idx: *const i32, p: H) -> i32;
    fn SafeArrayGetElement(a: H, idx: *const i32, p: H) -> i32;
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
        let bytes = b"A\0B\0C";
        let src = SysAllocStringByteLen(bytes.as_ptr(), 5);
        check!(
            "auto.bytes",
            src != 0
                && SysStringByteLen(src) == 5
                && SysStringLen(src) == 2
                && core::slice::from_raw_parts(src as *const u8, 5) == bytes
        );
        check!("auto.null", SysStringByteLen(0) == 0);
        let mut copy = [0usize; 3];
        let mut original = [8usize, src, 0];
        check!(
            "auto.copy",
            VariantCopy(copy.as_mut_ptr(), original.as_ptr()) == 0
                && copy[0] == 8
                && copy[1] != 0
                && copy[1] != src
                && SysStringByteLen(copy[1]) == 5
        );
        check!(
            "auto.alias",
            VariantCopy(copy.as_mut_ptr(), copy.as_ptr()) == 0 && copy[0] == 8
        );
        check!(
            "auto.clear",
            VariantClear(original.as_mut_ptr()) == 0 && VariantClear(copy.as_mut_ptr()) == 0
        );
        let a = SafeArrayCreateVector(8, -2, 3);
        if a == 0 {
            return failures + 1;
        }
        let (mut n, mut kind) = (0, 0);
        check!(
            "auto.descriptor",
            SafeArrayGetDim(a) == 1 && SafeArrayGetVartype(a, &mut kind) == 0 && kind == 8
        );
        check!(
            "auto.bounds",
            SafeArrayGetLBound(a, 1, &mut n) == 0
                && n == -2
                && SafeArrayGetUBound(a, 1, &mut n) == 0
                && n == 0
        );
        check!(
            "auto.dimension",
            SafeArrayGetLBound(a, 2, &mut n) as u32 == 0x8002000b
        );
        let input = SysAllocStringByteLen(bytes.as_ptr(), 4);
        let mut output = 0usize;
        check!("auto.put", SafeArrayPutElement(a, &-1, input) == 0);
        check!(
            "auto.get",
            SafeArrayGetElement(a, &-1, (&raw mut output) as H) == 0
                && output != 0
                && output != input
        );
        check!(
            "auto.badindex",
            SafeArrayPutElement(a, &-3, input) as u32 == 0x8002000b
        );
        check!("auto.destroy", SafeArrayDestroy(a) == 0);
        check!(
            "auto.compare",
            VarBstrCmp(input, output, 0x409, 0) == 1 && VarBstrCmp(0, output, 0x409, 0) == 0
        );
        SysFreeString(input);
        SysFreeString(output);
    }
    failures
}
