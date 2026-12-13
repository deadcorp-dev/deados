use super::{H, record};
#[link(name = "tbs", kind = "raw-dylib")]
unsafe extern "system" {
    fn Tbsi_GetDeviceInfo(bytes: u32, data: *mut u32) -> u32;
    fn Tbsi_Context_Create(params: H, out: H) -> u32;
    fn Tbsip_Context_Close(h: H) -> u32;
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
        let mut info = [0u32; 4];
        let code = Tbsi_GetDeviceInfo(16, info.as_mut_ptr());
        check!("tbs.info", code == 0x8028400f || code == 0 && info[0] == 1);
        check!("tbs.create", Tbsi_Context_Create(0, 0) == 0x80284002);
        check!("tbs.close", Tbsip_Context_Close(0) == 0x80284004);
    }
    failures
}
