# EliteBook power verification

## Firmware evidence

The Gentoo LiveCD on the HP EliteBook 8460p reported board 161C,
BIOS 68SCF F.22, LPC 8086:1c4f at 00:1f.0 with subsystem 103c:161c,
AC online and BAT0 and BAT1 both absent. Both PNP0C0A status values
were 15. The laptop had no battery installed.

The ACPI FACP and DSDT came from Linux sysfs. The F.22 DSDT had
152193 bytes and SHA-256
`5308C2BA6C38328496672DCE23A067D399267B7B81D279098FB916F8BBD53495`.
The native admission function accepted the captured tables. Changing
one EC0 byte and repairing the table checksum caused rejection.
The layout fingerprint covers the EC0 Device object at offset 0x6934
for 0x1c4b bytes. It excludes unrelated platform address fixups.

The firmware describes a PNP0C09 device with data port 0x62, status
and command port 0x66 and byte-access ECRM fields. The table below
records the observed interface for this firmware only.

| Field | EC byte | Bits | Purpose |
| --- | --- | --- | --- |
| ADP | 0x84 | 0 | Adapter online |
| ADID | 0x84 | 1–2 | Adapter identifier read by UPAD |
| BATP | 0x84 | 4–7 | Presence mask, low two bits for BAT0 and BAT1 |
| BSEL | 0x86 | 0–3 | Current battery index |
| BFC | 0x8d | 0–15 | Last full charge |
| BST | 0x99 | 0–3 | Battery state |
| BRC | 0xa1 | 0–15 | Remaining capacity |

## F.22 firmware power data

The LiveCD reported ACPI NVS at 0xbc947000 through 0xbcf77fff.
The captured FADT points to a 64-byte version 1 FACS at 0xbcf41000.
The DSDT declares a 0x17c-byte HPDF region at 0xbcf66e18. Addresses
can change across boots. Admission checks both ranges against the
current memory map, retained memory and ACPI tables. Legacy and
extended pointers must agree. Each region needs a single NVS owner.

With SCI enabled the sampler tries the FACS Global Lock at offset 16.
It never queues a request. Under the lock it reads the low nibble
of HPDF byte zero (SLPT) and the four bytes at 0x55 (DTCD).
The sampler releases the lock before running any methods. A waiting
firmware owner gets GBL_RLS through PM1a_CNT with SLP_EN clear.
A busy lock or nonzero SLPT invalidates this sample.

The interpreter runs EC0.GACS, UPAD and GBAP on a fresh copy of the
EC0 state with ECRG set for the supplied sample. BTMX and ECMX are
private to that evaluation. DTCD bit 11 enables the override and
bit 12 then indicates offline. No method can write a device field.
The monitor rereads byte 0x84 after the pack checks and rejects a
changed byte. The direct EC fallback uses only presence bits 4 and 5.

See [ACPI 6.6 sections 4.8 and 5.2.10.1](https://uefi.org/sites/default/files/resources/ACPI_Spec_6.6.pdf)
for the fixed registers and Global Lock. The HP field definitions and
override behavior come from this laptop's DSDT.

## Checks and limits

The workspace library tests exercise adapter transitions, both pack
indices, mismatched and multiple packs, absence, mid-read removal,
unknown capacity, charge thresholds, busy buffers and timeout.
The [Win32 status fields](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-system_power_status)
are returned through GetSystemPowerStatus. Both x64 and x86 providers
built. The desktop guest exercised x64.

The isolated desktop ISO had SHA-256
`83F039DF0502A30646A13ECAD286B10C040129336AA48CD8A8DE8EA4D026E292`.
QEMU/KVM with no supported EC passed the EHCI tray regression in
`scripts/verify_usb_write.py --tray --ehci`.

A separate test build substituted simulated EC ports and bypassed board
admission. It exercised the sampling logic, kernel request, provider and
Explorer. The gauge cycled from no battery to 74% charging, 8% on battery,
100% on AC and back to empty. Clicking the icon showed the corresponding
status dialog. Enter closed it. The simulated ports are absent from the
normal ISO.

A second isolated QEMU/KVM build loaded the captured F.22 methods
and used simulated EC ports, firmware bytes, SCI enable and Global Lock.
It bypassed board and physical memory admission. With EC byte 0x84
held at 0x11 and capacity fixed at 3700 of 5000, clicking the taskbar
gauge showed 74% on AC. Changing only DTCD to 0x1800 changed the dialog
to 74% on battery. Enter dismissed both dialogs. A held lock produced
a busy result and hid the gauge. Releasing it and clearing DTCD brought
back the gauge with the plug symbol. Host checks also covered the
opposite override, a pending firmware request on release, overlapping
ranges and refusal of a sample during a sleep transition.

DeadOS hardware port timing and live pack readings have not been verified.
For a physical check, compare the EC0 power line on COM1 and the taskbar
dialog with the known AC-only state. With a pack installed, compare the
percentage against the firmware and check adapter transitions.
