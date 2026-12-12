//! Same PE32 preemption probe on NT 10 WoW64 and DeadOS. It spins for 2^31
//! TSC ticks of wall time while checking general, XMM and segment
//! registers and the FS-relative TEB self pointer on every pass. A gap of at
//! least 2^20 ticks between passes counts as an interruption; at least one
//! is required, so run two copies pinned to one processor. Exit codes:
//! 42 pass, 0x10000001 register, 0x10000002 TEB, 0x10000004 selector,
//! 0x10000008 never interrupted. Imports kernel32!ExitProcess.
#![no_std]
#![no_main]
#![cfg(target_arch = "x86")]
use core::arch::naked_asm;

#[link(name = "kernel32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
}

#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn start() -> ! {
    naked_asm!(
        "sub esp, 16",
        "mov eax, fs:[0x18]",
        "mov [esp + 8], eax",
        "mov dword ptr [esp + 12], 0",
        "mov ebx, 0x13579bdf",
        "mov esi, 0x2468ace0",
        "mov edi, 0x0f1e2d3c",
        "mov ebp, 0x4b5a6978",
        "mov eax, 0x5a5a5a5a",
        "movd xmm1, eax",
        "mov eax, 0xa5a5a5a5",
        "movd xmm7, eax",
        "rdtsc",
        "mov [esp], eax",
        "mov ecx, eax",
        "2:",
        "cmp ebx, 0x13579bdf",
        "jne 4f",
        "cmp esi, 0x2468ace0",
        "jne 4f",
        "cmp edi, 0x0f1e2d3c",
        "jne 4f",
        "cmp ebp, 0x4b5a6978",
        "jne 4f",
        "movd eax, xmm1",
        "cmp eax, 0x5a5a5a5a",
        "jne 4f",
        "movd eax, xmm7",
        "cmp eax, 0xa5a5a5a5",
        "jne 4f",
        "mov eax, fs:[0x18]",
        "cmp eax, [esp + 8]",
        "jne 5f",
        "mov ax, cs",
        "cmp ax, 0x23",
        "jne 6f",
        "mov ax, ss",
        "cmp ax, 0x2b",
        "jne 6f",
        "mov ax, ds",
        "cmp ax, 0x2b",
        "jne 6f",
        "mov ax, es",
        "cmp ax, 0x2b",
        "jne 6f",
        "mov ax, fs",
        "cmp ax, 0x53",
        "jne 6f",
        "rdtsc",
        "mov edx, eax",
        "sub edx, ecx",
        "mov ecx, eax",
        "cmp edx, 0x100000",
        "jb 3f",
        "inc dword ptr [esp + 12]",
        "3:",
        "sub eax, [esp]",
        "cmp eax, 0x80000000",
        "jb 2b",
        "cmp dword ptr [esp + 12], 0",
        "je 7f",
        "push 42",
        "jmp 8f",
        "4:",
        "push 0x10000001",
        "jmp 8f",
        "5:",
        "push 0x10000002",
        "jmp 8f",
        "6:",
        "push 0x10000004",
        "jmp 8f",
        "7:",
        "push 0x10000008",
        "8:",
        "call {exit}",
        "ud2",
        exit = sym ExitProcess,
    )
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
