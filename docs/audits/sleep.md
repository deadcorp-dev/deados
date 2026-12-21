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

## HD Audio across S3

The only optional PCI device in this profile is one QEMU `intel-hda`
controller. Admission requires the running driver to own the enumerated
function and its original 32-bit memory BAR. After both streams pause,
the driver checks all stream RUN bits, stops CORB and RIRB, then disables
PCI bus mastering and memory decode. On either return path the driver
checks the controller identity, restores BAR0, resets the link and
rebuilds the command rings using their existing pinned buffers. The
software ring cursor also returns to zero. See the [Intel HD Audio
specification, sections 3, 5 and 7](https://www.intel.com/content/dam/www/public/us/en/documents/product-specifications/high-definition-audio-specification.pdf).

The driver checks the output and any previously discovered input route
before restarting clients. A failed restore marks the audio device failed
and keeps its DMA allocations pinned. The desktop can still resume and
the next Sleep uses S0 idle. Failure to isolate DMA on the identified
controller stops the guest.

Build `mic.exe` using the [capture probe instructions](audio.md#microphone-capture).
With a fresh output path and just that file in the fixture tree, run in WSL

```sh
iso="$PWD/target/DeadOS-HDA-Resume.iso"
python3 scripts/image.py "$PWD" --qemu-s3 --fixture-tree "$PWD/target/capture/probe" --output "$iso"
python3 scripts/verify_sleep.py "$iso" --kvm --s3 --hda
python3 scripts/verify_sleep.py "$iso" --kvm --s3 --duplex
python3 scripts/verify_sleep.py "$iso" --kvm --no-codec
```

The previous SMI image booted the output device but rejected S3.
The isolated release fixture had SHA-256
`2AF30C913F65A69664906F12A5CD631CBE7443059BD72949064001E7C34D111F`.
The two-CPU KVM guest completed two firmware wake cycles with each codec.
With `hda-output`, the taskbar speaker test after the second wake produced
440 Hz on the left and 880 Hz on the right, with silence on the opposite
channel. With `hda-micro`, each cycle ran a fresh `C:\mic.exe d` client.
It kept both WASAPI streams open across Sleep, refilled silent render
buffers as playback advanced and verified 600/1000 Hz synthetic input on
both sides of one discontinuity. Neither direction used host audio hardware.
With no codec the driver failed to start, S3 admission failed and both
S0 cycles passed. The same image passed the timed AML and virtio SCSI
fallback checks. A separate instrumented build first rejected entry
after quiescing HDA, verified restoration, then simulated a route failure
on a firmware wake. PCI command read back 0x400, the desktop returned
and the following Sleep used S0 idle. Both edits and shutdown passed.

The workspace library run passed 905 tests with 18 ignored. All 36 focused
power tests passed with the captured EliteBook DSDT.

## Power method interpreter

The kernel copies a checksummed DSDT of at most 1 MiB. It walks root
declarations and root scopes, respecting AML package boundaries. Only a
root sleep package supplies PM1 types. A byte sequence in an unrelated
buffer, nested scope or method cannot select the power-off command.
Unsupported root syntax or invalid tables can prevent ACPI shutdown.
There is no general AML namespace, resource enumerator or region I/O.

For the opt-in SeaBIOS S3 profile the kernel can load up to 16 KiB of
supplemental SSDTs with root integers, flat integer packages, private
mutexes and methods. Names and package elements share 64 slots. There are also
16 field lists. Method execution supports integer locals and arguments,
named stores, arithmetic and logical expressions, conditionals, bounded
While loops, local Increment, nested calls and literal wake status packages.
Index can target a Store or supply a DerefOf directly. References cannot
escape. Out-of-range access and reading an uninitialized slot fail. DSDT revision
sets the integer width. Each hook has a 4096-step budget and a nesting
limit of 24. Firmware cannot choose ports or memory addresses for I/O.

The sole interpreter owner can acquire one level-zero SSDT mutex
at a time with timeout 0xffff. The hook must release it before
returning. Nested ownership, an unmatched release or a declaration
of the Global Lock disables that path. The QEMU profile accepts
Stall requests up to 100 microseconds each and imposes a local
budget of 1000 microseconds per hook. The validation pass accounts
for time without waiting. The actual hooks use the calibrated TSC,
with a new starting timestamp after the firmware handoff. See the
[ACPI ASL reference for Stall, Acquire and Release](https://uefi.org/specs/ACPI/6.5/19_ASL_Reference.html).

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
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --aml packages
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --aml runaway
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --aml timed
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --aml overtime
python3 scripts/verify_sleep.py target/DeadOS-S3.iso --kvm --aml locked
```

The first test injects an SSDT where wake success depends on a value
stored by `_PTS`. The second substitutes an unbound store and requires
S0 fallback. The third fills a three-element package with a loop
and checks its last element on wake. The fourth requires an endless
loop to consume its budget and leave S0 idle available.
The timed case protects both waits with a local mutex. The final
two require fallback if the time budget is exceeded or the hook
returns while it still owns the mutex.

The isolated release build passed PE checks and excluded concurrent
D3D11 changes. The tested `DeadOS-SMI.iso` SHA-256 was
`E7BF2BBBF38979DBE97AEEC4A32B2B72573E7BE1A118A8A17BA26FD49A854913`.
The Windows x64 workspace suite passed 905 tests with 18 ignored.
The focused run including both local F.22 tables passed all 36 power tests.

Four two-CPU KVM guests each completed two cycles and a clean shutdown.
The timed and package methods reached QEMU's suspended state and
returned through the waking vector with PM1_STS 0x8101. Both restored
two CPUs, the unsaved document, keyboard editing and pointer movement.
The timed guest logged 51 microseconds requested per cycle. The test
counts requested delays and does not measure their physical duration.
The held mutex and over-budget waits were refused with Type and Limit,
respectively. Both guests used S0 idle and woke on the power button.

See [ACPI 6.6 chapters 7, 19 and 20](https://uefi.org/sites/default/files/resources/ACPI_Spec_6.6.pdf)
for the system methods, ASL semantics and AML encodings.

## EliteBook sleep service

The F.22 boot diagnostic checks the captured SSMI and GSWS methods
against a private model. It resolves SSMI in the system bus scope and
GSWS in PCI0, following the reopened root scopes for the PMIO field
lists. The model checks the five consecutive 32-bit HPDF fields at
byte 0x11, the SSMP byte and the APMS bit against this firmware.
No physical mailbox, controller, interrupt or port is accessed by
the diagnostic. Its result counts simulated requests only.

The capture test invokes the methods through the HP sleep and wake
hooks. Before sleep the observed argument pairs are (0xea83, 0)
and (0x5d, 3). On wake they are (0xea80, 0) and (0x5d, 1).
The remaining arguments are zero. The model requires MSMI ownership,
ordered mailbox stores, idle status before the trigger, a 50 microsecond
settling request and idle status before the response read. Busy polls
each request one microsecond. The model supplies the response and
checks the return value and mutex release. A stuck flag on either
side exhausts the instruction budget. A fresh request starts cleanly.

The host checks also changed individual declarations, the trigger
and the settling time while retaining valid table checksums. These
changes invalidated the simulation without disabling lid or S5 data.
An isolated KVM build supplied the local DSDT and reported four
simulated requests before completing two timed SeaBIOS S3 cycles.
The simulated responses provide no evidence of real SMI completion.

## EliteBook thermal methods

The F.22 thermal scope has its own namespace. At startup a private
probe runs RETD followed by INTM(1), including OTHI, ECTI and NTHS.
The probe checks the six entries in each of LARE, LARP, CUZO and
LATR, plus THSC and WHTR. With the modeled EC available, the
captured code issues two rounds of status changes for CPUZ, GFXZ,
EXTZ, LOCZ and BATZ. They yield a combined mask of 0x1f. This does
not install thermal event handlers or change hardware. The test
model also executes those methods from the captured HWAK sequence.

The fan query uses one EC read of FRDC at 0x2e after a successful
power sample at startup or wake. GFRM receives a private copy under
its modeled ECMX mutex. The captured method returns zero for a zero
counter. Otherwise it divides 245760 by the counter, rounding to
the nearest integer. The capture test checks every byte value.
The target at 0x2f and the thermal selector at 0x22 receive no writes.
A zero result alone cannot establish the fan's physical condition.

An isolated KVM build supplied the F.22 tables, simulated EC ports
and firmware memory, and bypassed laptop admission. The startup
probe reported mask 31. Counters 96, 80 and 0 produced 2560, 3072
and 0 RPM at startup and after two S0 wakes. Each sample refreshed
the 74% AC reading. The guest retained and edited the unsaved
document after both wakes. No live fan measurement was attempted.

See [ACPI ASL reference, Index and Increment](https://uefi.org/specs/ACPI/6.5/19_ASL_Reference.html)
and [AML grammar, section 20.2.5](https://uefi.org/sites/default/files/resources/ACPI_Spec_6_5_Aug29.pdf).

## Remaining physical checks

No physical suspend was attempted. With work saved and AC power connected,
check both wake paths, brightness, unsaved text, keyboard, touchpad, USB
and SD access, audio and manual Wi-Fi reconnect on the F.22 laptop.
Power draw, thermal behavior, long sleeps, removal of mounted media while
asleep and physical wake delivery remain unverified. The laptop still has
no session lock, S3 suspend or disk-backed hibernation.
