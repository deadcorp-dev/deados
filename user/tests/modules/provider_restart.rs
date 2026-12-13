use super::{H, record};
use core::ptr::{null, null_mut};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterApplicationRestart(command: *const u16, flags: u32) -> i32;
    fn GetApplicationRestartSettings(
        process: H,
        command: *mut u16,
        len: *mut u32,
        flags: *mut u32,
    ) -> i32;
    fn UnregisterApplicationRestart() -> i32;
}
pub unsafe fn test() -> u32 {
    unsafe {
        let mut size = 0;
        let mut flags = 99;
        let mut out = [0xaaaa; 16];
        let mut cmd = (*b"-x\0").map(u16::from);
        record(
            "restart.absent",
            GetApplicationRestartSettings(H::MAX, null_mut(), &mut size, &mut flags) as u32,
        );
        record("restart.empty", UnregisterApplicationRestart() as u32);
        record(
            "restart.register",
            RegisterApplicationRestart(cmd.as_ptr(), 3) as u32,
        );
        cmd[1] = 0;
        core::hint::black_box(&cmd);
        record(
            "restart.measure",
            GetApplicationRestartSettings(H::MAX, null_mut(), &mut size, &mut flags) as u32,
        );
        record("restart.need", size);
        record("restart.bits", flags);
        size = 1;
        record(
            "restart.small",
            GetApplicationRestartSettings(H::MAX, out.as_mut_ptr(), &mut size, &mut flags) as u32,
        );
        record("restart.short", size);
        record("restart.first", out[0] as u32);
        size = 16;
        record(
            "restart.read",
            GetApplicationRestartSettings(H::MAX, out.as_mut_ptr(), &mut size, &mut flags) as u32,
        );
        record("restart.size", size);
        record("restart.flag", flags);
        record("restart.copy", u32::from(out[..3] == [45, 120, 0]));
        record(
            "restart.flags",
            RegisterApplicationRestart(null(), 0x80000000) as u32,
        );
        record(
            "restart.reset",
            RegisterApplicationRestart(null(), 1) as u32,
        );
        size = 16;
        record(
            "restart.clear",
            GetApplicationRestartSettings(H::MAX, out.as_mut_ptr(), &mut size, &mut flags) as u32,
        );
        record("restart.n", size);
        record("restart.f", flags);
        let mut buf = [65u16; 1026];
        buf[1025] = 0;
        record(
            "restart.long",
            RegisterApplicationRestart(buf.as_ptr(), 15) as u32,
        );
        buf[1024] = 0;
        record(
            "restart.max",
            RegisterApplicationRestart(buf.as_ptr(), 15) as u32,
        );
        record("restart.delete", UnregisterApplicationRestart() as u32);
    }
    0
}
