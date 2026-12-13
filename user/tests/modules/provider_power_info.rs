use super::{H, record};
#[link(name = "powrprof", kind = "raw-dylib")]
unsafe extern "system" {
    fn PowerDeterminePlatformRoleEx(v: u32) -> u32;
    fn CallNtPowerInformation(level: u32, input: H, n: u32, out: *mut u32, len: u32) -> i32;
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
        let mut status = u32::MAX;
        check!("power.v1", PowerDeterminePlatformRoleEx(1) <= 7);
        check!("power.v2", PowerDeterminePlatformRoleEx(2) <= 8);
        check!(
            "power.input",
            CallNtPowerInformation(16, &raw const status as H, 4, &mut status, 4) as u32
                == 0xc000000d
        );
        check!(
            "power.short",
            CallNtPowerInformation(16, 0, 0, &mut status, 1) as u32 == 0xc0000023
        );
        check!(
            "power.state",
            CallNtPowerInformation(16, 0, 0, &mut status, 4) == 0 && status != u32::MAX
        );
    }
    failures
}
