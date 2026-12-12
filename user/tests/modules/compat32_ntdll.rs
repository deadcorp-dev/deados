//! Test-only PE32 ntdll.dll for DeadOS 32-bit process admission; not WOW64
//! and never installed by the production image. DeadosProcessStart runs the
//! executable entry from PEB32 and exits with its result. System services
//! use the compatibility convention: EAX holds the service number, the four
//! register arguments are 64-bit values at [ESP+8..ESP+40), and INT 0x2E
//! enters the kernel. Handles are sign-extended like the x64 values.
#![no_std]
#![cfg(target_arch = "x86")]
use core::arch::naked_asm;

/// NTSTATUS NTAPI NtTerminateProcess(HANDLE Process, NTSTATUS Status)
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtTerminateProcess(_process: isize, _status: i32) -> i32 {
    naked_asm!(
        "push ebp",
        "mov ebp, esp",
        "sub esp, 40",
        "mov eax, [ebp + 8]",
        "cdq",
        "mov [esp + 8], eax",
        "mov [esp + 12], edx",
        "mov eax, [ebp + 12]",
        "cdq",
        "mov [esp + 16], eax",
        "mov [esp + 20], edx",
        "mov eax, 0x2c",
        "int 0x2e",
        "leave",
        "ret 8",
    )
}

/// Kernel-selected initial IP. EDI keeps the caller's ESP so an entry with
/// either cdecl or stdcall cleanup returns to a known stack.
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn DeadosProcessStart() -> ! {
    naked_asm!(
        "mov eax, fs:[0x30]",
        "mov eax, [eax + 8]",
        "mov ecx, [eax + 0x3c]",
        "mov ecx, [eax + ecx + 0x28]",
        "add eax, ecx",
        "mov edi, esp",
        "call eax",
        "mov esp, edi",
        "push eax",
        "push -1",
        "call {terminate}",
        "ud2",
        terminate = sym NtTerminateProcess,
    )
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
