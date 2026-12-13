use super::record;
#[link(name = "api-ms-win-core-realtime-l1-1-1", kind = "raw-dylib")]
unsafe extern "system" {
    fn QueryInterruptTimePrecise(value: *mut u64);
    fn QueryUnbiasedInterruptTimePrecise(value: *mut u64);
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn Sleep(ms: u32);
    fn GetTickCount64() -> u64;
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
        let (mut first, mut second, mut awake, mut after) = (0, 0, 0, 0);
        let before = GetTickCount64();
        QueryInterruptTimePrecise(&mut first);
        QueryUnbiasedInterruptTimePrecise(&mut awake);
        Sleep(25);
        QueryUnbiasedInterruptTimePrecise(&mut after);
        QueryInterruptTimePrecise(&mut second);
        let end = GetTickCount64();
        check!(
            "clock.precise",
            first >= before.saturating_sub(50) * 10000
                && second <= (end + 50) * 10000
                && second > first
        );
        check!(
            "clock.awake",
            after > awake && after <= second && after - awake <= second - first + 10000
        );
    }
    failures
}
