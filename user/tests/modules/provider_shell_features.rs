//! SHLWAPI name and SDK import ordinal for the AMD64 workstation profile.
use super::record;
#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(162)]
    fn load_type(id: *const u32, major: u16, minor: u16, lcid: u32, out: *mut usize) -> i32;
}
#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(219)]
    fn query(obj: *mut usize, entries: *const usize, target: *const u32, result: *mut usize)
    -> i32;
    fn IsOS(feature: u32) -> i32;
    #[link_ordinal(437)]
    fn by_ordinal(feature: u32) -> i32;
}
unsafe extern "system" fn retain(this: *mut usize) -> u32 {
    unsafe {
        *this.add(1) += 1;
        *this.add(1) as u32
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
        check!("shell.nt", IsOS(1) != 0 && IsOS(0) == 0);
        check!("shell.nt4", IsOS(3) != 0);
        check!("shell.xp", IsOS(18) != 0);
        check!("shell.2000", IsOS(7) != 0);
        check!("shell.workstation", IsOS(20) != 0 && IsOS(29) == 0);
        check!("shell.native", IsOS(30) == 0);
        check!(
            "shell.ordinal",
            by_ordinal(1) != 0 && by_ordinal(0) == 0 && by_ordinal(28) == IsOS(28)
        );
        let mut library = 1;
        check!(
            "shell.unregistered",
            load_type([0u32; 4].as_ptr(), 1, 0, 0, &mut library) as u32 == 0x8002801d
                && library == 0
        );
        let unknown = [0u32, 0, 0xc0, 0x46000000];
        let first = [0x11111111u32, 1, 2, 3];
        let second = [0x22222222u32, 1, 2, 3];
        let absent = [0x33333333u32, 1, 2, 3];
        let vt = [0usize, retain as *const () as usize, 0];
        let table = [
            first.as_ptr() as usize,
            8,
            second.as_ptr() as usize,
            24,
            0,
            0,
        ];
        let mut object = [0usize, vt.as_ptr() as usize, 1, vt.as_ptr() as usize, 1];
        let base = object.as_mut_ptr();
        let mut result = 0;
        check!(
            "shell.qi-unknown",
            query(base, table.as_ptr(), unknown.as_ptr(), &mut result) == 0
                && result == base.add(1) as usize
                && object[2] == 2
        );
        check!(
            "shell.qi-offset",
            query(base, table.as_ptr(), second.as_ptr(), &mut result) == 0
                && result == base.add(3) as usize
                && object[4] == 2
        );
        check!(
            "shell.qi-missing",
            query(base, table.as_ptr(), absent.as_ptr(), &mut result) as u32 == 0x80004002
                && result == 0
                && object[2] == 2
                && object[4] == 2
        );
    }
    failures
}
