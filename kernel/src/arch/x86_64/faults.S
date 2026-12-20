/* Adapted fatal CPU entry: fixed vector/error prefix before CPU frame. */
.section .text,"ax"
.code64
exception_0:
    push 0
    push 0
    jmp exception_common
exception_1:
    push 0
    push 1
    jmp exception_common
exception_2:
    push 0
    push 2
    jmp exception_common
exception_3:
    push 0
    push 3
    jmp exception_common
exception_4:
    push 0
    push 4
    jmp exception_common
exception_5:
    push 0
    push 5
    jmp exception_common
exception_6:
    push 0
    push 6
    jmp exception_common
exception_7:
    push 0
    push 7
    jmp exception_common
exception_8:
    push 8
    jmp exception_common
exception_9:
    push 0
    push 9
    jmp exception_common
exception_10:
    push 10
    jmp exception_common
exception_11:
    push 11
    jmp exception_common
exception_12:
    push 12
    jmp exception_common
exception_13:
    push 13
    jmp exception_common
exception_14:
    push 14
    jmp page_fault_entry
exception_15:
    push 0
    push 15
    jmp exception_common
exception_16:
    push 0
    push 16
    jmp exception_common
exception_17:
    push 17
    jmp exception_common
exception_18:
    push 0
    push 18
    jmp exception_common
exception_19:
    push 0
    push 19
    jmp exception_common
exception_20:
    push 0
    push 20
    jmp exception_common
exception_21:
    push 21
    jmp exception_common
exception_22:
    push 0
    push 22
    jmp exception_common
exception_23:
    push 0
    push 23
    jmp exception_common
exception_24:
    push 0
    push 24
    jmp exception_common
exception_25:
    push 0
    push 25
    jmp exception_common
exception_26:
    push 0
    push 26
    jmp exception_common
exception_27:
    push 0
    push 27
    jmp exception_common
exception_28:
    push 0
    push 28
    jmp exception_common
exception_29:
    push 29
    jmp exception_common
exception_30:
    push 30
    jmp exception_common
exception_31:
    push 0
    push 31
    jmp exception_common
/* Vectors 0x20-0x2f are not device vectors. NT reserves 0x29 (fast fail),
   0x2c (assertion), 0x2d (debug service) and 0x2e (system service) for
   user-mode INT; the legacy PIC therefore delivers at 0x30-0x3f. */
exception_32:
    push 0
    push 32
    jmp exception_common
exception_33:
    push 0
    push 33
    jmp exception_common
exception_34:
    push 0
    push 34
    jmp exception_common
exception_35:
    push 0
    push 35
    jmp exception_common
exception_36:
    push 0
    push 36
    jmp exception_common
exception_37:
    push 0
    push 37
    jmp exception_common
exception_38:
    push 0
    push 38
    jmp exception_common
exception_39:
    push 0
    push 39
    jmp exception_common
exception_40:
    push 0
    push 40
    jmp exception_common
exception_41:
    push 0
    push 41
    jmp exception_common
exception_42:
    push 0
    push 42
    jmp exception_common
exception_43:
    push 0
    push 43
    jmp exception_common
exception_44:
    push 0
    push 44
    jmp exception_common
exception_45:
    push 0
    push 45
    jmp exception_common
exception_46:
    jmp system_service_entry
exception_47:
    push 0
    push 47
    jmp exception_common
/* PIC, APIC stop and APIC work entry share the complete hardware-frame
   capture after SWAPGS. The aligned RSP0 hardware frame is five qwords.
   The extra eight bytes align the saved FXSAVE area and the SysV call. */
.macro USER_INTERRUPT_FRAME
    sub rsp, 680
    mov [rsp+0], r15
    mov [rsp+8], r14
    mov [rsp+16], r13
    mov [rsp+24], r12
    mov [rsp+32], rbp
    mov [rsp+40], rbx
    mov [rsp+48], rdi
    mov [rsp+56], rsi
    mov [rsp+64], r9
    mov [rsp+72], r8
    mov [rsp+80], r10
    mov [rsp+88], rdx
    mov [rsp+96], rax
    mov [rsp+128], rcx
    mov [rsp+136], r11
    mov rax, [rsp+680]
    mov [rsp+104], rax
    mov rax, [rsp+688]
    mov [rsp+656], rax
    mov rax, [rsp+696]
    mov [rsp+112], rax
    mov rax, [rsp+704]
    mov [rsp+120], rax
    mov rax, [rsp+712]
    mov [rsp+664], rax
    fxsave64 [rsp+144]
    cld
.endm
exception_48:
    /* Kernel idle wake never enters the scheduler. A CPL3 IRQ owns the
       stopped user frame, and can safely call the BSP's dispatch policy. */
    test byte ptr [rsp+8], 3
    jnz user_timer_entry
    push rax
    mov al, 0x20
    out 0x20, al
    pop rax
    iretq
user_timer_entry:
    swapgs
    /* The CPU slot selects the proper acknowledgement and dispatch lane. */
    USER_INTERRUPT_FRAME
    cmp qword ptr gs:[24], 0
    jne user_ap_stop
    mov al, 0x20
    out 0x20, al
    mov rdi, rsp
    call user_timer_dispatch
    mov rdi, rax
    jmp user_restore
user_ap_stop:
    mov rax, [rip + apic_eoi_address]
    mov dword ptr [rax], 0
    mov rdi, rsp
    call ap_user_interrupt
    ud2
/* Device IRQs use a small register-only deferred delivery path.
   The interrupted privilege/GS/FPU state is untouched. */
.macro LEGACY_IRQ vector, line
exception_\vector:
    push rax
    push rcx
    push rdx
    mov ecx, \line
    jmp legacy_irq_entry
.endm
LEGACY_IRQ 49, 1
LEGACY_IRQ 50, 2
LEGACY_IRQ 51, 3
LEGACY_IRQ 52, 4
LEGACY_IRQ 53, 5
LEGACY_IRQ 54, 6
LEGACY_IRQ 55, 7
LEGACY_IRQ 56, 8
LEGACY_IRQ 57, 9
LEGACY_IRQ 58, 10
LEGACY_IRQ 59, 11
LEGACY_IRQ 60, 12
LEGACY_IRQ 61, 13
LEGACY_IRQ 62, 14
LEGACY_IRQ 63, 15

legacy_irq_entry:
    /* Detect spurious IRQ7/15 using the in-service register. */
    cmp cl, 7
    jne 1f
    mov al, 0x0b
    out 0x20, al
    in al, 0x20
    test al, 0x80
    jz 5f
1:
    cmp cl, 15
    jne 2f
    mov al, 0x0b
    out 0xa0, al
    in al, 0xa0
    test al, 0x80
    jz 4f
2:
    /* Latch the physical line and mask it before EOI. Only the stopped
       BSP driver owner clears the device and rearms its route. */
    lock bts dword ptr [rip + legacy_irq_pending], ecx
    mov dx, 0x21
    cmp cl, 8
    jb 3f
    mov dx, 0xa1
    sub cl, 8
3:
    in al, dx
    mov ah, 1
    shl ah, cl
    or al, ah
    out dx, al
    cmp dx, 0xa1
    jne 4f
    mov al, 0x20
    out 0xa0, al
4:
    mov al, 0x20
    out 0x20, al
5:
    pop rdx
    pop rcx
    pop rax
    iretq
exception_64:
    push 0
    push 64
    jmp exception_common
exception_65:
    push 0
    push 65
    jmp exception_common
exception_66:
    push 0
    push 66
    jmp exception_common
exception_67:
    push 0
    push 67
    jmp exception_common
exception_68:
    push 0
    push 68
    jmp exception_common
exception_69:
    push 0
    push 69
    jmp exception_common
exception_70:
    push 0
    push 70
    jmp exception_common
exception_71:
    push 0
    push 71
    jmp exception_common
exception_72:
    push 0
    push 72
    jmp exception_common
exception_73:
    push 0
    push 73
    jmp exception_common
exception_74:
    push 0
    push 74
    jmp exception_common
exception_75:
    push 0
    push 75
    jmp exception_common
exception_76:
    push 0
    push 76
    jmp exception_common
exception_77:
    push 0
    push 77
    jmp exception_common
exception_78:
    push 0
    push 78
    jmp exception_common
exception_79:
    push 0
    push 79
    jmp exception_common
/* Exclusive device vectors 0x50..0x6f. No GS or floating-point
   access: this path is valid from both kernel and CPL3. */
.macro APIC_DEVICE_IRQ vector, slot
exception_\vector:
    push rax
    push rcx
    push rdx
    mov ecx, \slot
    jmp apic_device_entry
.endm
APIC_DEVICE_IRQ 80, 0
APIC_DEVICE_IRQ 81, 1
APIC_DEVICE_IRQ 82, 2
APIC_DEVICE_IRQ 83, 3
APIC_DEVICE_IRQ 84, 4
APIC_DEVICE_IRQ 85, 5
APIC_DEVICE_IRQ 86, 6
APIC_DEVICE_IRQ 87, 7
APIC_DEVICE_IRQ 88, 8
APIC_DEVICE_IRQ 89, 9
APIC_DEVICE_IRQ 90, 10
APIC_DEVICE_IRQ 91, 11
APIC_DEVICE_IRQ 92, 12
APIC_DEVICE_IRQ 93, 13
APIC_DEVICE_IRQ 94, 14
APIC_DEVICE_IRQ 95, 15
APIC_DEVICE_IRQ 96, 16
APIC_DEVICE_IRQ 97, 17
APIC_DEVICE_IRQ 98, 18
APIC_DEVICE_IRQ 99, 19
APIC_DEVICE_IRQ 100, 20
APIC_DEVICE_IRQ 101, 21
APIC_DEVICE_IRQ 102, 22
APIC_DEVICE_IRQ 103, 23
APIC_DEVICE_IRQ 104, 24
APIC_DEVICE_IRQ 105, 25
APIC_DEVICE_IRQ 106, 26
APIC_DEVICE_IRQ 107, 27
APIC_DEVICE_IRQ 108, 28
APIC_DEVICE_IRQ 109, 29
APIC_DEVICE_IRQ 110, 30
APIC_DEVICE_IRQ 111, 31

apic_device_entry:
    bt dword ptr [rip + apic_irq_active], ecx
    jnc 2f
    lea rax, [rip + apic_irq_mask_base]
    mov rdx, [rax + rcx*8]
    test rdx, rdx
    jz 1f
    /* Wired IRQ: mask the IOAPIC entry before acknowledging the
       LAPIC, so a level source cannot storm before deferred service. */
    lea rax, [rip + apic_irq_mask_reg]
    mov eax, [rax + rcx*4]
    mov dword ptr [rdx], eax
    lea rax, [rip + apic_irq_mask_word]
    mov eax, [rax + rcx*4]
    mov dword ptr [rdx + 16], eax
1:
    lock bts dword ptr [rip + apic_irq_pending], ecx
2:
    mov rax, [rip + apic_eoi_address]
    test rax, rax
    jz 3f
    mov dword ptr [rax], 0
3:
    pop rdx
    pop rcx
    pop rax
    iretq
exception_112:
    push 0
    push 112
    jmp exception_common
exception_113:
    push 0
    push 113
    jmp exception_common
exception_114:
    push 0
    push 114
    jmp exception_common
exception_115:
    push 0
    push 115
    jmp exception_common
exception_116:
    push 0
    push 116
    jmp exception_common
exception_117:
    push 0
    push 117
    jmp exception_common
exception_118:
    push 0
    push 118
    jmp exception_common
exception_119:
    push 0
    push 119
    jmp exception_common
exception_120:
    push 0
    push 120
    jmp exception_common
exception_121:
    push 0
    push 121
    jmp exception_common
exception_122:
    push 0
    push 122
    jmp exception_common
exception_123:
    push 0
    push 123
    jmp exception_common
exception_124:
    push 0
    push 124
    jmp exception_common
exception_125:
    push 0
    push 125
    jmp exception_common
exception_126:
    push 0
    push 126
    jmp exception_common
exception_127:
    push 0
    push 127
    jmp exception_common
exception_128:
    push 0
    push 128
    jmp exception_common
exception_129:
    push 0
    push 129
    jmp exception_common
exception_130:
    push 0
    push 130
    jmp exception_common
exception_131:
    push 0
    push 131
    jmp exception_common
exception_132:
    push 0
    push 132
    jmp exception_common
exception_133:
    push 0
    push 133
    jmp exception_common
exception_134:
    push 0
    push 134
    jmp exception_common
exception_135:
    push 0
    push 135
    jmp exception_common
exception_136:
    push 0
    push 136
    jmp exception_common
exception_137:
    push 0
    push 137
    jmp exception_common
exception_138:
    push 0
    push 138
    jmp exception_common
exception_139:
    push 0
    push 139
    jmp exception_common
exception_140:
    push 0
    push 140
    jmp exception_common
exception_141:
    push 0
    push 141
    jmp exception_common
exception_142:
    push 0
    push 142
    jmp exception_common
exception_143:
    push 0
    push 143
    jmp exception_common
exception_144:
    push 0
    push 144
    jmp exception_common
exception_145:
    push 0
    push 145
    jmp exception_common
exception_146:
    push 0
    push 146
    jmp exception_common
exception_147:
    push 0
    push 147
    jmp exception_common
exception_148:
    push 0
    push 148
    jmp exception_common
exception_149:
    push 0
    push 149
    jmp exception_common
exception_150:
    push 0
    push 150
    jmp exception_common
exception_151:
    push 0
    push 151
    jmp exception_common
exception_152:
    push 0
    push 152
    jmp exception_common
exception_153:
    push 0
    push 153
    jmp exception_common
exception_154:
    push 0
    push 154
    jmp exception_common
exception_155:
    push 0
    push 155
    jmp exception_common
exception_156:
    push 0
    push 156
    jmp exception_common
exception_157:
    push 0
    push 157
    jmp exception_common
exception_158:
    push 0
    push 158
    jmp exception_common
exception_159:
    push 0
    push 159
    jmp exception_common
exception_160:
    push 0
    push 160
    jmp exception_common
exception_161:
    push 0
    push 161
    jmp exception_common
exception_162:
    push 0
    push 162
    jmp exception_common
exception_163:
    push 0
    push 163
    jmp exception_common
exception_164:
    push 0
    push 164
    jmp exception_common
exception_165:
    push 0
    push 165
    jmp exception_common
exception_166:
    push 0
    push 166
    jmp exception_common
exception_167:
    push 0
    push 167
    jmp exception_common
exception_168:
    push 0
    push 168
    jmp exception_common
exception_169:
    push 0
    push 169
    jmp exception_common
exception_170:
    push 0
    push 170
    jmp exception_common
exception_171:
    push 0
    push 171
    jmp exception_common
exception_172:
    push 0
    push 172
    jmp exception_common
exception_173:
    push 0
    push 173
    jmp exception_common
exception_174:
    push 0
    push 174
    jmp exception_common
exception_175:
    push 0
    push 175
    jmp exception_common
exception_176:
    push 0
    push 176
    jmp exception_common
exception_177:
    push 0
    push 177
    jmp exception_common
exception_178:
    push 0
    push 178
    jmp exception_common
exception_179:
    push 0
    push 179
    jmp exception_common
exception_180:
    push 0
    push 180
    jmp exception_common
exception_181:
    push 0
    push 181
    jmp exception_common
exception_182:
    push 0
    push 182
    jmp exception_common
exception_183:
    push 0
    push 183
    jmp exception_common
exception_184:
    push 0
    push 184
    jmp exception_common
exception_185:
    push 0
    push 185
    jmp exception_common
exception_186:
    push 0
    push 186
    jmp exception_common
exception_187:
    push 0
    push 187
    jmp exception_common
exception_188:
    push 0
    push 188
    jmp exception_common
exception_189:
    push 0
    push 189
    jmp exception_common
exception_190:
    push 0
    push 190
    jmp exception_common
exception_191:
    push 0
    push 191
    jmp exception_common
exception_192:
    push 0
    push 192
    jmp exception_common
exception_193:
    push 0
    push 193
    jmp exception_common
exception_194:
    push 0
    push 194
    jmp exception_common
exception_195:
    push 0
    push 195
    jmp exception_common
exception_196:
    push 0
    push 196
    jmp exception_common
exception_197:
    push 0
    push 197
    jmp exception_common
exception_198:
    push 0
    push 198
    jmp exception_common
exception_199:
    push 0
    push 199
    jmp exception_common
exception_200:
    push 0
    push 200
    jmp exception_common
exception_201:
    push 0
    push 201
    jmp exception_common
exception_202:
    push 0
    push 202
    jmp exception_common
exception_203:
    push 0
    push 203
    jmp exception_common
exception_204:
    push 0
    push 204
    jmp exception_common
exception_205:
    push 0
    push 205
    jmp exception_common
exception_206:
    push 0
    push 206
    jmp exception_common
exception_207:
    push 0
    push 207
    jmp exception_common
exception_208:
    push 0
    push 208
    jmp exception_common
exception_209:
    push 0
    push 209
    jmp exception_common
exception_210:
    push 0
    push 210
    jmp exception_common
exception_211:
    push 0
    push 211
    jmp exception_common
exception_212:
    push 0
    push 212
    jmp exception_common
exception_213:
    push 0
    push 213
    jmp exception_common
exception_214:
    push 0
    push 214
    jmp exception_common
exception_215:
    push 0
    push 215
    jmp exception_common
exception_216:
    push 0
    push 216
    jmp exception_common
exception_217:
    push 0
    push 217
    jmp exception_common
exception_218:
    push 0
    push 218
    jmp exception_common
exception_219:
    push 0
    push 219
    jmp exception_common
exception_220:
    push 0
    push 220
    jmp exception_common
exception_221:
    push 0
    push 221
    jmp exception_common
exception_222:
    push 0
    push 222
    jmp exception_common
exception_223:
    push 0
    push 223
    jmp exception_common
exception_224:
    push 0
    push 224
    jmp exception_common
exception_225:
    push 0
    push 225
    jmp exception_common
exception_226:
    push 0
    push 226
    jmp exception_common
exception_227:
    push 0
    push 227
    jmp exception_common
exception_228:
    push 0
    push 228
    jmp exception_common
exception_229:
    push 0
    push 229
    jmp exception_common
exception_230:
    push 0
    push 230
    jmp exception_common
exception_231:
    push 0
    push 231
    jmp exception_common
exception_232:
    push 0
    push 232
    jmp exception_common
exception_233:
    push 0
    push 233
    jmp exception_common
exception_234:
    push 0
    push 234
    jmp exception_common
exception_235:
    push 0
    push 235
    jmp exception_common
exception_236:
    push 0
    push 236
    jmp exception_common
exception_237:
    push 0
    push 237
    jmp exception_common
exception_238:
    push 0
    push 238
    jmp exception_common
exception_239:
    push 0
    push 239
    jmp exception_common
exception_240:
    push 0
    push 240
    jmp exception_common
exception_241:
    /* Fixed APIC work-wake IPI. The mailbox is consumed outside the ISR.
       The vector is enabled only with a published xAPIC EOI address.
       An AP's returned service request interrupts BSP user mode and enters
       the dispatcher at once. An AP in user mode only acknowledges a late
       launch wake; kernel mode only wakes from HLT. */
    test byte ptr [rsp+8], 3
    jz 2f
    swapgs
    cmp qword ptr gs:[24], 0
    swapgs
    jne 2f
    swapgs
    USER_INTERRUPT_FRAME
    mov rax, [rip + apic_eoi_address]
    mov dword ptr [rax], 0
    mov rdi, rsp
    call user_work_dispatch
    mov rdi, rax
    jmp user_restore
2:  push rax
    mov rax, [rip + apic_eoi_address]
    test rax, rax
    jz 1f
    mov dword ptr [rax], 0
1:  pop rax
    iretq
exception_242:
    /* Rendezvous IPI: a user slice must save all state and retire its CR3.
       If it already returned, this is simply a kernel wake acknowledgement. */
    test byte ptr [rsp+8], 3
    jnz user_timer_entry
    push rax
    mov rax, [rip + apic_eoi_address]
    mov dword ptr [rax], 0
    pop rax
    iretq
exception_243:
    push 0
    push 243
    jmp exception_common
exception_244:
    push 0
    push 244
    jmp exception_common
exception_245:
    push 0
    push 245
    jmp exception_common
exception_246:
    push 0
    push 246
    jmp exception_common
exception_247:
    push 0
    push 247
    jmp exception_common
exception_248:
    push 0
    push 248
    jmp exception_common
exception_249:
    push 0
    push 249
    jmp exception_common
exception_250:
    push 0
    push 250
    jmp exception_common
exception_251:
    push 0
    push 251
    jmp exception_common
exception_252:
    push 0
    push 252
    jmp exception_common
exception_253:
    push 0
    push 253
    jmp exception_common
exception_254:
    push 0
    push 254
    jmp exception_common
exception_255:
    /* LAPIC spurious interrupts have no in-service bit and need no EOI. */
    iretq
/* CSTAR target. AMD64 accepts SYSCALL from compatibility mode; Intel 64
   raises #UD (Intel SDM vol. 2B, SYSCALL). Report #UD at the 2-byte SYSCALL
   on both vendors. SFMASK has cleared IF; RCX holds the next EIP and R11 the
   user RFLAGS. Build the CPL3 hardware frame and restore user GS like a
   hardware fault does before entering the shared report path. */
.global compat_syscall_entry
compat_syscall_entry:
    swapgs
    mov gs:[8], rsp
    mov rsp, gs:[0]
    push 0x2b
    push qword ptr gs:[8]
    push r11
    push 0x23
    sub ecx, 2
    push rcx
    swapgs
    push 0
    push 6
    jmp exception_common
/* A user data-page fault may be retried after policy maps its stack page.
   Keep the complete interrupted register/FPU state, including RCX and R11
   which SYSCALL would normally consume. Kernel faults remain fatal. */
page_fault_entry:
    cli
    cld
    test byte ptr [rsp + 24], 3
    jz exception_common
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov rbx, rsp
    sub rsp, 512
    and rsp, -16
    fxsave64 [rsp]
    swapgs
    lea rdi, [rbx + 120]
    mov rsi, rsp
    call page_fault_recover
    test al, al
    jz page_fault_fatal
    fxrstor64 [rsp]
    mov rsp, rbx
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    pop rdx
    pop rcx
    pop rax
    swapgs
    add rsp, 16
    iretq
page_fault_fatal:
    lea rdi, [rbx + 120]
    call exception_report
    ud2
.global exception_common
exception_common:
    cli
    cld
    test byte ptr [rsp + 24], 3
    jnz user_exception_entry
    mov rdi, rsp
    and rsp, -16
    call exception_report
    ud2
/* A CPL3 exception keeps the complete interrupted register/FPU state in the
   page-fault layout, so its owner can deliver it to the thread's dispatcher.
   The capture routine never returns here. */
user_exception_entry:
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov rbx, rsp
    sub rsp, 512
    and rsp, -16
    fxsave64 [rsp]
    swapgs
    lea rdi, [rbx + 120]
    mov rsi, rsp
    call user_exception_capture
    ud2
.section .rodata,"a"
.balign 8
.global exception_table
exception_table:
.quad exception_0, exception_1, exception_2, exception_3
.quad exception_4, exception_5, exception_6, exception_7
.quad exception_8, exception_9, exception_10, exception_11
.quad exception_12, exception_13, exception_14, exception_15
.quad exception_16, exception_17, exception_18, exception_19
.quad exception_20, exception_21, exception_22, exception_23
.quad exception_24, exception_25, exception_26, exception_27
.quad exception_28, exception_29, exception_30, exception_31
.quad exception_32, exception_33, exception_34, exception_35
.quad exception_36, exception_37, exception_38, exception_39
.quad exception_40, exception_41, exception_42, exception_43
.quad exception_44, exception_45, exception_46, exception_47
.quad exception_48, exception_49, exception_50, exception_51
.quad exception_52, exception_53, exception_54, exception_55
.quad exception_56, exception_57, exception_58, exception_59
.quad exception_60, exception_61, exception_62, exception_63
.quad exception_64, exception_65, exception_66, exception_67
.quad exception_68, exception_69, exception_70, exception_71
.quad exception_72, exception_73, exception_74, exception_75
.quad exception_76, exception_77, exception_78, exception_79
.quad exception_80, exception_81, exception_82, exception_83
.quad exception_84, exception_85, exception_86, exception_87
.quad exception_88, exception_89, exception_90, exception_91
.quad exception_92, exception_93, exception_94, exception_95
.quad exception_96, exception_97, exception_98, exception_99
.quad exception_100, exception_101, exception_102, exception_103
.quad exception_104, exception_105, exception_106, exception_107
.quad exception_108, exception_109, exception_110, exception_111
.quad exception_112, exception_113, exception_114, exception_115
.quad exception_116, exception_117, exception_118, exception_119
.quad exception_120, exception_121, exception_122, exception_123
.quad exception_124, exception_125, exception_126, exception_127
.quad exception_128, exception_129, exception_130, exception_131
.quad exception_132, exception_133, exception_134, exception_135
.quad exception_136, exception_137, exception_138, exception_139
.quad exception_140, exception_141, exception_142, exception_143
.quad exception_144, exception_145, exception_146, exception_147
.quad exception_148, exception_149, exception_150, exception_151
.quad exception_152, exception_153, exception_154, exception_155
.quad exception_156, exception_157, exception_158, exception_159
.quad exception_160, exception_161, exception_162, exception_163
.quad exception_164, exception_165, exception_166, exception_167
.quad exception_168, exception_169, exception_170, exception_171
.quad exception_172, exception_173, exception_174, exception_175
.quad exception_176, exception_177, exception_178, exception_179
.quad exception_180, exception_181, exception_182, exception_183
.quad exception_184, exception_185, exception_186, exception_187
.quad exception_188, exception_189, exception_190, exception_191
.quad exception_192, exception_193, exception_194, exception_195
.quad exception_196, exception_197, exception_198, exception_199
.quad exception_200, exception_201, exception_202, exception_203
.quad exception_204, exception_205, exception_206, exception_207
.quad exception_208, exception_209, exception_210, exception_211
.quad exception_212, exception_213, exception_214, exception_215
.quad exception_216, exception_217, exception_218, exception_219
.quad exception_220, exception_221, exception_222, exception_223
.quad exception_224, exception_225, exception_226, exception_227
.quad exception_228, exception_229, exception_230, exception_231
.quad exception_232, exception_233, exception_234, exception_235
.quad exception_236, exception_237, exception_238, exception_239
.quad exception_240, exception_241, exception_242, exception_243
.quad exception_244, exception_245, exception_246, exception_247
.quad exception_248, exception_249, exception_250, exception_251
.quad exception_252, exception_253, exception_254, exception_255
