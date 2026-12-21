# Sleep verification

## Scope

On 2026-12-21 the EliteBook 8460p Gentoo LiveCD reported
`freeze mem disk` and `s2idle [deep]`. Those are Linux capabilities.
On this laptop DeadOS keeps the platform in S0. It uses the
[fixed power button and lid profiles](power-controls.md) and never writes
an S3 sleep type or changes the firmware waking vector on this machine.
The [power method interpreter](#power-method-interpreter) can evaluate
read-only data and check methods in private memory.
See the [sleep state definitions](https://docs.kernel.org/admin-guide/pm/sleep-states.html).

The registered taskbar queries a private shell operation. Manual entry
requires the shutdown privilege and passes the same job UI check as
shutdown. The native shutdown action values are unchanged. Automatic
entry requires an open lid followed by two closed samples and no system
execution hold. Both paths require an armed fixed button and refuse an
active disk installation.

The BSP joins user slices, pauses audio, flushes mapped files and
writable volumes, and releases a live Intel Wi-Fi association. A failed
preparation leaves the session running. An interrupted recording can
still have a gap and Wi-Fi may need reconnecting. The BSP halts between
wake checks with a 50 ms PIT period. It drains input without forwarding
keystrokes or clicks. The APs retain their normal idle path. There is
no general device power transition. Time continues advancing. Wake
restores the requested timer period, invalidates the old desktop frame,
restarts the compositor watchdog and resumes previously running audio.

## Suspend-to-idle checks

The Windows x64 workspace library suite passed 860 tests with 15 ignored.
It covers debounce, missing lid data, closed boot, execution holds,
one request per close and compositor timeout accounting.

The isolated release build included the Intel Wi-Fi profile and excluded
concurrent graphics work. PE checks passed. The SHA-256 of
`DeadOS-Sleep.iso` was
`57FAB6DDF55BB030C7D55F0B66FC552BF4E71F6061C891710311548AAC3F540F`.
Run the following in WSL with the [capture probe](audio.md) built first.

```sh
python3 scripts/verify_sleep.py target/usb2/DeadOS-Sleep.iso --kvm
python3 scripts/verify_capture.py target/usb2/DeadOS-Sleep.iso target/capture/probe/mic.exe --kvm --sleep
```

* The two-CPU QEMU PC guest cancelled Sleep, then slept for 6104 and
  944 ms. Both screens went black. Each power-button wake returned to
  the unsaved Notepad document. The test compared the title, text and
  status bar, suppressed a sleeping keystroke, accepted edits after
  wake and verified process retirement on subsequent power-off.
* The EHCI guest slept for 1636 ms during synthetic stereo capture
  with a writable disposable FAT32 USB disk mounted. The same client
  observed one discontinuity and completed the recording. The extracted
  WAV contained 120,000 stereo frames with 600 and 1000 Hz channels.
  The output-only guest passed its missing-input check.
* A separate test image substituted lid readings and the Intel PWM
  register model. Closing blanked the panel and suspended the session.
  Motion did not wake it. Opening woke it and restored duty 554. On the
  second close the power button woke the session with duty still zero.
  Reopening restored 554 without another suspend.

## QEMU ACPI S3

Build the release inputs with `python scripts/build.py`. From the repository
root in WSL, choose a fresh output path and run

```sh
python3 scripts/image.py "$PWD" --qemu-s3 --output "$PWD/target/DeadOS-S3.iso"
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --s3
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --disable-s3
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm
```

The default boot entry gets `qemu-s3`. COM1 reports `S3 profile admitted=true`
when the firmware, processor and device checks pass. Only the legacy
SeaBIOS PC with the checked BOCHS/BXPC FADT, version-zero FACS and literal
DSDT S3 package qualifies. The hardware profile still rejects sleep hooks
in the base SeaBIOS DSDT. Supplemental SSDT methods must pass the
[power method checks](#power-method-interpreter) below. The F.22
EliteBook's `_PTS` and `_WAK` call platform methods including `HPTS` and
`HWAK`. They involve SMI, embedded controller and thermal operations.
The laptop also needs coordinated graphics, storage and other driver
power transitions before a physical S3 attempt.

The desktop completes the same privilege, flush and freeze checks as
suspend-to-idle. The BSP installs a temporary physical waking vector,
parks the other CPUs and enters S3 through PM1a. A rejected request
clears the vector and restores the parked CPUs. Firmware returns through
a separate real-mode page that shares the boot trampoline code with AP
startup. The kernel restores CPU state, local interrupts, timers, serial
output, secondary processors, VGA PCI configuration, display mode and PS/2
input before returning to applications. An unrecoverable CPU, display or
input restore failure stops the guest. The verifier checks QEMU's suspended
state before issuing `system_wakeup` on each cycle.

The Windows x64 workspace library suite passed 884 tests with 15 ignored.
The isolated release build excluded concurrent D3D11 work and passed PE
checks. The SHA-256 of `DeadOS-S3.iso` was
`9CCA3CDE020C282D25B161A50C1DD2BAD0326F2CB3668C787F5352DCA2A10DF8`.

QEMU 11.1.3 with KVM passed two S3 cycles each with `--cpus 1`, `--cpus 2`
and `--cpus 4`. All six returns reported PM1_STS 0x8101. The checks
covered cancelling Sleep, preserving unsaved Notepad text, keyboard edits,
mouse movement, restoring the CPU count and shutting down. With HDA and
virtio SCSI present, the same ISO rejected S3 and passed two S0 cycles.
The minimal guest with firmware S3 disabled also fell back to S0 and
passed both sleep and wake cycles.

References include [ACPI 6.6, FACS and fixed registers](https://uefi.org/specs/ACPI/6.6/05_ACPI_Software_Programming_Model.html),
[ACPI 6.6, section 16](https://uefi.org/sites/default/files/resources/ACPI_Spec_6.6.pdf)
and [QEMU machine states and wakeup](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html).

## Power method interpreter

The kernel copies a checksummed DSDT of at most 1 MiB. It walks root
declarations and root scopes, respecting AML package boundaries. Only a
root sleep package supplies PM1 types. A byte sequence in an unrelated
buffer, nested scope or method cannot select the power-off command.
Unsupported root syntax or invalid tables can prevent ACPI shutdown.
There is no general AML namespace, resource enumerator or region I/O.

For the opt-in SeaBIOS S3 profile the kernel can load up to 16 KiB of
supplemental SSDTs with root integers and methods. The namespace holds
64 root entries and 16 field lists. Method execution supports integer
locals and arguments, named stores, arithmetic and logical expressions,
conditionals, nested calls and literal wake status packages. DSDT revision
sets the integer width. Each hook has a 4096-step budget and a nesting
limit of 24. Firmware cannot choose ports or memory addresses for I/O.

At boot and before every entry the interpreter evaluates `_PTS(3)` and
`_WAK(3)` on a private copy. Missing hooks are optional. A supplied
`_WAK` must return success with an effective state of zero or three.
Boot rejection keeps suspend-to-idle available. If a later check fails
the attempt is cancelled. Only a successful handoff through the firmware
waking vector commits the method stores. Unsupported hardware requests,
notifications and mutex operations fail without side effects.

The following focused check uses local copies of the binary F.22 DSDT
and FACP in the same directory. No HP firmware is distributed with the test.

```powershell
$env:DEADOS_HP_DSDT = (Resolve-Path target/power/DSDT).Path
cargo test --lib --locked --offline --target x86_64-pc-windows-msvc -p deados-kernel power:: -- --include-ignored
```

The captured table returned S3 types 5/5, S5 types 7/7 and both lid
states. Both HP hooks stopped on a write to `SLPT` without bindings.
The field occupies bits 0 through 3 in the HPDF SystemMemory region
and requests the global lock with preservation of other bits. A host
model supplied a cached OS selection, two CPUs, fixed AC and lid state,
and simulated platform services. Both root methods completed with
the captured EC0 methods, including BTDR, ITLB and PWUP. Checks
covered POST values, SMI arguments, traps, notifications, mutex
release, preservation of adjacent bits and low-battery thresholds
20 and 15. The model performs no physical I/O. It does not test HP
firmware side effects, thermal recovery or device power transitions.

The live [EC0 power monitor](battery.md#f22-firmware-power-data)
uses the same interpreter for read-only GACS and GBAP queries.
The Global Lock protects the HPDF snapshot. The monitor never
binds the writes required by the HP sleep hooks.

For QEMU, build the opt-in image above and run

```sh
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --aml methods
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --aml blocked
```

The first test injects an SSDT where wake success depends on a value
stored by `_PTS`. The second substitutes an unbound store and requires
S0 fallback.

The isolated release build passed PE checks and excluded concurrent
D3D11 changes. The tested `DeadOS-EC-Power.iso` SHA-256 was
`E93B0A560EA211D4FF7BBFA54FEEA509825B898862151542B13977AEEFDE5784`.
The Windows x64 workspace suite passed 896 tests with 17 ignored.
The focused run including both local F.22 tables passed all 26 power tests.

Each two-CPU KVM guest completed two cycles and a clean shutdown.
The injected method pair and the unchanged SeaBIOS profile reached
QEMU's suspended state and returned through the waking vector. Both
restored two CPUs, the unsaved document, keyboard editing and pointer
movement. The unbound write and the HDA plus virtio SCSI configuration
each used S0 idle and woke on the power button.

See [ACPI 6.6 chapters 7, 19 and 20](https://uefi.org/sites/default/files/resources/ACPI_Spec_6.6.pdf)
for the system methods, ASL semantics and AML encodings.

## Remaining physical checks

No physical suspend was attempted. With work saved and AC power connected,
check both wake paths, brightness, unsaved text, keyboard, touchpad, USB
and SD access, audio and manual Wi-Fi reconnect on the F.22 laptop.
Power draw, thermal behavior, long sleeps, removal of mounted media while
asleep and physical wake delivery remain unverified. The laptop still has
no session lock, S3 suspend or disk-backed hibernation.
