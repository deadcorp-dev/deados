# Owned legacy C runtime

The C scope handler and constructor-table loops adapt licensed Wine code.
See [the Wine notices](../../licenses/wine/NOTICE.md) for exact sources and
permissions. The remaining CRT state and loader integration are project code.

`msvcrt.dll` owns its writable CRT data, constructors, arguments, first-call
environment snapshot and termination queue. Its real DLL entry initializes
command-line state; detach runs the applicable cleanup and releases owned
buffers. Final dynamic unload and reload have ordinary DLL lifetime.

The crate imports Kernel32 APIs and the public NT RtlUnwindEx contract through
`deados-bindings` and explicitly opts
into `deados-startup` for the process-heap allocator, stack probe and Rust abort
policy. It contains no USER, GDI, Shell or private kernel transport implementation.
The shared Win32 provider owns the process heap and environment API; CRT uses
those same imports as an external program. Applications keep their PE ABI.

The DLL also owns math-error and terminate callbacks and error-sink policy.
Its selected sqrt contract computes real results and passes domain errors to
the registered callback, honoring result replacement and errno behavior.
Legacy default diagnostics follow the PE subsystem; _set_error_mode overrides
that choice. stderr uses the process's actual standard handle, and GUI errors
load and call shared User32 through the public DLL ABI. Diagnostic text is
authored DeadOS content. _amsg_exit and abort use quick CRT cleanup followed by
ordinary DLL detach. terminate invokes its actual callback before aborting if
the callback returns. Final unload/reload resets the DLL-owned state.

signal owns the legacy per-exception actions used by _XcptFilter. The filter
maps supported status codes, honors ignore/default/callback actions, resets
the appropriate entries and restores nested exception-pointer and floating
subcode state. abort invokes a registered SIGABRT handler before its fallback
diagnostic and exit. Asynchronous signals, console events and raise are not
implemented. State follows the currently admitted single-user-thread process.

__C_specific_handler evaluates actual C scope tables and filter callbacks,
runs finally callbacks during unwind and transfers a positive filter result
through the public NT targeted-unwind API. It does not own the stack walker.
Authored native/guest tests exercise an actual catch transfer with preserved
locals and nonvolatile registers. General CPU-fault exception dispatch, C++
exception handling and collided/nested unwind dispatch remain unsupported.

Public exports are listed under `msvcrt.dll` in `../runtime/exports.json`.
`contract.json` separately identifies the entry and compiler support symbols
required by this freestanding Rust build. Those internal symbols do not claim
general C++ exception-runtime compatibility. The actual PE verifier checks
owned exports, DLL entry, imports and absence of CRT state in the Win32 DLL.

Current coverage and remaining limits are in [application contracts](../README.md).
