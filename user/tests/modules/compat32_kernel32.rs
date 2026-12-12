//! Test-only PE32 kernel32.dll paired with compat32_ntdll.rs. Its import of
//! ntdll!NtTerminateProcess exercises PE32 DLL-to-DLL binding.
#![no_std]
#![cfg(target_arch = "x86")]

#[link(name = "ntdll", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn NtTerminateProcess(process: isize, status: i32) -> i32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExitProcess(code: u32) -> ! {
    unsafe {
        NtTerminateProcess(-1, code as i32);
    }
    loop {
        core::hint::spin_loop()
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
