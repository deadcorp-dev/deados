.text
.globl SehFrame
.globl SehInside
.globl SehCatch
.globl SehScopes
.seh_proc SehFrame
SehFrame:
push rbx
.seh_pushreg rbx
sub rsp, 64
.seh_stackalloc 64
.seh_handler seh_language, @except, @unwind
.seh_endprologue
mov rbx, 0x778899aabbccddee
mov [rsp + 40], rbx
SehBegin:
mov rcx, rsp
lea rdx, [rip + SehInside]
lea r8, [rip + SehScopes]
call seh_trigger
SehInside:
mov ecx, 2250
call qword ptr [rip + __imp_ExitProcess]
SehEnd:
nop
SehCatch:
mov rcx, rsp
mov rdx, rax
mov r8, rbx
mov r9, [rsp + 40]
call seh_landed
add rsp, 64
pop rbx
ret
.seh_handlerdata
SehScopes:
.long 2
.rva SehBegin, SehEnd, seh_finally
.long 0
.rva SehBegin, SehEnd, seh_filter, SehCatch
.text
.seh_endproc

.globl RestoreProbe
.globl RestoreAfter
.seh_proc RestoreProbe
RestoreProbe:
push rbx
.seh_pushreg rbx
push rbp
.seh_pushreg rbp
push rsi
.seh_pushreg rsi
push rdi
.seh_pushreg rdi
push r12
.seh_pushreg r12
push r13
.seh_pushreg r13
push r14
.seh_pushreg r14
push r15
.seh_pushreg r15
sub rsp, 1800
.seh_stackalloc 1800
.seh_endprologue
fxsave64 [rsp + 1280]
lea rcx, [rsp + 32]
call qword ptr [rip + __imp_RtlCaptureContext]
lea rcx, [rsp + 32]
call prepare_restore
lea rcx, [rsp + 32]
xor edx, edx
call qword ptr [rip + __imp_RtlRestoreContext]
ud2
RestoreAfter:
mov [rip + restore_results + 0*8], rax
mov [rip + restore_results + 1*8], rcx
mov [rip + restore_results + 2*8], rdx
mov [rip + restore_results + 3*8], rbx
mov [rip + restore_results + 4*8], rsp
mov [rip + restore_results + 5*8], rbp
mov [rip + restore_results + 6*8], rsi
mov [rip + restore_results + 7*8], rdi
mov [rip + restore_results + 8*8], r8
mov [rip + restore_results + 9*8], r9
mov [rip + restore_results + 10*8], r10
mov [rip + restore_results + 11*8], r11
mov [rip + restore_results + 12*8], r12
mov [rip + restore_results + 13*8], r13
mov [rip + restore_results + 14*8], r14
mov [rip + restore_results + 15*8], r15
pushfq
pop qword ptr [rip + restore_results + 128]
fxsave64 [rip + restore_results + 144]
fxrstor64 [rsp + 1280]
add rsp, 1800
pop r15
pop r14
pop r13
pop r12
pop rdi
pop rsi
pop rbp
pop rbx
ret
.seh_endproc
