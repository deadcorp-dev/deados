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
