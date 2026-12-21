# Lid, panel and power-button verification

## EliteBook 8460p observations, 2026-12-21

The [captured ACPI tables](battery.md) describe board 161C with BIOS
68SCF F.22. Gentoo reported an open PNP0C0D lid and a fixed power button.
The PNP0C0E sleep button is separate. The 51-byte lid device at DSDT
offset 0xc1ae returns EC0.CLID. This is bit 7 of indexed byte 0x8c,
accessed through the MAIO selector at 0x200 and data at 0x201. Reading it
requires a selector write. The data port is read only. The driver checks
both the EC0 fingerprint and the lid object before using those ports.
The [power AML interpreter](sleep.md#power-method-interpreter) finds the
direct LID device under the system bus, checks PNP0C0D and evaluates
`_LID` against both possible CLID samples at boot. Polling uses the
verified results. The offset above identifies the capture only.
A host check accepted the captured tables and rejected a changed CLID
path. See [ACPI lid status](https://uefi.org/htmlspecs/ACPI_Spec_6_4_html/09_ACPI-Defined_Devices_and_Device-Specific_Objects/ACPIdefined_Devices_and_DeviceSpecificObjects.html#lid-device).

The FADT specifies PM1a event and control ports 0x400 and 0x404.
On the admitted HP and QEMU PC profiles, the kernel checks the FADT,
requests ACPI ownership if necessary and verifies SCI_EN. It polls the
fixed button every 100 ms. It changes only PWRBTN_EN in the enable word
and acknowledges only PWRBTN_STS in the status word. The SCI route stays
masked. Shutdown clears the enable bit if this session set it.
The fixed-button path does not install an AML event handler or enable
general-purpose events.

[ACPI tables 4-16 and 4-17](https://uefi.org/sites/default/files/resources/ACPI%206_2_A_Sept29.pdf#page=138)
specify that the button status can latch independently of its enable.
On QEMU 11.1.3, a monitor power-button event left PM1_STS at 0x0001
with PM1_EN zero. With bit 8 enabled the same event produced 0x0101,
which returned to 0x0001 after polling.

## Verification

The workspace library run passed 851 tests with 15 ignored. Checks
included malformed fixed-event layouts, bouncing or stuck status,
lid debounce, display holds, shell ownership, duplicate requests and
the [Intel backlight model](intel-display.md#elitebook-keys-and-backlight-2026-12-21).
The model covered CPU and PCH control, a mode change while blanked,
refused writes, changed periods, firmware relighting and driver stop.

An isolated release build passed PE checks. SHA-256 of `DeadOS-Lid.iso`
was `ac3fc320504cdd9f8e85f3e03a41999c10fc92896bc837fe6ccd6eb703c8affe`.
Under QEMU/KVM with SeaBIOS, a monitor power-button press opened the
shell dialog. A second press left that dialog in place. Escape returned
to the desktop. A new press followed by Enter authorized power-off,
retired processes and stopped the guest.

A separate test image substituted lid samples and the Intel register
model and shortened the idle interval to 2.4 seconds. Closing the lid
changed duty from 554 to zero. Pointer motion while closed left it at
zero. Opening restored 554. The idle timeout then produced zero and
mouse movement restored 554 again. The release image uses ten minutes.

## Physical checks still needed

On the EliteBook, check for CLID and fixed button status port 1024 on
COM1. Set a moderate brightness, close the lid, reopen it and compare
the level. Confirm that display idle blanks the panel and that pointer
input wakes it. With work saved, briefly press the power button and
cancel the dialog. A long press can force a hardware power cut.
Firmware handoff, the live sensor, PWM output and button delivery in
DeadOS remain unverified on this laptop.
