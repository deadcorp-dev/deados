# Sleep verification

## Scope

On 2026-12-21 the EliteBook 8460p Gentoo LiveCD reported
`freeze mem disk` and `s2idle [deep]`. Those are Linux capabilities.
On this laptop DeadOS keeps the platform in S0. It uses the
[fixed power button and lid profiles](power-controls.md) and never writes
a sleep type, changes the firmware waking vector or invokes AML.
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
DSDT S3 package qualifies. The driver rejects additional SSDTs and known
sleep hooks. This is a fixed profile without an AML interpreter. The F.22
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

## Remaining physical checks

No physical suspend was attempted. With work saved and AC power connected,
check both wake paths, brightness, unsaved text, keyboard, touchpad, USB
and SD access, audio and manual Wi-Fi reconnect on the F.22 laptop.
Power draw, thermal behavior, long sleeps, removal of mounted media while
asleep and physical wake delivery remain unverified. The laptop still has
no session lock, S3 suspend or disk-backed hibernation.
