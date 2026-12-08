# Contributing to DeadOS

Follow the project's [coding style](CODING_STYLE.md).

## Clean-room requirements

**Read this before submitting implementation code.**

DeadOS requires independently developed implementations based on public API and
format documentation, published SDK/WDK interface definitions, and black-box
tests of observable behavior.

We do not accept implementation contributions from anyone who has read
proprietary Windows source code. This includes leaked source for any Windows
version, such as NT 3.5, NT 4.0 and Windows 2000, and the Windows Research Kernel.
Do not use NDA-covered Microsoft implementation material or code whose terms
prohibit its contribution.

Do not base a contribution on Windows disassembly, decompiler output or
reconstructed pseudocode. If you have examined that material for a component,
do not implement that component. Translating, rearranging or generating code
from it does not make the implementation clean-room.

Compatible open-source code, including Wine and ReactOS, may be reused under its
license. Retain its copyright and license notices and identify the reuse. Do not
present adapted third-party code as independently authored.

**By submitting implementation code, you confirm that you meet these
requirements and have the right to contribute it under the applicable license.**
You are responsible for your contribution, including any code produced with AI.

## Pull requests

The kernel and user-mode implementations use only first-party workspace crates
and Rust's provided libraries. Do not introduce third-party Cargo dependencies,
vendored implementation libraries or native runtime dependencies. Host-side
formatters and other build/test tools are separate from the operating system.

Keep changes focused. Explain the problem, resulting behavior and tests performed.
Check keyboard and mouse behavior, focus, errors and lifetime when changing UI.

Keep applications as ordinary PE programs using NT/Win32 DLL contracts. Put
reusable controls, dialogs and Shell services in their shared providers, and
application-specific actions and content in the application. Preserve existing
ABI behavior and report remaining unsupported functionality.

## Commit messages

Use `type(subsystem): what changed`, with a lowercase type and a concrete scope:

```text
fix(memory): map committed pages with the requested protection
feat(user32): load dialogs from PE resources
refactor(shell32): share the Run dialog between callers
```

Types: `init`, `feat`, `fix`, `refactor`, `perf`, `docs`, `test`, `build`,
`ci`, `chore`, `revert`.
