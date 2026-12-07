.text
.globl CaptureProbe
.globl CaptureProbeBody
.globl CaptureProbeReturn
.globl CaptureProbeEnd
.seh_proc CaptureProbe
CaptureProbe:
push rbp
.seh_pushreg rbp
push rbx
.seh_pushreg rbx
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
sub rsp, 216
.seh_stackalloc 216
.irp reg,6,7,8,9,10,11,12,13,14,15
movdqu [rsp + 32 + (\reg-6)*16], xmm\reg
.seh_savexmm xmm\reg, 32 + (\reg-6)*16
.endr
.seh_endprologue
CaptureProbeBody:
stmxcsr [rsp + 192]
fnstcw [rsp + 196]
mov dword ptr [rsp + 200], 0x3f80
mov word ptr [rsp + 204], 0x077f
ldmxcsr [rsp + 200]
fldcw [rsp + 204]
.irp reg,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
mov rax, 0x1122334455667700 + \reg
movq xmm\reg, rax
punpcklqdq xmm\reg, xmm\reg
.endr
mov rbx, 0x7777000000000003
mov rbp, 0x7777000000000005
mov rsi, 0x7777000000000006
mov rdi, 0x7777000000000007
mov r12, 0x777700000000000c
mov r13, 0x777700000000000d
mov r14, 0x777700000000000e
mov r15, 0x777700000000000f
mov rdx, 0x7777000000000002
mov r8, 0x7777000000000008
mov r9, 0x7777000000000009
mov r10, 0x777700000000000a
mov r11, 0x777700000000000b
mov [rcx + 1232], rsp
lea rax, [rip + CaptureProbeReturn]
mov [rcx + 1240], rax
stc
pushfq
pop rax
mov [rcx + 1248], rax
mov rax, 0x7777000000000000
call qword ptr [rip + __imp_RtlCaptureContext]
CaptureProbeReturn:
ldmxcsr [rsp + 192]
fldcw [rsp + 196]
.irp reg,6,7,8,9,10,11,12,13,14,15
movdqu xmm\reg, [rsp + 32 + (\reg-6)*16]
.endr
add rsp, 216
pop r15
pop r14
pop r13
pop r12
pop rdi
pop rsi
pop rbx
pop rbp
ret
CaptureProbeEnd:
.seh_endproc
