# Suspend-to-idle verification

## Scope

On 2026-12-21 the EliteBook 8460p Gentoo LiveCD reported
`freeze mem disk` and `s2idle [deep]`. Those are Linux capabilities.
DeadOS keeps the platform in S0. It uses the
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

## Checks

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

## Remaining physical checks

No physical suspend was attempted. With work saved and AC power connected,
check both wake paths, brightness, unsaved text, keyboard, touchpad, USB
and SD access, audio and manual Wi-Fi reconnect on the F.22 laptop.
Power draw, thermal behavior, long sleeps, removal of mounted media while
asleep and physical wake delivery remain unverified. This mode provides
no session lock, S3 suspend or disk-backed hibernation.
