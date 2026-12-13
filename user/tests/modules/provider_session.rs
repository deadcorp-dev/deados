//! Query the identity of our own session without assuming its numeric ID.
use super::{GetCurrentProcessId, H, ProcessIdToSessionId, record};
#[link(name = "wtsapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WTSQuerySessionInformationW(
        server: H,
        session: u32,
        class: u32,
        out: *mut H,
        n: *mut u32,
    ) -> i32;
    fn WTSFreeMemory(data: H);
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
        let mut id = u32::MAX;
        let mut p = 0;
        let mut n = 0;
        check!(
            "wts.session",
            ProcessIdToSessionId(GetCurrentProcessId(), &mut id) != 0
                && WTSQuerySessionInformationW(0, u32::MAX, 4, &mut p, &mut n) != 0
                && p != 0
                && n == 4
                && *(p as *const u32) == id
        );
        WTSFreeMemory(p);
        p = 0;
        check!(
            "wts.state",
            WTSQuerySessionInformationW(0, id, 8, &mut p, &mut n) != 0
                && p != 0
                && n == 4
                && *(p as *const u32) <= 9
        );
        WTSFreeMemory(p);
        p = 0;
        check!(
            "wts.protocol",
            WTSQuerySessionInformationW(0, id, 16, &mut p, &mut n) != 0
                && p != 0
                && n == 2
                && *(p as *const u16) <= 2
        );
        WTSFreeMemory(p);
    }
    failures
}
