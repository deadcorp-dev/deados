//! Test-only ntdll.dll for the first native RISC-V programs, never installed
//! by a production image. DeadosProcessStart runs the executable's entry and
//! exits with its result. docs/RISCV.md describes the system call convention.
#![no_std]
use core::arch::naked_asm;

/// Arguments are already where the kernel expects them.
macro_rules! services {
    ($($name:ident = $number:literal;)*) => {$(
        #[unsafe(naked)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name() {
            naked_asm!("li t0, {}", "ecall", "ret", const $number)
        }
    )*};
}
services! {
    // NTSTATUS NtTerminateProcess(HANDLE Process, NTSTATUS Status)
    NtTerminateProcess = 0x2c;
    // NTSTATUS NtYieldExecution(void)
    NtYieldExecution = 0x46;
    // The provider's debug output: text, length, bytes per character
    DeadosDebugString = 0x101d;
    // No service has this number.
    DeadosUnknownService = 0xfff;
}

/// The kernel starts the first thread here. The TEB is in tp.
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn DeadosProcessStart() -> ! {
    naked_asm!(
        "ld t0, 0x60(tp)", // PEB
        "ld t0, 0x10(t0)", // Image base
        "lwu t1, 0x3c(t0)",
        "add t1, t0, t1",
        "lwu t1, 0x28(t1)", // Address of the entry point
        "add t0, t0, t1",
        "jalr t0",
        "mv a1, a0",
        "li a0, -1",
        "call {terminate}",
        "unimp",
        terminate = sym NtTerminateProcess,
    )
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
