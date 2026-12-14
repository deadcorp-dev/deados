# Wine-derived code

The files listed below adapt the Wine project at commit
`4e9b98f157d13c5a8c86a0eeaf239e1f25553018`.

| DeadOS file | Original source / scope | Original copyright |
| --- | --- | --- |
| `user/win32/src/loader_lists.rs` | `include/winternl.h` loader list and entry prefixes for AMD64 and I386. DeadOS owns list storage and publication. | the Wine project |
| `kernel/src/process/startup.rs` | `include/winternl.h` and `include/winnt.h`: selected win64 and win32 PEB/TEB/NT_TIB field declarations and offsets; DeadOS owns page placement and supplied state | the Wine project |
| `crates/parameters/src/wine.rs` | `dlls/ntdll/env.c`: `alloc_process_params`, `append_unicode_string`, explicit-input portion of `RtlCreateProcessParametersEx`; `include/winternl.h`: AMD64 and I386 parameter declarations | 1996, 1998 Alexandre Julliard; 2003 Eric Pouech; the Wine project |
| `user/msvcrt/src/seh.rs` | `dlls/ntdll/unwind.c`: AMD64 `__C_specific_handler` | 1999, 2005, 2019, 2024 Alexandre Julliard; 2021 Martin Storsjö |
| `user/win32/src/exception/dispatch.rs` | AMD64 [KiUserExceptionDispatcher unwind codes](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/dlls/ntdll/signal_x86_64.c#L405-L443). DeadOS also restores XMM6–XMM15. | 1999, 2005 Alexandre Julliard |
| `user/win32/src/unwind/dispatch.rs` | Targeted `RtlUnwindEx` flow and `RtlRestoreContext` handling of `STATUS_LONGJUMP` and `STATUS_UNWIND_CONSOLIDATE` from [signal_x86_64.c, lines 710–886](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/dlls/ntdll/signal_x86_64.c#L710-L886). DeadOS retains its restore validation and `restore.S`. | 1999, 2005 Alexandre Julliard |
| `user/win32/src/unwind/consolidate.S` | [call_consolidate_callback, lines 587–708](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/dlls/ntdll/signal_x86_64.c#L587-L708) adapted with SEH unwind codes. | 1999, 2005 Alexandre Julliard |
| `user/msvcrt/src/lib.rs` | `dlls/msvcrt/data.c`: `_initterm` and `_initterm_e` only; remaining state/lifecycle code is project-owned | 2000 Jon Griffiths |
| `user/winver/src/main.rs` | `programs/winver/winver.c`: thin ShellAbout caller pattern, using DeadOS branding and freestanding Unicode startup | 1997 Marcel Baur |

Upstream source: [env.c](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/dlls/ntdll/env.c),
[winternl.h](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/include/winternl.h),
[winnt.h](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/include/winnt.h).

The originals are licensed LGPL-2.1-or-later. For these adapted copies, DeadOS
elects GPL-3.0-or-later under LGPL-2.1 section 3. The current adapted code is
distributed under the root `LICENSE`; the original LGPL text is retained in
`COPYING.LIB`. This election does not relicense the separately packaged fonts
or change the licenses of upstream Wine.

Changes: Rust conversion, checked caller-owned storage instead of heap allocation,
explicit supplied strings/environment, fixed-width 64- and 32-bit pointer slots and bounded
validation. Environment inheritance and native directory handles are not
implemented. Process parameters use the published Wine header size.

Rust adaptations Copyright (c) 2026 Patrik Nilsson.

Exception adaptations retain the bounded DeadOS AMD64 profile: checked RVAs,
real callbacks and targeted unwinds, without Wine's host builtin handler chain,
ARM/ARM64EC dispatch or collided/exit unwind machinery. CRT constructor loops
use Rust optional function pointers and omit Wine tracing. Winver omits
Wine's version lookup and common-controls initialization.

Additional originals:
[unwind.c](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/dlls/ntdll/unwind.c),
[signal_x86_64.c](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/dlls/ntdll/signal_x86_64.c),
[data.c](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/dlls/msvcrt/data.c),
[winver.c](https://github.com/wine-mirror/wine/blob/4e9b98f157d13c5a8c86a0eeaf239e1f25553018/programs/winver/winver.c).
