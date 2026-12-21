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
| BATP | 0x84 | 4–5 | BAT0 and BAT1 presence |
| BSEL | 0x86 | 0–3 | Current battery index |
| BFC | 0x8d | 0–15 | Last full charge |
| BST | 0x99 | 0–3 | Battery state |
| BRC | 0xa1 | 0–15 | Remaining capacity |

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

DeadOS hardware port timing and live pack readings have not been verified.
For a physical check, compare the EC0 power line on COM1 and the taskbar
dialog with the known AC-only state. With a pack installed, compare the
percentage against the firmware and check adapter transitions.
