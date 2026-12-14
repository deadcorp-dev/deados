// deados_consolidate(context, callback, record): call callback(record) from a
// frame whose unwind codes describe the target CONTEXT. Unwinding from inside
// the callback therefore continues at the target frame, skipping the frames of
// the unwind that is being consolidated. Adapted from Wine
// call_consolidate_callback; see unwind/dispatch.rs for attribution.
// Frame: shadow space 0x00, RBX..R15 0x20, XMM6..XMM15 0x60, machine frame 0x100.
.text
.p2align 4
.globl deados_consolidate
.seh_proc deados_consolidate
deados_consolidate:
sub rsp, 0x128
.seh_pushframe
.seh_stackalloc 0x100
.seh_savereg rbx, 0x20
.seh_savereg rbp, 0x28
.seh_savereg rsi, 0x30
.seh_savereg rdi, 0x38
.seh_savereg r12, 0x40
.seh_savereg r13, 0x48
.seh_savereg r14, 0x50
.seh_savereg r15, 0x58
.seh_savexmm xmm6, 0x60
.seh_savexmm xmm7, 0x70
.seh_savexmm xmm8, 0x80
.seh_savexmm xmm9, 0x90
.seh_savexmm xmm10, 0xa0
.seh_savexmm xmm11, 0xb0
.seh_savexmm xmm12, 0xc0
.seh_savexmm xmm13, 0xd0
.seh_savexmm xmm14, 0xe0
.seh_savexmm xmm15, 0xf0
.seh_endprologue
mov rax, [rcx + {rip}]
mov [rsp + 0x100], rax
mov rax, [rcx + {gpr} + 4 * 8]
mov [rsp + 0x118], rax
mov rax, [rcx + {gpr} + 3 * 8]
mov [rsp + 0x20], rax
mov rax, [rcx + {gpr} + 5 * 8]
mov [rsp + 0x28], rax
mov rax, [rcx + {gpr} + 6 * 8]
mov [rsp + 0x30], rax
mov rax, [rcx + {gpr} + 7 * 8]
mov [rsp + 0x38], rax
mov rax, [rcx + {gpr} + 12 * 8]
mov [rsp + 0x40], rax
mov rax, [rcx + {gpr} + 13 * 8]
mov [rsp + 0x48], rax
mov rax, [rcx + {gpr} + 14 * 8]
mov [rsp + 0x50], rax
mov rax, [rcx + {gpr} + 15 * 8]
mov [rsp + 0x58], rax
movups xmm0, [rcx + {xmm}]
movups [rsp + 0x60], xmm0
movups xmm0, [rcx + {xmm} + 16]
movups [rsp + 0x70], xmm0
movups xmm0, [rcx + {xmm} + 32]
movups [rsp + 0x80], xmm0
movups xmm0, [rcx + {xmm} + 48]
movups [rsp + 0x90], xmm0
movups xmm0, [rcx + {xmm} + 64]
movups [rsp + 0xa0], xmm0
movups xmm0, [rcx + {xmm} + 80]
movups [rsp + 0xb0], xmm0
movups xmm0, [rcx + {xmm} + 96]
movups [rsp + 0xc0], xmm0
movups xmm0, [rcx + {xmm} + 112]
movups [rsp + 0xd0], xmm0
movups xmm0, [rcx + {xmm} + 128]
movups [rsp + 0xe0], xmm0
movups xmm0, [rcx + {xmm} + 144]
movups [rsp + 0xf0], xmm0
mov rcx, r8
call rdx
// Not an epilogue start: a walk from the return address must use the codes.
nop
add rsp, 0x128
ret
.seh_endproc
