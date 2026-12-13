//! Local live memory counter, close semantics and invalid paths.
use super::{H, record, w};
use core::ptr::{null, null_mut};
#[link(name = "pdh", kind = "raw-dylib")]
unsafe extern "system" {
    fn PdhOpenQueryW(source: *const u16, data: H, q: *mut H) -> u32;
    fn PdhAddEnglishCounterW(q: H, name: *const u16, data: H, c: *mut H) -> u32;
    fn PdhCollectQueryData(q: H) -> u32;
    fn PdhRemoveCounter(c: H) -> u32;
    fn PdhCloseQuery(q: H) -> u32;
    fn PdhGetFormattedCounterValue(c: H, f: u32, kind: *mut u32, value: *mut u64) -> u32;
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
        let (mut q, mut c, mut t) = (0, 0, 0);
        let mut v = [0u64; 2];
        check!("pdh.open", PdhOpenQueryW(null(), 0, &mut q) == 0 && q != 0);
        check!("pdh.empty", PdhCollectQueryData(q) == 0x800007d5);
        check!(
            "pdh.path",
            PdhAddEnglishCounterW(q, w(b"invalid\0").as_ptr(), 0, &mut c) == 0xc0000bc0 && c == 0
        );
        check!(
            "pdh.unknown",
            PdhAddEnglishCounterW(q, w(b"\\Memory\\AbsentCounter123\0").as_ptr(), 0, &mut c)
                == 0xc0000bb9
        );
        check!(
            "pdh.add",
            PdhAddEnglishCounterW(q, w(b"\\Memory\\Available Bytes\0").as_ptr(), 0, &mut c) == 0
                && c != 0
        );
        check!("pdh.collect", PdhCollectQueryData(q) == 0);
        check!(
            "pdh.read",
            PdhGetFormattedCounterValue(c, 0x400, &mut t, v.as_mut_ptr()) == 0
                && t == 0x10100
                && v[0] as u32 == 0
                && v[1] > 0
        );
        check!(
            "pdh.remove",
            PdhRemoveCounter(c) == 0 && PdhCollectQueryData(q) == 0x800007d5
        );
        check!(
            "pdh.time",
            PdhAddEnglishCounterW(q, w(b"\\System\\System Up Time\0").as_ptr(), 0, &mut c) == 0
                && PdhCollectQueryData(q) == 0
                && PdhGetFormattedCounterValue(c, 0x400, null_mut(), v.as_mut_ptr()) == 0
                && v[1] > 0
        );
        check!("pdh.close", PdhCloseQuery(q) == 0);
        check!(
            "pdh.retire",
            PdhCloseQuery(q) == 0xc0000bbc && PdhRemoveCounter(c) == 0xc0000bbc
        );
    }
    failures
}
