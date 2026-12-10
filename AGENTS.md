# Repository instructions

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [CODING_STYLE.md](CODING_STYLE.md)
before changing this repository.

## Sources of truth

DeadOS targets NT 10 compatibility on x86-64. Follow the clean-room requirements
in CONTRIBUTING.md when choosing references.

| Question | Preferred references |
| --- | --- |
| API signatures, types, constants and calling conventions | Published Windows SDK/WDK interface declarations and Microsoft documentation. |
| Exposed layouts absent from public headers | Public symbols for the relevant Windows build and architecture; compatible licensed declarations where needed. |
| API behavior, status codes and error handling | Microsoft documentation, then black-box tests on the relevant NT 10 Windows build. |
| Executable formats and hardware interfaces | Published format specifications and processor/device manuals. |
| Compatible implementation approaches | Wine and ReactOS, subject to their licenses and required attribution. |

Existing DeadOS code, tests and AI answers can be wrong. Check uncertain facts
against the references above. Distinguish documented contracts from observations
specific to a Windows build. Report unresolved behavior instead of inventing an
API, offset, constant or successful result.
Check open-source behavior against the target Windows contract before adopting it.

## Implementation boundaries

- Preserve external ABI sizes, alignment and calling conventions. Keep private
  DeadOS state separate from externally defined records; check affected layouts
  with meaningful size/offset assertions.
- Keep `user/bindings` limited to ABI declarations. Put reusable NT/Win32 behavior
  in the shared providers, including USER32 controls and SHELL32 dialogs. Follow
  [user/README.md](user/README.md) for ownership and
  [user/CONTRACTS.md](user/CONTRACTS.md) for current limits.
- Applications own their content and actions. Fix missing shared behavior in its
  provider; do not special-case executable names in the kernel or loader.
- Check handle, allocation and mapping ownership through failure, rollback and
  teardown. Unsupported operations must report failure rather than fake success.
- Keep the change focused on the requested behavior. Report unrelated findings
  separately and preserve concurrent work.

## Validation

Use checks that exercise the changed behavior, including outputs, errors and
lifetime. For a regression, show that the relevant check fails before the fix
and passes afterward when practical.

When using Windows as a behavior reference, run the same focused test on both
systems and compare individual results. State the Windows build, architecture
and relevant privileges; reuse an unchanged reference result. Check the
expectation when Windows fails it too.

Kernel, driver and desktop changes need an appropriate guest run. UI checks must
cover interaction as well as appearance. Preserve existing data disks and never
rewrite an image while a VM is using it.

Common commands on the Windows build host:

```powershell
cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc
python scripts/build.py --iso
```

Choose the relevant checks; documentation changes do not require a guest boot.
Report what actually ran and any remaining limits. A successful build alone
does not establish compatibility, and a VM run covers only its tested devices.

## Documentation

Keep the root and user README files concise: overview, build/run guidance,
provider ownership, supported limits and links. Put durable detailed contracts
in `user/CONTRACTS.md` and hardware/storage profiles in `docs/HARDWARE.md`.
Keep benchmark results, test transcripts, intermediate experiments and release
history out of README files; record verification in the audit evidence instead.
Preserve attribution and license notices.

## Changes and commits

Do not commit automatically. Create a commit only on an explicit user request,
using `type(subsystem): what changed` as documented in CONTRIBUTING.md.
Do not amend history, push, tag or publish without authorization for that action.
