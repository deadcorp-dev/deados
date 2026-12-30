//! A shadow-stack setting must preserve the separate child creation policy.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use win32::*;

const CET_USER_SHADOW_STACKS_ALWAYS_OFF: u64 = 2 << 28;
const PROCESS_USER_SHADOW_STACK_POLICY: u32 = 15;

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
    fn InitializeProcThreadAttributeList(
        list: *mut usize,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut usize,
        flags: u32,
        key: usize,
        value: *const u32,
        bytes: usize,
        old: usize,
        returned: usize,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut usize);
    fn GetProcessMitigationPolicy(h: Handle, class: u32, value: *mut u32, size: usize) -> i32;
}

#[repr(C)]
struct Extended {
    startup: StartupInfo,
    attributes: *mut usize,
}
const _: () = {
    assert!(core::mem::offset_of!(Extended, attributes) == size_of::<StartupInfo>());
    assert!(size_of::<Extended>() == size_of::<StartupInfo>() + size_of::<usize>());
};

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn finish(info: &ProcessInformation) -> u32 {
    unsafe {
        require(WaitForSingleObject(info.process, 30000) == 0, 60);
        let mut code = 0;
        require(GetExitCodeProcess(info.process, &mut code) != 0, 61);
        require(
            CloseHandle(info.thread) != 0 && CloseHandle(info.process) != 0,
            62,
        );
        code
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let cmd = GetCommandLineW();
        let mut image = [0u16; 512];
        let n = GetModuleFileNameW(null_mut(), image.as_mut_ptr(), 512);
        require(n > 0 && n < 512, 1);
        let mut info = ProcessInformation::new();
        if *cmd == '#' as u16 {
            let mode = *cmd.add(1);
            if mode == 'g' as u16 {
                ExitProcess(0)
            }
            let mut startup = StartupInfo::new();
            GetStartupInfoW(&mut startup);
            require(startup.flags & 0x100 != 0, 15);
            require(startup.standard_input == usize::MAX as Handle, 16);
            require(GetStdHandle((-10i32) as u32) == usize::MAX as Handle, 17);
            require(startup.standard_output == startup.standard_error, 18);
            require(SetEvent(startup.standard_output) != 0, 19);
            require(CloseHandle(startup.standard_output) != 0, 20);
            let mut observed = u32::MAX;
            let restricted = mode == '1' as u16;
            require(
                GetProcessMitigationPolicy(usize::MAX as Handle, 13, &mut observed, 4) != 0,
                11,
            );
            require(observed == u32::from(restricted), 12);
            observed = u32::MAX;
            require(
                GetProcessMitigationPolicy(
                    usize::MAX as Handle,
                    PROCESS_USER_SHADOW_STACK_POLICY,
                    &mut observed,
                    4,
                ) != 0,
                24,
            );
            require(observed & 1 == 0, 25);
            // Build 26100 permits either query grant. A wait-only handle
            // must not expose the policy or overwrite the output.
            for access in [0x400, 0x1000, 0x10_0000] {
                let process = OpenProcess(access, 0, GetCurrentProcessId());
                require(!process.is_null(), 27);
                let mut value = u32::MAX;
                let result = GetProcessMitigationPolicy(
                    process,
                    PROCESS_USER_SHADOW_STACK_POLICY,
                    &mut value,
                    4,
                );
                if access == 0x10_0000 {
                    require(result == 0 && GetLastError() == 5 && value == u32::MAX, 28);
                } else {
                    require(result != 0 && value == observed, 29);
                }
                require(CloseHandle(process) != 0, 30);
            }
            let mut marker = b"#g\0".map(u16::from);
            let ok = CreateProcessW(
                image.as_ptr(),
                marker.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &StartupInfo::new(),
                &mut info,
            );
            if ok != 0 {
                require(finish(&info) == 0 && !restricted, 13);
            } else {
                let error = GetLastError();
                require(restricted && error == 367, 1000 + error);
                require(info.process.is_null() && info.thread.is_null(), 14);
            }
            ExitProcess(0);
        }

        for policy in [1u32, 0] {
            let event = CreateEventW(null(), 1, 0, null());
            require(
                !event.is_null() && SetHandleInformation(event, 1, 1) != 0,
                21,
            );
            let mut storage = [0usize; 32];
            let mut bytes = size_of_val(&storage);
            let list = storage.as_mut_ptr();
            require(
                InitializeProcThreadAttributeList(list, 3, 0, &mut bytes) != 0,
                2,
            );
            let mitigation = [0u64, CET_USER_SHADOW_STACKS_ALWAYS_OFF];
            require(
                UpdateProcThreadAttribute(
                    list,
                    0,
                    0x20007,
                    mitigation.as_ptr().cast(),
                    size_of_val(&mitigation),
                    0,
                    0,
                ) != 0,
                26,
            );
            require(
                UpdateProcThreadAttribute(list, 0, 0x2000e, &policy, 4, 0, 0) != 0,
                3,
            );
            require(
                UpdateProcThreadAttribute(
                    list,
                    0,
                    0x20002,
                    (&raw const event).cast(),
                    size_of::<Handle>(),
                    0,
                    0,
                ) != 0,
                22,
            );
            let mut ex = Extended {
                startup: StartupInfo::new(),
                attributes: list,
            };
            ex.startup.size = size_of::<Extended>() as u32;
            ex.startup.flags = 0x180;
            ex.startup.standard_input = usize::MAX as Handle;
            ex.startup.standard_output = event;
            ex.startup.standard_error = event;
            let mut marker = [35u16, 48 + policy as u16, 0];
            let ok = CreateProcessW(
                image.as_ptr(),
                marker.as_mut_ptr(),
                null(),
                null(),
                1,
                0x80000,
                null(),
                null(),
                &ex.startup,
                &mut info,
            );
            let error = GetLastError();
            DeleteProcThreadAttributeList(list);
            require(ok != 0, 100 + error);
            let code = finish(&info);
            require(code == 0, code);
            require(
                WaitForSingleObject(event, 0) == 0 && CloseHandle(event) != 0,
                23,
            );
        }
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
