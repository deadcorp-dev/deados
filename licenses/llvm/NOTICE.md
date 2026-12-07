# LLVM compiler-rt stack probe

The `user/win32/src/stack.S` stack probe is attributed to LLVM compiler-rt's
x86-64 `chkstk.S` under **Apache-2.0 WITH LLVM-exception**.

Reference: LLVM 21.1.0, tag `llvmorg-21.1.0`, resolved commit
`3623fe661ae35c6c80ac221f14d85be76aa870f1`,
[compiler-rt/lib/builtins/x86_64/chkstk.S](https://github.com/llvm/llvm-project/blob/3623fe661ae35c6c80ac221f14d85be76aa870f1/compiler-rt/lib/builtins/x86_64/chkstk.S).

Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
The complete upstream [LICENSE.TXT](https://github.com/llvm/llvm-project/blob/3623fe661ae35c6c80ac221f14d85be76aa870f1/LICENSE.TXT)
is retained verbatim as [LICENSE.txt](LICENSE.txt), including the LLVM exceptions
and the upstream legacy-license section. The selected routine has the
Apache-2.0 WITH LLVM-exception file header; the legacy section does not replace
that selection.

Local differences from the reference: Intel syntax, exported `__chkstk` name,
initial LEA/CMP order, a `jae` page-loop boundary, and a 32-bit memory TEST using
EAX instead of the reference's pointer-width TEST using RCX. Register saving,
the starting stack address, page-step walk, final probe and restoration have
the corresponding structure.

The first-party DeadOS combination retains its GPL-3.0-or-later policy and this
component's separate upstream permissions/notices. Runtime context
capture/restoration and unrelated assembly are outside this attribution.
