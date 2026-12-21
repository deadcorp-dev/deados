# Intel Sandy Bridge LVDS verification

## Hardware observations on 2026-12-15

The HP EliteBook 8460p with BIOS 68SCF F.22 booted a Linux live system
through legacy BIOS. The initial VESA framebuffer was 1024 by 768 BGRX
with a 4096-byte pitch. After the Linux graphics driver took ownership,
the internal LVDS panel used pipe A at 1366 by 768, 60 Hz and 69.3 MHz.
The 128-byte EDID base block passed its checksum. Linux reported no
connected external output.

The host bridge was 8086:0104. The GPU was 8086:0126, subsystem 103c:161c,
with a 4 MiB register BAR and a 256 MiB graphics aperture. The low
graphics control word was 0x0209. The host bridge reported a 32 MiB
graphics allocation above the 2 MiB global translation table. These
observations do not establish which pages the BIOS mapped or which
pipe, fitter or power settings it left active at handoff.

## DeadOS 0.1.471 test image

The host workspace passed 523 library tests with 15 ignored. The
[register model](../../kernel/src/drivers/intel_display_protocol/tests.rs)
exercised both pipe selections, the 5504-byte pitch, clipped aperture
rejection, an inactive or stalled pipe, missed updates, rollback,
software scaling on the original plane and restoration at shutdown.
The model simulates vertical blank and register latching.

The release build used cached resource objects and Linux ISO mastering.
SHA-256 of `DeadOS-0.1.471-IntelGen6-test.iso`

```text
c61d8b6736423f77de83d106d4aac329c20a5cb4fa303851ea6a646903170cfb
```

All ten standard and four widescreen [guest cases](deadboot.md) passed
under QEMU/KVM with SeaBIOS and OVMF. They exercised Standard VGA and
BasicDisplay, including resolution changes in Display Properties and
timed rollback. A separate BIOS run opened, resized and closed My Computer.
The resized Explorer window, desktop icons and build label were visible.

## Desktop diagnostics on 2026-12-15

The Linux live session remained running. Its display status reported
pipe A active at 1366 by 768, a second fixed mode at 40 Hz, and a disabled
pipe B. The active Linux framebuffer used XR30. This describes the
Linux driver after takeover. The initial VESA framebuffer occupied
3 MiB. Its visible size does not establish how many pages were mapped
in the graphics translation table at boot.

The host workspace passed 525 library tests with 15 ignored. The new
checks use the laptop's host bridge configuration, reject unlocked or
inconsistent memory reservations, and retain diagnostic counts for a
simulated mapping that ends after 768 of 1032 required pages.

The second image used the same build procedure. SHA-256 of
`DeadOS-0.1.471-PanelInfo-test.iso`

```text
9de675db942260cb74686aac855dd5e929ed6240fe041f5633d169e843b87477
```

All ten standard guest cases and four extended widescreen cases passed
on this image. The widescreen cases opened Advanced, checked the screen
change and restoration after Enter, then switched resolutions and waited
for automatic rollback under both SeaBIOS and OVMF.

Separate QEMU/KVM BIOS runs captured Display Properties before, during
and after the report. With Standard VGA the report showed 1024 by 768
at 4096 bytes per row and one-to-one output. With Basic display and
the laptop shortcut, it showed a 1366 by 768 desktop scaled to 1024 by
576 inside a 1024 by 768 output. Neither run exercised Intel registers.

## EliteBook 8460p report, 2026-12-15

The user reported LVDS pipe A at 1366 by 768, 1032 of 1032 linear
graphics pages, `native 1366x768 available` and `No GGTT test space` in
the Advanced dialog. The last line was from the original 64 to 65 MiB
search. It does not distinguish an occupied range from a failed reread.
The panel probe passed independently of the scratch search. The report
does not identify the active output pitch or confirm a mode change.

With the expanded 32 to 512 MiB search, the user then reported
`GGTT nonzero invalid entries`. The scan saw no zero entries and at
least one nonzero entry with bit 0 clear. This result gives neither
the count nor the owner of those entries. The search did not return a
candidate. The driver leaves the table unchanged.

## Remaining physical test

Use [Display Properties](../HARDWARE.md#desktop-display) on the EliteBook.
Record the firmware size, display output, pitch and desktop. Switch to
1366 by 768 in Display Properties and let confirmation expire. Check the
right edge, taskbar, pointer alignment and return to the original size.
Repeat and keep the change. Verify the Basic display entry independently.

## EliteBook keys and backlight, 2026-12-21

The 8460p running Gentoo from a live CD visibly dimmed and brightened
with Fn+F9 and Fn+F10. A temporary input filter limited to brightness,
volume and mute saw all five actions on the AT translated keyboard.
The HP WMI and ACPI video inputs did not report them. The keyboard
mapping gave these translated set 1 make codes on this board.

| Action | Extended scan |
| --- | --- |
| Dimmer / brighter | E0 12 / E0 17 |
| Volume down / up | E0 2E / E0 30 |
| Mute | E0 20 |

Read-only observations under Gentoo showed LVDS 0x80200302 on pipe A,
CPU and PCH PWM controls both 0x80000000 and PCH period/duty 0x02880000.
CPU duty changed from 0x022A to 0x00F0 between samples. DeadOS reports
duty as a percentage of the period (648 here). Linux's user-visible
brightness scale can differ. The relevant Intel Sandy Bridge PRM registers
are in volume 3 [part 2, pp. 56–57](https://kiwitree.net/~lina/intel-gfx-docs/prm/snb/snb_ihd_os_vol3_part2.pdf#page=56)
and [part 3, pp. 54–55](https://kiwitree.net/~lina/intel-gfx-docs/prm/snb/snb_ihd_os_vol3_part3.pdf#page=54).

The host register model checked both pipes, CPU and PCH duty selection,
unchanged period, level limits, invalid configurations, ignored writes
and access after stop. The keyboard tests checked make and break codes,
unprefixed letters and plain F9/F10. In a separate QEMU test build a
software register model supplied the backlight and injected scans went
through the keyboard decoder. Dimmer and Brighter took the displayed
level from 50% to 45% and back. Win+F9 and the two injected brightness
keys then showed 45%, 40% and 45% in Settings and on the taskbar.
Repeated steps stopped at 5% and 100%, disabling the corresponding
button. Plain F9 and F10 left the level unchanged.

The workspace library run passed 838 tests with 15 ignored. A separate
release image built in an isolated tree without the simulated input or
backlight passed the PE checks and booted under QEMU/KVM with i8042,
Standard VGA and virtual HDA. Volume down, mute and volume up displayed
95%, Muted and 100% in sequence. Settings omitted brightness, showed
the color depth and opened the resolution list. The audio sink was
silent. SHA-256 of `DeadOS-Fn.iso` was
`bf9e0e04d2bbdcfa048f0306bf02ae50c4a9dd60f986c381d5f24e4c227c8995`.

Physical verification still requires booting DeadOS on the 8460p.
Check the initial level, both keys and both buttons, then switch
resolution and repeat. Check that the panel stays lit at minimum and
that Basic display omits brightness controls. Gentoo's active PWM
configuration may differ from the one left by firmware.

## EliteBook VGA mirroring

On 2026-12-21 Gentoo on the 8460p reported the internal LVDS panel
connected and VGA disconnected. No monitor was available. No display
registers were programmed on that machine during this check.

The x64 MSVC workspace library run passed 877 tests with 15 ignored.
Five Intel VGA model tests cover GMBUS ownership, timeout, NAK, invalid
EDID and unsuitable inputs, route conflicts, shared scanout, refused
stride changes, stale or missing training events, ignored writes,
stopped scanlines, rollback, cleanup retry, blanking and shutdown.
The model supplies register responses. It cannot establish physical
clock stability, DAC routing or image quality.

The isolated test build used the earlier 118e7564 tree with the laptop
changes overlaid through the Wi-Fi recovery work and this VGA change,
excluding concurrent D3D11 work. The release kernel, Explorer and
shared runtimes built and the PE checks passed. QEMU/KVM used Standard
VGA at 1024 by 768. Win+P displayed the unavailable message and Enter
dismissed it. A separate disposable build substituted the display
service results for the user interface test. Win+P reported no monitor,
then mirroring on, then off. Clicking VGA in Settings reported on again.
The service substitution is absent from the private DeadOS-VGA.iso
(SHA-256 41461633cb015749828eb484ace38729feaca5e2b9096c89a041faf0e2e20436).

For physical verification, start DeadOS with only LVDS active, select
1024 by 768 and try Win+P without a cable. Connect an analog monitor
advertising the supported timing, repeat and compare moving windows,
pointer and colors on both screens. Check that Win+P stops the signal,
that blanking stops it and that 1366 by 768 works again after shutdown
of the VGA path. Check an unsupported monitor for refusal without a
change on the panel.

## EliteBook digital mirroring

On 2026-12-21 the Gentoo LiveCD reported an active LVDS connector,
VGA disconnected and all three DP and three HDMI connector entries
disconnected. Its I2C device names paired the DP entries with AUX B,
C and D and the HDMI entries with GMBUS B, C and D. These entries do
not establish which connectors are physically wired on the laptop
or on a dock. No external monitor or adapter was attached.

The x64 MSVC workspace library run passed 881 tests with 15 ignored.
The register model exercises the three digital routes, DDC selection,
AUX deferral, short replies, two-lane training and drive adjustment,
HDMI vendor block parsing, DVI fallback and shared scanout. Failures
include refused clock recovery, missing equalization, link loss after
training and ignored writes. The tests check cleanup and retry. They
cannot establish electrical operation, color accuracy or adapter
compatibility.

The isolated build used the same laptop build tree as the VGA test,
with the digital display changes overlaid and concurrent D3D11 work
excluded. Release kernel, runtime, Explorer and PE checks passed.
A disposable QEMU/KVM build supplied simulated service results.
Win+P reported no monitor, then DisplayPort enabled, then mirroring
off. Clicking Project on the Settings page reported HDMI enabled.
The private DeadOS-Digital.iso uses the real driver and has SHA-256
77cda049b66d37d22efe7fb2c9fcb7106b08fdb5c3a2224324bd28268632d9b8.
On QEMU Standard VGA the image displayed an unavailable message on
Win+P, returned to the desktop on Enter, omitted Project in Settings
and shut down cleanly.

Physical checks remain open. Boot with LVDS only, select 1024 by 768,
then connect a DP monitor and toggle Win+P. Compare motion and colors
on both screens and check sleep, wake and a second activation. Repeat
with a passive DP-to-HDMI adapter and an HDMI monitor. Check an
incompatible monitor for refusal and repeat the VGA regression checks.
