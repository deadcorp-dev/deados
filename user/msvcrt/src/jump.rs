//! AMD64 setjmp.h layout, asserted in deados_bindings::exception.
//! Capture the caller before any compiler prologue. A nonzero frame uses
//! the existing NT targeted unwind path so intervening finally blocks run.
use core::{arch::naked_asm, ptr};
use deados_bindings::{Context, ExceptionRecord, JumpBuffer, RtlUnwindEx};
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _setjmp(_: *mut JumpBuffer, _: usize) -> i32 {
    naked_asm!(
        "mov [rcx],rdx",
        "mov [rcx+8],rbx",
        "lea rax,[rsp+8]",
        "mov [rcx+16],rax",
        "mov [rcx+24],rbp",
        "mov [rcx+32],rsi",
        "mov [rcx+40],rdi",
        "mov [rcx+48],r12",
        "mov [rcx+56],r13",
        "mov [rcx+64],r14",
        "mov [rcx+72],r15",
        "mov rax,[rsp]",
        "mov [rcx+80],rax",
        "stmxcsr [rcx+88]",
        "fnstcw [rcx+92]",
        "movdqu [rcx+96], xmm6",
        "movdqu [rcx+112], xmm7",
        "movdqu [rcx+128], xmm8",
        "movdqu [rcx+144], xmm9",
        "movdqu [rcx+160], xmm10",
        "movdqu [rcx+176], xmm11",
        "movdqu [rcx+192], xmm12",
        "movdqu [rcx+208], xmm13",
        "movdqu [rcx+224], xmm14",
        "movdqu [rcx+240], xmm15",
        "xor eax,eax",
        "ret"
    )
}
#[unsafe(naked)]
unsafe extern "C" fn direct(_: *const JumpBuffer, _: i32) -> ! {
    naked_asm!(
        "mov eax,edx",
        "mov rbx,[rcx+8]",
        "mov rbp,[rcx+24]",
        "mov rsi,[rcx+32]",
        "mov rdi,[rcx+40]",
        "mov r12,[rcx+48]",
        "mov r13,[rcx+56]",
        "mov r14,[rcx+64]",
        "mov r15,[rcx+72]",
        "ldmxcsr [rcx+88]",
        "fldcw [rcx+92]",
        "movdqu xmm6, [rcx+96]",
        "movdqu xmm7, [rcx+112]",
        "movdqu xmm8, [rcx+128]",
        "movdqu xmm9, [rcx+144]",
        "movdqu xmm10, [rcx+160]",
        "movdqu xmm11, [rcx+176]",
        "movdqu xmm12, [rcx+192]",
        "movdqu xmm13, [rcx+208]",
        "movdqu xmm14, [rcx+224]",
        "movdqu xmm15, [rcx+240]",
        "mov rsp,[rcx+16]",
        "jmp qword ptr [rcx+80]"
    )
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn longjmp(buf: *const JumpBuffer, v: i32) -> ! {
    let value = if v == 0 { 1 } else { v };
    unsafe {
        if (*buf).frame == 0 {
            direct(buf, value)
        }
        let mut record: ExceptionRecord = core::mem::zeroed();
        record.code = 0x80000026;
        record.count = 1;
        record.information[0] = buf as usize;
        let mut context: Context = core::mem::zeroed();
        RtlUnwindEx(
            (*buf).frame as _,
            (*buf).rip as _,
            &mut record,
            value as isize as _,
            &mut context,
            ptr::null_mut(),
        )
    }
}
