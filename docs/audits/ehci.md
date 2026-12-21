# EHCI input, storage and Ethernet verification

See [hardware limits](../HARDWARE.md#ehci-usb),
[FAT32 write checks](usb-storage.md#standard-ehci-and-xhci-write-checks) and the
[DeadBoot test prerequisites](deadboot.md#verification).

## Guest checks

Run the following command with the same OVMF code and variable template
as the standard boot checks. Omit `--kvm` for software emulation.

```sh
python3 scripts/verify_deadboot.py path/to/boot.iso --ehci --kvm \
  --code path/to/OVMF_CODE_4M.fd --vars path/to/OVMF_VARS_4M.fd
```

The 0.1.626 development build passed the following tests on Q35 with KVM,
1 GiB RAM, two virtual CPUs and standard VGA. Only the fallback case
enabled i8042. Each case booted the same optical image. No host USB devices
or writable data disks were attached.

| Case | Observation | BIOS | UEFI |
| --- | --- | --- | --- |
| One controller | Automatic startup reported both USB channels. Windows+R opened Run and clicking Cancel retired the process and its mappings. | Pass | Pass |
| Two controllers | E selected `verbose-boot ehci-usb`. The first controller reported only a keyboard and the second only a mouse. Both operated Run. | Pass | Pass |
| Checkpoint | Both channels present. The driver halted the controller and verified PCI bus mastering was disabled before debug exit 33. | Pass | Pass |
| Fallback | N selected `verbose-boot no-ehci-usb`. The EHCI function stayed unclaimed. PS/2 input opened Run and Escape closed it. | Pass | Pass |

A screenshot check also showed Run opening and closing at 1024 by 768.
The earlier input build passed the ten standard xHCI BIOS and UEFI boot
cases. QEMU intermittently warned about a periodic list base write with
the schedule enabled on UEFI. Two of three additional boots reproduced
the warning before kernel entry with QEMU diagnostics and COM1 captured
in order. All three reached the compositor.

## Standby, wheel and storage checks

After building the kernel and user programs, run
`python3 scripts/verify_ehci.py --kvm` on the ISO build host.
The runner creates private images under a temporary directory, attaches
an 8 MiB disk read-only and compares its SHA-256 before and after the tests.

The BIOS verification guest returned the expected digest `6a22decc` for
40 single-sector reads and a final 65-sector read ending at the last LBA.
Out-of-range and partial-sector reads failed. Writes were unsupported and
a stale disk handle returned absent after eject. The controller halted and
reported bus mastering disabled before debug exit.

The desktop guest mounted the 14,336-sector FAT16 partition read-only as D.
With the initial keyboard and mouse active, it attached two additional
keyboards and another wheel mouse. After removing the first spare and
both originals, the remaining keyboard launched Notepad on `D:\README.TXT`.
Screen captures showed a three-row scroll and an exact return to the
starting text. Before wheel support the same document remained at the top.
The new mouse used report protocol under
[HID 1.11 sections 6.2.2 and 7.2.6](https://www.usb.org/sites/default/files/hid1_11.pdf).

Windows+R launched `D:\USBTEST.EXE`, a copy of Winver. The process exited
and released its mappings. Removing the virtual disk withdrew its letter.
The same controller still accepted Windows+R and a mouse click on Cancel.
The test then unplugged the keyboard and mouse and reattached both alongside
a new disk on the old port. A whole FAT16 volume replaced the partition.
The new keyboard launched `D:\NEWTEST.EXE`, present only on the replacement.
The new mouse closed Run. Both disk images were unchanged.
A separate Q35 boot showed the About DeadOS dialog and the desktop after
removal. Neither test writes to a host USB device.

A mixed Q35 guest mounted one xHCI disk as D, an EHCI partition as E and
a whole EHCI FAT16 volume as F. It launched the test application from F.
Unplugging the disks in reverse order withdrew only the matching letter
each time. The existing `verify_xhci.py --kvm` regression also passed its
storage digest, root, hub and replacement-disk checks.

## Host checks and coverage gaps

The workspace library run on x86-64 Windows passed 825 tests with 15
ignored. EHCI tests cover profile gating, malformed capability pointers,
firmware timeout and release, nested translator addressing, interrupt
timing masks and invalid transfer completions.

An earlier input-only simulation exercised the driver enumeration code using
synthetic USB replies. The first hub's port 2 led to a second high-speed
hub. Its port 1 exposed a low-speed composite keyboard. The driver selected
boot protocol on interface 0 and used the second hub's address and port 1
for split transactions. That simulation left the storage sibling
unconfigured. A stuck port reset ended discovery before another address
was issued. The simulation did not execute DMA or measure bus timing.

A second local simulation exercised the current port polling and enumeration
code using synthetic GET_STATUS replies. Removing and replacing the low-speed
keyboard, high-speed storage sibling and then their parent hub reused the
USB addresses with new generations. The unaffected sibling stayed registered.
A further case removed the second hub just before a request to it.
The failed request originally stopped polling. After the fix the driver
confirmed removal on the upstream port, retired the remaining disk and
accepted both devices when the hub returned. These checks cover the
bookkeeping and control sequence only.

The SanDisk drive on the running laptop advertised a single high-speed
08/06/50 interface with endpoints 0x81 and 0x02, both 512 bytes. The
protocol test parses that configuration and checks the bulk queue heads.
Reading the descriptors from Linux does not validate physical disk I/O.

QEMU's keyboard and mouse operated at high speed on root ports. The guest
runs cannot establish split transaction timing, physical BIOS handoff or
the operation of the EliteBook's hubs.

## Physical check still pending

On the HP EliteBook 8460p, connect input devices before normal startup.
If COM1 is available, check for both Intel
controllers and the expected device path on the controller carrying the
external hub. USB addresses can vary.

| Depth | VID and PID | Expected speed ID |
| --- | --- | --- |
| 0 | `8087:0024` integrated hub | 3 |
| 1 | `05e3:0608` external hub | 3 |
| 2 | `046d:c30e` Logitech keyboard | 2 |
| 2 | `0781:5591` SanDisk drive | 3 |

Use the external keyboard to open Run, type and release keys, then close
the dialog with the mouse. Check the reported storage capacity and open
a known file on a supported volume. Eject before disconnecting. Reconnect
the keyboard and check that it accepts input again. Test vertical wheel
scrolling and remove the active mouse with a second mouse attached.
For recovery, press **N** at the next boot to skip EHCI. The internal
keyboard alone cannot establish USB input support.

## USB Ethernet

The EliteBook 8460p running Gentoo reported an ASIX AX88179A
(`0b95:1790`, bcdDevice `0200`) at 480 Mbit/s behind the Intel
`8087:0024` and Genesys `05e3:0608` hubs. Gentoo used NCM in configuration
2. The recorded third configuration is CDC ECM with MAC string index 5,
notification endpoint 81h and bulk endpoints 82h and 03h. No changes were
made to the live configuration. The fixture uses a synthetic MAC.

The wire contracts are [USB CDC ECM 1.2](https://home.codevoid.de/paste/ECM120.pdf)
for segment delimiters, functional descriptors, filtering and link events,
and [EHCI 1.0](https://www.intel.com/content/dam/www/public/us/en/documents/technical-specifications/ehci-specification-for-usb.pdf)
sections 4.8 and 4.10 for schedule transitions and queue advancement.
The [USB redirection protocol](https://github.com/SPICEorg/usbredir/blob/master/usb-redirection-protocol.txt)
defines the guest test transport.

After building the desktop image and user programs, run

```sh
python3 -B scripts/verify_usb_ethernet.py path/to/boot.iso --kvm --screenshots target/ecm
```

The 0.1.626 BIOS guest passed on QEMU 11.1.3 with KVM, a disconnected
Intel 82574L and a local USB redirection peer. USB keyboard, mouse and
read-only FAT16 storage shared the controller. The peer checked configuration
3, interface 1 alternate 1 and directed plus broadcast filtering. The guest
acquired 10.42.0.10, resolved its gateway through ARP and completed an ICMP
echo. A burst crossed the receive queue boundary and the peer verified
the zero-length packet after a 512-byte echo response.

With the screenshot option, Run opened CMD. Visual inspection of
`ipconfig /all` showed the disconnected Intel adapter and a connected
USB CDC Ethernet Adapter with the test address. Unindexed `netdiag`
showed one offer, one ACK and a reachable gateway. Cable loss withdrew
the lease. Both link recovery and USB removal followed by reconnection
at the same address produced fresh leases and successful gateway echoes.
Desktop shutdown halted EHCI and disabled bus mastering.

The guest uses a direct root port and an isolated network. Verification
on the physical hub chain, real link notifications and performance on
the EliteBook remain open. On the laptop, disconnect the built-in Ethernet
cable to check the USB route and repeat the cable and adapter tests.
