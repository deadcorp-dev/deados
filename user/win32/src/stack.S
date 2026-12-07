// This retained routine is conservatively treated as an adaptation of
// LLVM compiler-rt x86_64/chkstk.S after a later comparison.
// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception
// Changes: Intel syntax/name, LEA/CMP order, JAE page boundary and 32-bit TEST.
// Exact historical inputs remain unverified. See licenses/llvm/NOTICE.md and
// licenses/llvm/LICENSE.txt. Instructions are unchanged by this attribution.
.text
.global __chkstk
__chkstk:
    push rcx
    push rax
    lea rcx, [rsp + 24]
    cmp rax, 4096
    jb 2f
1:
    sub rcx, 4096
    test dword ptr [rcx], eax
    sub rax, 4096
    cmp rax, 4096
    jae 1b
2:
    sub rcx, rax
    test dword ptr [rcx], eax
    pop rax
    pop rcx
    ret
