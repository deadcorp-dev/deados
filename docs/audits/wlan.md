# Wireless discovery and multiple adapters, 2026-12-15

The EliteBook 8460p under Gentoo 7.2.5 showed Intel Ethernet 8086:1502
and no PCI wireless controller, USB wireless adapter or Linux wireless
interface. This observation does not distinguish an absent card from a
disabled device or a hardware fault.

The workspace passed 547 library tests with 15 ignored. The WLAN model
checks known, unknown and mismatched PCI IDs, saturation, truncated
modules and one-byte mutations at every position. An isolated image with
the four-byte test payload and the unchanged x64 `user/tests/ip_helper.rs`
probe reported valid module integrity. The probe returned 0 on both
Windows 10.0.26100 x64 as a non-elevated user and the BIOS guest with
two adapters. It checks invalid parameters, buffer size negotiation,
linked-list bounds, alignment, names and address strings.

The standard image passed all ten boot cases. Running
`scripts/verify_deadboot.py` with `--network` and the usual firmware paths
passed on both SeaBIOS and OVMF under KVM. Isolated QEMU user networks
assigned 10.31.0.15 to RTL8139 and 10.32.0.15 to Intel 82574L.
The console showed both MACs and distinct DHCP servers, separate NETDIAG
reports and an empty wireless inventory. Removing carrier from the Realtek
adapter preserved the Intel report. Restoring carrier reacquired the lease
and restored the initial IPCONFIG display. No physical radio was exercised.

SHA-256 of `DeadOS-0.1.471-WLAN-P1.iso` without the test payload

```text
7315145d93eb28fcf9f589a7a98233a05a82e7806f0e790d371e529c2301c1bd
```

## EliteBook 8460p after BIOS WLAN enablement

The same Gentoo system now enumerated 0000:24:00.0, class 028000,
8086:4238 revision 3E, subsystem 8086:1111. Linux identified an Intel
Centrino Ultimate-N 6300, using iwlwifi and iwldvm with firmware
9.221.4.1 build 25532. The PCI command indicated memory decode on and
bus mastering off during the detached test. CSR hardware revision was
0x74. Both Linux RF blocks were clear.

The [Linux lab harness](../../scripts/verify_iwl6300.rs) builds with
`rustc --edition 2024 -O scripts/verify_iwl6300.rs` on x86-64. It takes
the Linux debugfs `iwldvm/data/nvm` text saved before detaching the card
and the firmware path. It requires exclusive access to the unbound D0
function at that address. The lab wrapper checked the disconnected
interface and wired SSH route before unbinding iwlwifi. It enabled PCI
memory access as needed and restored the enable count and driver binding
on exit. No DeadOS boot or PCI passthrough was involved.

The production Rust shadow reader matched all 2,048 Linux bytes including
the address. Calibration version 6, RF configuration 771C and 13/24 valid
channel records agreed with the Linux data. The harness rejected a final
byte mutation before touching the card. The unmodified 454,608-byte file
passed the production SHA-256 check. The hardware transfer verified both
stages with the same Rust HBUS functions in about 508 ms, leaving processor
reset asserted. Linux regained wlo1. No RF traffic, RX DMA, calibration
commands or firmware execution were tested by DeadOS.

Firmware SHA-256

```text
5babe59eda1022a45b2ae0460e13302eff0b3575b776e86fa68e50dfce62f94f
```

The x64 MSVC workspace library run passed 555 tests with 15 ignored.
The 6300 model covers power and semaphore timeouts, rollback, EEPROM
signature, ECC, identity and pointer checks, hardware switch states,
stage order, verification mismatch, wrong hashes and truncated sections.

A private build with the above firmware included the unmodified payload
and its redistribution notice. KVM passed ten boot cases across SeaBIOS
and OVMF, plus both network runs. Each run required a positive kernel
firmware envelope integrity report. The network runs exercised both wired
adapters, DHCP lease recovery and the WLAN console command. These guests
had no Intel 6300. They cannot establish that the boot-time PCI and PnP
path or the live switch query works on the laptop.

SHA-256 of `DeadOS-0.1.471-Intel-6300.iso`

```text
d526e6436e376211c03e66c471c27eb0e3928bfc6a3dc088f56edd498f05de53
```

A separate SeaBIOS network run without any WLAN boot module passed.
The console screenshot after `NETDIAG /WLAN` showed the empty PCI
inventory message, inactive wireless networking and a returned prompt.

## Intel 6300 initialization firmware and first receive batch

The current [lab harness](../../scripts/verify_iwl6300.rs) extends the
earlier readback test. Gentoo exposed no IOMMU group for the adapter.
The isolated test left PCI bus mastering off throughout and polled
the device's interrupt register with interrupt delivery masked. The
disconnected WLAN device was temporarily detached from iwlwifi. Ethernet
remained the SSH route. After the same NVM comparison and SRAM readback,
the Rust startup path cleared ALIVE, released processor reset, observed
a new ALIVE indication and reset the controller. The last run measured
about 534 ms including transfer and verification. Final CSR RESET was
0x101, INT was zero, and GP was 0x080003d0. PCI memory decoding was on
and bus mastering was off before rebind. Gentoo reclaimed wlo1 with both
RF blocks clear. Linux reported no hardware or software interrupt errors
after rebind.

The workspace x64 MSVC library run passed 559 tests with 15 ignored.
The receive transport model checks descriptor units and address limits,
the first eight published buffers, completion bounds and ordering,
malformed or unexpected ALIVE headers, a stale interrupt, an RF block,
an already-enabled TX channel, failed base and PCI command readback,
missing interrupt, missing reply, firmware failure and a stuck RX stop.
The model checks that PCI bus mastering is revoked and the processor
reset after startup. It supplies synthetic completions. No physical
receive DMA or calibration command was exercised.

The private test image was built using both `--iwl6300-rx` and
`--wlan-firmware 8086:4238` with the above Intel file. Its SHA-256 is

```text
f1956ac6406490551225218c2bff331b6f8dd7c52e5db041d172e01a560af266
```

`scripts/verify_deadboot.py --iwl6300-rx` passed the ten SeaBIOS and
OVMF boot cases on KVM. Adding `--network` passed both two-adapter
runs including DHCP recovery and console diagnostics. The harness
required firmware module integrity on every boot and the RX option
on the default entry only. These guests have no physical 6300.

## Intel 6300 command queue and INIT calibration

On Gentoo the 6300 driver identified hardware queue 4 as HCMD. The
[lab harness](../../scripts/verify_iwl6300.rs) ran the production Rust
scheduler setup after observing a new ALIVE signal. With the command
FIFO and PCI bus mastering disabled the card reported scheduler SRAM
at 0x809780. The queue 4 context at 0x809da0 read back as zero and
0x00400040. During the empty-queue check the status register changed
from 0x90 to 0x9f and back to 0x90. The driver restored reset. Gentoo
regained wlo1 with both RF blocks clear, zero hardware or software
interrupt errors and the original wired route.

The host suite passed 563 tests with 15 ignored, including 13 focused
6300 tests. Synthetic completions exercised the 36-bit descriptor,
96-byte request, inactive and active scheduler states, the two ALIVE
requirements, unexpected pre-existing replies, a wrong command sequence,
early or late command acknowledgements, invalid groups and length fields,
missing results or completion, RF block before submission and a stuck
command DMA stop. Failure paths check that PCI mastering is disabled.
The image builder rejected the calibration option without a matching
firmware argument and rejected simultaneous receive-only and calibration
options.

No physical calibration request was issued from Linux. This hardware
test does not establish that DMA works, that the card will accept the
calibration mask, or that its result grouping matches the parser. The
driver records received groups and requires a completion event. Runtime
firmware loading and applying these records remain separate work.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Calibrate.iso`

```text
25ad64d3f38845484500083627e18fffd8935940570f7a44b50846b8043411b5
```

KVM passed ten boot cases across SeaBIOS and OVMF using
`scripts/verify_deadboot.py --iwl6300-calibrate`. Both default entries
reported the new boot option. All cases checked the firmware package
integrity. The two additional `--network` runs passed DHCP, console
diagnostics and wired carrier recovery. Neither guest contained a 6300.

## Intel 6300 runtime firmware and calibration replay

The Gentoo live session on the EliteBook ran `scripts/verify_iwl6300.rs`
against the 8086:4238 adapter with PCI bus mastering disabled. The NVM
matched the reference and reported 13 and 24 channels. Each image ran
separately after verified SRAM upload. Both raised a fresh ALIVE interrupt
and passed the empty command queue check. INIT reported scheduler base
0x809780 and runtime reported 0x808f80. The driver reads it again after
each reset. Both stops left reset at 0x101 and interrupt status at zero.
After rebinding iwlwifi, both RF blocks were clear, the interrupt counters
showed zero hardware and software errors, and Ethernet retained the default
route.

The Windows x86-64 workspace library suite passed 564 tests with 15
ignored, including 14 passing Intel 6300 tests. Synthetic DMA exercised
stage-specific ALIVE messages, a fresh runtime receive ring, command
order and payload preservation, a damaged final record, stale and
mismatched replies, nonzero status, timeouts and shutdown. The replay
test accepts a matching header alone or a matching reply with a zero
status word. The physical response format and the effect on calibration
remain unverified. No physical DMA calibration or replay was attempted
under Gentoo. The test stops before scanning or association.

The image builder rejected runtime mode without matching firmware and
rejected simultaneous runtime and calibration modes. The private image
contains the original firmware and its license.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Runtime.iso`

```text
1f5a96e81e61aed15fcc0737d52e52bc9dc50b6fe09f2c6bfa9b546e7fe7fbea
```

KVM passed ten boot cases across SeaBIOS and OVMF with
`scripts/verify_deadboot.py --iwl6300-runtime`. Both default entries
reported `verbose-boot iwl6300-runtime`. Two additional `--network`
cases passed dual DHCP leases, IPCONFIG, NETDIAG and wired link recovery.
Neither virtual machine exposed the physical Intel adapter.

## Network notification area and Intel 6300 channel inventory

The 64-bit Windows host library suite passed 565 tests with 15 ignored.
All 15 focused Intel tests passed. The channel test checks overlapping
channel numbers on different bands, gaps between the five 20 MHz tables,
invalid entries, passive-only flags and radar flags. Two additional
isolated checks of the Explorer status model covered an unknown network
controller, a second wired address, radio selection, the hardware switch,
absent firmware, replay failure and a runtime acknowledgement with no
wireless connection.

On the EliteBook the driver remained bound to Gentoo throughout. Running
`scripts/verify_iwl6300.rs` with the iwlwifi debugfs `iwldvm/data/nvm`
path and `--channels` produced rows of band, channel number, passive-only
flag and radar flag. All 37 rows agreed with `iwldvm/data/channels` in
order. There were 13 entries in the 2.4 GHz band and 24 in the 5 GHz
band. Of these, 26 were passive-only and 15 had radar restrictions. The
read-only check did not start a scan or change the device state.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Network.iso`

```text
4e9d79dd494d1a9c3da7e7e6c166ffc834f49bfcb181d1e085a0bbe553b95342
```

A separate SeaBIOS run captured the 1024x768 desktop with both wired
addresses assigned, one and then both links down, and the first lease
restored while the panel was open. The icon switched to a red cross
when the last lease disappeared and returned to the wired glyph on
recovery. Win+R closed the panel and opened Run. No guest had a physical
radio. The wireless hardware row still needs inspection on the EliteBook,
as does DMA calibration replay. Network scanning and association remain
unavailable.

KVM passed ten boot cases across SeaBIOS and OVMF. Both additional
`--network` cases compared the rendered popup after Win+B, Enter, F5,
Escape, tray and footer clicks and outside dismissal. The same guests
passed both DHCP leases, IPCONFIG, NETDIAG and link recovery.

## Passive Intel 6300 boot scan and SSID reporting

The Windows x86-64 workspace library suite passed 570 tests with 15
ignored, including 20 Intel 6300 tests. Synthetic device tests checked
separate bands and passive channel fields, empty probe and transmit
fields, a matching command response and ordered channel completion,
abort, replay failure, second-band timeout and failed shutdown. The
receive test wrapped the 32-entry ring three times and rejected impossible
closed indices and bad lengths. Frame tests exercised PHY pairing, CRC
and overflow, malformed and hidden names, deduplication and truncation.
A separate rustc test verified escaping arbitrary SSID bytes in a single
line. The image tool rejected missing firmware and simultaneous runtime
and scan options.

A temporary read-only harness on the Gentoo EliteBook passed cached
NL80211_BSS_BEACON_IES from NL80211_CMD_GET_SCAN to the same Rust IE
parser. For 40 records with a well-sized leading SSID element, the parser
matched the expected bytes or hidden result on all 40, including three
hidden records. Only totals were reported. No scan was initiated by
the harness. The iwlwifi driver stayed bound and Ethernet remained the
default route. This exercises the beacon element parser only.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Scan.iso`

```text
235de6713e5ba0c1cc61b71d1a94fa736029ef9fa66bcab3f82ddf7f656c45bf
```

Ten KVM boot cases passed under SeaBIOS and OVMF, with the default
optical entries reporting `verbose-boot iwl6300-scan`. Two further
network cases passed mouse and keyboard interaction, dual DHCP leases,
IPCONFIG, NETDIAG and wired link recovery. A separate disposable
SeaBIOS image supplied six synthetic names to a test copy of Explorer
after checking the empty V3 inventory. Win+B showed the startup list,
Enter switched to connection details and Escape closed it. The fixture
is absent from the test ISO above.

No guest exposed an Intel radio. The physical INIT DMA path, calibration
replay, passive command acceptance, receive recycling and DVM notification
sequence remain unverified. The driver requires status 1 plus the full set
of channel reports for completion. The DVM header specifies abort 2 and
does not explicitly define every completion value. The related scan API
lists 1 as success. Treat this as a conservative test criterion until
confirmed on this firmware. No association or wireless IP path is present.

## Intel 6300 calibration timeout on the EliteBook

The user reported RF allowed, NVM 043A, calibration version 6 and
13 / 24 channels on the physical 8086:4238 revision 3E. The previous
driver reached INIT ALIVE and accepted the calibration configuration
reply (0x65) but timed out waiting for completion. That status alone
cannot establish whether any individual results arrived.

The synthetic command order check initially saw 0x65 where it expected
0x5a. Following the OpenBSD iwn setup sequence referenced in the
interface notices, both stages now disable WiMAX coexistence (0x5a) and
send the NVM crystal settings (0xb0, operation 15) before configuration
or replay. The INIT mask remains 0x5f and the completion request remains
1. The Windows x86-64 workspace library suite passed 571 tests with 15
ignored, including 21 Intel 6300 tests. Device tests exercise setup
timeouts, stale replies, medium ownership notifications, empty and
partial results, receive capacity, teardown, replay and passive scan.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Trim.iso`

```text
e370a39867baac2c0249e1fc1dab0ad3d971a47231de903f9528a61cfe707e0f
```

Ten KVM boot cases and two wired network cases passed under SeaBIOS
and OVMF. Both default optical entries selected iwl6300-scan. A separate
SeaBIOS fixture checked the four inventory sizes, buffer boundaries and
invalid lengths against the empty guest inventory. Win+B showed the
simulated no-results status, Escape closed the panel and NETDIAG /WLAN
showed INIT RX 01 5A B0 65 and the queue index 2 reply. The test image
above contains the production Explorer and CMD binaries, firmware and
license. No VM exercised the physical radio. The cause of the original
timeout, calibration completion and scanning still need hardware
verification.

## Preserving Intel 6300 startup evidence

The user reported only the staged byte count (454608) and inactive
wireless networking on the EliteBook. That report establishes a matching
boot module. It cannot distinguish an early rejection from a failed
stop after receiving replies. Previously the driver published the board
only on success and the query copied traces only from live controllers.

Two synthetic cases initially failed with Busy and Layout. With bounded
read-only polling a transient owner can release the controller. A held
semaphore still fails without being cleared. A valid board with a short
trim area now retains its inventory without supplying guessed trim values
to calibration. Neither condition has been confirmed on this laptop.
The x64 MSVC workspace library run passed 574 tests with 15 ignored.

A separate SeaBIOS fixture checked all four inventory lengths, bad
lengths and output bounds against the empty guest inventory. The test
clients then supplied synthetic reports. Win+B showed the busy controller,
Escape closed the panel and NETDIAG /WLAN showed the failure below the
staged byte count. A second slot showed an unconfirmed shutdown alongside
the NVM, INIT RX and matching command reply. These checks cover display
of the reports. QEMU did not exercise a physical Intel radio.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Probe.iso`

```text
b63435441dbb12a78b2d443cdf63abc11e0a642bceaf4911f498791aec27b28b
```

The production ISO matched the local kernel, Explorer, CMD, firmware
and license bytes. All ten standard boot cases and both wired network
cases passed. Two additional KVM boots left the default menu selection
on emulated USB storage under SeaBIOS and OVMF. Both verified firmware
integrity, passed `verbose-boot iwl6300-scan` to the kernel and reached
the desktop. These runs did not include Ventoy or a physical 6300.

## Intel 6300 RF switch and deferred startup

The EliteBook report showed the RF-blocked boot result and the panel's
historical switch message. That message alone does not establish the
current switch reading or which firmware stage observed the block.

The x64 MSVC workspace library run passed 575 tests with 15 ignored.
The RF model exercised late release, bounce, the polling boundary,
persistent block and device removal without writes. A temporary host
harness used the production controller, shadow decoder, pinned firmware
digest and isolated transfer with simulated register and PCI access.
Five cases covered automatic and explicit release, another block after
launch, a cleanly interrupted first attempt and forced DMA allocation
failure. Blocked requests preserved eligibility, repeated calls after a
manual attempt returned 1168 and shutdown restored the PCI command.
No physical MMIO or DMA was used.

Two separate SeaBIOS fixture runs showed a synthetic allowed radio with
a deferred test. F5 and a mouse click on Refresh each invoked the real
resume service for a missing controller (1168). The fixture displayed
a simulated interruption after each action. Escape dismissed the panel.
CMD checked invalid slots (87) and the missing device, showed the retry
hint and printed the actual missing-device error for /WLAN /RETRY.

SHA-256 of `DeadOS-0.1.471-Intel-6300-RF.iso`

```text
5b3ad7179b6f4648f4e2a7c523c80f513971ed28a9443d885077fae0a5902589
```

The production ISO matched the local kernel, CMD, Explorer, firmware
and license files. Ten standard KVM cases, two USB default-entry boots
and two wired network runs passed across SeaBIOS and OVMF. Neither
Ventoy nor the physical RF switch, calibration or scan was exercised.

## Intel 6300 runtime shutdown and scan reporting

The EliteBook report showed one completed INIT calibration record,
runtime RX 01 5A 62 B0 B0 and a four-byte B0 response at queue index 2
with flags zero. That matches the replay acknowledgement. The old
startup trace excluded scan traffic and teardown could mask an earlier
failure. The report could not establish whether scanning started or
which shutdown check failed.

The simulated controller initially rejected a temperature notification
queued between commands with CalibrationReply. After allowing unsolicited
62 at those boundaries, the simulated active-until-halted case failed
with Quiesce. The runtime command queue now requests processor halt
before disabling scheduling, following the iwn_hw_stop ordering cited
in DESIGN-REFERENCES.txt. The model passed both cases, including one
retained record with a four-byte replay acknowledgement and a scan at
index 3. Simulated scan abort and command DMA timeout retained both
failures. Halt, bus master drain and final reset failures stayed distinct
and still attempted PCI DMA revocation. These are models, not evidence
of the cause on the physical controller.

A separate SeaBIOS fixture checked all five inventory sizes, adjacent
invalid lengths and buffer sentinels. With synthetic reports, Win+B
showed a receive DMA failure, Enter and F5 preserved that diagnosis
in the details view and Escape dismissed the popup. NETDIAG /WLAN
showed the preceding simulated scan failure, control status and failed
stop step. No fixture binaries were included in the hardware ISO.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Stop.iso`

```text
503c521430667a726eaea4cfd62f622650e4693a2169b6668e7d780c33a5e75d
```

The Windows x64 workspace library suite passed 577 tests with 15 ignored.
All 26 standalone Intel device tests passed. The separate host controller
harness passed five RF and lifetime cases. The ISO matched the local
kernel, CMD, Explorer, firmware, license and interface notice. Ten
standard boots, two default USB boots and both wired network cases passed
on KVM across SeaBIOS and OVMF. Physical radio shutdown and passive
discovery still require a hardware run.

## Intel 6300 receiver setup and firmware error reporting

The EliteBook reported RF allowed, NVM 043A, one INIT calibration
record, runtime replies 01 5A 62 B0 B0 and a four-byte B0 reply at
index 2. The 2.4 GHz scan at index 3 was posted, with zero of 13 channel
reports. In interrupt status 82000001, bit 25 indicates a firmware
software error. Bits 31 and 0 are receive and ALIVE indications.
The status alone does not identify which command caused the error.

The simulated firmware first saw scan command 80 where the antenna
command 98 was expected. After the change, only the discovery boot
option requires antenna selection, unassociated RXON and a power limit
after replay. With one record the first scan now uses index 6.
See the Intel DVM interface declarations and OpenBSD iwn_config and
iwn5000_set_txpower references in DESIGN-REFERENCES.txt. The model
checks command order, receiver fields and a silent, rejected or stale
response. It also checks the no-channel, radar-only and invalid address
paths and a passive 5 GHz home channel.

An injected 82000001 after scan submission retained the error ID, line
and last host command before reset. Only validated ALIVE supplies the
device table address. Tests rejected unaligned or out-of-range addresses
and empty or unreadable records. These checks do not establish that the
physical firmware will populate its table on this failure.

The Windows x64 workspace library suite passed 579 tests with 15 ignored.
The standalone Intel device suite passed 28 tests and the separate RF
and lifetime harness passed five cases. A SeaBIOS fixture verified all
six query sizes, output buffer sentinels and invalid lengths. Its
synthetic firmware error appeared in the taskbar panel and in NETDIAG
with the supplied error ID, line and last command. The network panel
opened with Win+B and supported Enter, F5 and Escape.

A UEFI boot check initially matched a partial serial write ending in
`iwl6300-`. The matcher accepted a truncated sample before the change.
It now waits for the line ending and passed complete and incomplete
sample checks including an empty command. The test image was unchanged.

SHA-256 of `DeadOS-0.1.471-Intel-6300-RXON.iso`

```text
20f2a3f2a38d492fb0598c2b51f5badc655cf0367c1eb6fcf7bf561b144de9d0
```

The image matched the local kernel, CMD, Explorer, firmware, license
and interface notice. The injected fixture binaries were absent.
Both default USB boots and both wired network cases passed on KVM
with SeaBIOS and OVMF, including two DHCP leases and link recovery.
The complete ten-case boot suite passed on rerun. A second SeaBIOS
fixture simulated an unanswered RXON. NETDIAG showed command 10 at
index 4 with no matching reply and no scan. The network details view
retained the receiver failure after refresh. Physical Intel 6300
receiver setup and passive discovery remain unverified.

## Intel 6300 assertion at power configuration

The EliteBook acknowledged 98 and 10 after a single calibration record.
It did not acknowledge 95 at queue 4 index 5. The interrupt was 82000001
and the firmware reported ID 5 (SYSASSERT), line 1181 and last command
04050095. No scan was posted. The error table identifies the command
and assertion site but does not explain the failing condition.

The prior request set a zero global limit. The command test initially
saw 00 40 7F 00 where a board with a 20 dBm channel limit should get
20 40 7F 00 using the OpenBSD reference ceiling. The updated driver
keeps the signed 20 MHz channel limit and caps the global field at
16 dBm. The test passed with the revised request. Lower limits, invalid
home candidates and both band encodings were checked separately.
The simulated one-record failure reproduced the reported error metadata,
stopped before scan and revoked bus mastering. The runtime snapshot
now retains the validated INIT operation mask to help identify the
replayed calibration if the assertion persists. No transmit frame,
association or alternative command on failure was added.

Windows x64 workspace library tests passed 580 with 15 ignored. All
29 standalone Intel tests and five controller lifetime cases passed.
The hardware image matched the release kernel, CMD, Explorer, Intel
firmware, license and interface notice.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Power.iso`

```text
5e986bfd4aaa3e75a4e30adfa8ceb48c7454011f55c5f341b1d8d0d6abf2a956
```

Four focused KVM boots passed with the default iwl6300-scan entry
on optical and USB media under SeaBIOS and OVMF. Neither firmware
staging in these guests nor the simulated command replies demonstrate
physical acceptance of 95 or successful network discovery.

## Intel 6300 passive receiver eligibility

The Power ISO stopped after the four-byte B0 reply at index 2, with
runtime IDs 01 5A 62 B0 B0 and INIT operation mask 00000200.
Bit 9 identifies the LO calibration result. The trace showed no
antenna command. The same status covered both local selection failure
and a queued message before submission, so the exact cause on the
physical machine is unresolved.

In the simulator, changing the legacy channel maximum to zero produced
ReceiverSetup before the first antenna command. After the change both
bands completed with that input. Antenna selection, RXON and the power
command still require matching replies. A separate case with a stale
98 before submission stopped at three commands and reported the queued
message ID. This is distinct from a timeout on a posted command.

Enhanced table tests checked signed values, three-chain selection,
channel and band matches, wildcard records, 40 MHz and AP exclusions,
invalid links, truncated records and overlap with the calibration
area. The table cannot enable channels. Only the passive diagnostic
uses the global 16 dBm ceiling when neither table supplies a positive
limit. There is no authorization here for active probing or data TX.

The Windows x64 workspace library suite passed 582 with 15 ignored.
All 31 standalone Intel tests and five RF and lifetime cases passed.

Four default-entry KVM boots passed on optical and USB media under
SeaBIOS and OVMF. Two separate SeaBIOS fixtures exercised the local
configuration failure and pending-message status. The panel opened
with Win+B, Enter showed details, F5 refreshed and Escape dismissed
it. NETDIAG displayed both diagnoses and the pending case showed ID
98. Both fixtures checked all six inventory buffer sizes and invalid
length handling. The hardware ISO contained the release kernel, CMD,
Explorer, firmware, license and interface notice and neither fixture.
The actual card's power records, acceptance of 95 and passive discovery
still require the EliteBook.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Enhanced.iso`

```text
d3dea848d1d909c747d968504de90dbf7b6396f08b8ee1c2fbbbc2fbc5d24f79
```

## Intel 6300 single-frame receive mode

On the Enhanced image the EliteBook returned 98 and 10 after a single
LO calibration record (mask 00000200). The same firmware assertion
recurred at line 1181 with command 04050095 and interrupt 82000001.
The updated handling of power limits did not resolve this failure.
The status identifies the last command but does not establish whether
the assertion originated in power configuration or a previous step.

The receiver consumed one packet per closed descriptor but had left
single-frame mode clear. The Intel FH header defines the single-frame
mask at bit 15, despite the adjacent general register summary marking
bits 15 and 14 reserved. The Intel 6000 path in OpenBSD iwn_hw_init
uses this bit. Both receive stages now request it and check readback
before advancing the tail. The calibration request, replay payloads
and command 95 are unchanged.

A model of three results arriving in one burst exposed only the first
record through the old single-prefix reader. The test got mask 00000200
instead of 00010A00. With single-frame mode it retained all three
synthetic results and replayed each payload before receiver setup and
two passive band requests. A second test initially launched firmware
when the device ignored the mode bit. Now it leaves the tail at zero,
never enables PCI bus mastering and resets the device. The model tests
the effect of packing. It does not show that the physical firmware
packed the messages or that this specific set of results is required.

Windows x64 workspace library tests passed 583 with 15 ignored.
All 32 standalone Intel tests and five RF and lifetime cases passed.
The release ISO matched the local kernel, CMD, Explorer, Intel
firmware, license and interface notice. The default scan entry passed
four KVM boot tests with SeaBIOS and OVMF on USB and optical media.
These guests did not have a 6300.

SHA-256 of `DeadOS-0.1.471-Intel-6300-SingleFrame.iso`

```text
cab1d4dde91a238744d9480d8a18bf2b2d8d121fa24d13888371e01dae67c79c
```

## Intel 6300 local diagnostic boot

On the EliteBook the single-frame build still reported runtime messages
01 5A 62 B0 B0 98 10, operation mask 00000200, command 95 index 5,
interrupt flags 82000001 and firmware error 5 at line 1181 with command
04050095. That trace leaves the reason for the assertion unresolved.

The [local tests](../HARDWARE.md#intel-6300-local-tests) separate
receiver configuration from replay and discovery. Each trial starts
with a new INIT. The first four profiles test cumulative changes to
startup. A difference between profiles is a lead for a repeat test.

Windows x64 workspace library tests passed 585 with 15 ignored. The
standalone device harness passed 34 tests including the four setup
profiles, register restoration, masked interrupt requirement and
rejected power settings. The existing five RF and lifetime cases passed.
A temporary host harness also exercised the production controller with
mock PCI, MMIO and DMA. In each of two runs it started with RF blocked,
then ran four rounds of six INIT timeouts with an ALIVE interrupt and
no DMA reply. Each run used three allocations throughout. Explicit resets
retained rows and beginning a new batch cleared them. A stuck RX idle
check in one run and a failed processor reset in the other both returned
a shutdown error with PCI bus mastering disabled.

The image builder rejected the lab flag without matching firmware and
in combination with the scan flag. KVM booted the release image from
virtual CD and USB under both SeaBIOS and OVMF with the lab option.
A BIOS desktop guest with two wired DHCP leases and no wireless device
reported the lab unavailable for batch, individual, reset and report
commands. A separate disposable UI fixture supplied synthetic results
to check the six-row display, panel details and refresh, individual
test, reset, report and invalid test number. It also checked the real
service for unavailable hardware and rejected argument combinations.
The release ISO contains the local release kernel, CMD, Explorer, Intel
firmware, license and interface notice. The fixture binaries were
absent. No guest exercised the physical radio. Repeated reset, firmware
behavior and passive discovery on the 8460p remain unverified.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Lab.iso`

```text
1f9385135f9c4634e95b13995342d754e70de80bd5cad9b87faf7e7fcd9714b6
```

## Intel 6300 Radio ID and passive scan transport

Two photos from the EliteBook showed profile 2 acknowledging command
95 at index 5. The first run reproduced the baseline assertion and
then stopped on INIT busy (37) in profile 3. On the next boot the
operator ran 2 and 6. Profile 2 again reached ACK 95. Discovery used
that profile and posted the 2.4 GHz scan at index 6. No acknowledgement,
start or channel reports appeared before timeout. Mask 0C identified
unconfirmed queue and scheduler disable. Both boots reported one
calibration record and operation mask 00000200 for profile 2.

Standard DMA startup and standalone discovery now use the factory
identity fields. The scan queue changes test two hypotheses together,
L1-Active and scheduler chain extension. The photographs alone cannot
identify the reason for the missing reply. The new lab samples queue
and receive progress around the scan and stop readbacks afterward.

A delayed readback model previously returned Quiesce despite completing
both bands. Bounded polling now succeeds in that case. Permanent mismatch
and lost MAC access still fail closed. A second regression test exposed
a skipped PCI state restoration after rejected scheduler restoration.
Both are now checked independently on a clean stop. The index 6 timeout
model advances the scheduler pointer from 6 to 7, holds the RX closed
index at 8 and still reports timeout. Those counter values are synthetic.

Windows x64 workspace library tests passed 586 with 15 ignored. All 35
standalone device tests and five RF and lifetime cases passed. Two mock
controller runs each exercised 24 starts using three allocations,
beginning with standalone profile 2 discovery and ending in an injected
stop or reset fault. The release ISO booted on KVM with SeaBIOS and
OVMF from virtual CD and USB. It matched the release kernel, Explorer,
CMD, Intel firmware, license and interface notice. The two synthetic
UI executables were absent.

A separate standard scan controller mock checked that the factory radio
fields were present when INIT launched and that the simulated missing
ALIVE message unwound without bus mastering. The release desktop guest
with no wireless hardware reported the unavailable lab and rejected test
7. Separate fixture guests exercised the network panel details and
refresh, 440 and 480 byte report requests and invalid sizes, the locked
scan timeout table, and the 2, 6, 5, 1, 3, 4 batch order with a synthetic
successful scan. The physical scan and shutdown changes still require
an EliteBook run.

SHA-256 of `DeadOS-0.1.471-Intel-6300-ScanQ4.iso`

```text
828116b422f1419104cb407def4f4bfe755d526bd13c3a3ef35a8496a6b1d836
```

## Intel 6300 HBUS access during discovery

The EliteBook ScanQ4 photo shows a posted 2.4 GHz scan at index 6,
no acknowledgement, 0 of 13 results and RX closed index 8 throughout.
The Q4 read pointer was 6 before posting. The subsequent Q4, TX status,
TX error and scheduler reads all returned A5A5A5A1, the Intel HBUS
timeout value. GP still showed clock ready and MAC access requested.
Those failed reads cannot establish whether the scheduler consumed
the scan. Mask 0C understated the uncertainty about DMA shutdown.

The injected timeout initially passed the TX idle check because bit 23
was set. It also has RX idle bit 24 set. Both checks now reject the
value. The selected firmware contains no instances of that byte pattern.
The test transport covers immediate and delayed bus failures, retry of
a transient read without reposting, timeout across processor hold,
access restored after hold with a failed scan, clock loss and independent
PCI bus master revocation. A separate test checks rollback of the
L0s and FH fields while preserving changes to unrelated bits. The two
adapter workarounds are experimental. A hardware run is still needed
to determine whether either helps.

Windows x64 workspace library tests passed 590 with 15 ignored. The
standalone device harness passed 39 tests. Five RF and lifetime cases,
two 24-start controller sequences with injected shutdown failures, and
the standard scan INIT timeout mock passed. KVM booted the release ISO
with SeaBIOS and OVMF from CD and USB. A desktop guest without the 6300
reported the lab unavailable. Separate fixture guests checked panel
details and refresh, the 440, 480 and 512 byte report sizes and rejection
of invalid lengths, the locked HBUS diagnostic table and the successful
scan layout in batch mode. These samples were synthetic. The release ISO
matched the local kernel, CMD, Explorer, firmware, license and interface
notice and excluded the fixture executables.

SHA-256 of `DeadOS-0.1.471-Intel-6300-HBUS.iso`

```text
f131c4f95049219f08b0966aa5705ddc1bb1fd8e20193ace31a45a38f8a5db21
```

## Intel 6300 scan DMA and pre-shutdown evidence

On the EliteBook the HBUS build acknowledged 95 at index 5. The
2.4 GHz scan at index 6 received no reply or channel reports. RX
stayed at 8. Interrupt A0000001 included the hardware DMA error bit.
Q4, TX error and scheduler reads returned A5A5A5A2. The old diagnostic
incorrectly counted the sample at 4563 us as readable. This timing
cannot establish how long the queue remained accessible.

Before the change an injected A5A5A5A2 satisfied the idle mask and
the simulated scan descriptor had one transfer buffer. Both checks
failed their new expectations. The driver now rejects both observed
patterns. Neither occurs in the selected firmware. Scan descriptors
split at byte 20 on one pinned page. A 780-byte single-channel request
precedes the remaining channels. This tests a different transfer layout
and size together. A physical pass would not isolate their effects.

The Windows x64 workspace library suite passed 593 tests with 15 ignored.
The standalone harness passed 42 tests including the final three-request
sequence, second-request failure, unavailable error registers and a DMA
interrupt observed before processor halt. The controller checks covered
five RF and shutdown cases, two 24-start lab runs with injected faults
and the standard scan INIT timeout. Focused formatting and whitespace
checks passed. An unrelated blank line in user/msvcrt/src/args.rs
prevented a clean tree-wide whitespace check.

Concurrent CRT development caused the normal build to fail its msvcrt.dll
export check. The isolated test bundle used the previous HBUS ISO's
msvcrt.dll, verified against the saved build receipt (SHA-256
71a20e79a4d2613ecc5d4219fabaaed44365b3fae4c3ecddb5bed146d257e999).
The unmodified PE verifier accepted all 67 staged images. The kernel
and DeadBoot were built separately. Verified the new kernel, CMD, Explorer,
both runtime providers, CRT, EFI frontend, firmware and license files
in the test ISO. Both synthetic UI binaries were excluded.

KVM booted the test ISO from CD and USB under SeaBIOS and OVMF.
The desktop without a 6300 reported the unavailable lab and rejected
test 7. Separate fixture guests exercised the four report lengths and
invalid sizes, the locked DMA error display and the successful batch
layout. Hardware scan and shutdown remain unverified on this build.

SHA-256 of `DeadOS-0.1.471-Intel-6300-DMA.iso`

```text
bb1e9761808c2634eccbae2b61bb2d2169c8061789afe17fd02d722cfeafb0fb
```

## Intel 6300 scan wait without Q4 polling

The EliteBook DMA build posted the two-buffer 780-byte request at
index 6. RX stayed at 8. The last usable sample at 23 us showed Q4 at
6. The first failed observation was the pointer read at 179 us with
interrupt 80000001. Stop mask 1E and prior status 58 left the command
and receive engines unconfirmed. This does not identify a cause.

A mock withheld the command reply for 50 status checks and rejected
diagnostic flow-handler and indirect reads during that interval. Before
the change it trapped a TX status read at 1EB0. It now completes and
observes just one final sample per request. Other cases inject a delayed
DMA interrupt, RF loss, inaccessible final Q4 and rejected GIO, L1 or
scheduler settings. The scan now waits on CSR status and the coherent
receive ring. It also changes the local link setup order and scheduler
retry accounting. A hardware result tests these changes together.

Windows x64 workspace library tests passed 594 with 15 ignored. The
standalone device harness passed 43 cases. The controller checks passed
five RF and shutdown cases, two 24-start lab sequences with faults and
the standard runtime configuration check at INIT. Focused formatting and
whitespace checks passed.

The isolated build replaced the kernel and CMD in the prior verified
DMA staging tree, retaining its runtime DLLs including the earlier CRT
while independent CRT work continued. The PE verifier accepted 67 images.
Checked the installed kernel and CMD against the new release binaries,
the runtime providers and firmware against the previous image, and the
presence of the firmware license and interface notes. The diagnostic
image excludes the simulated UI programs.

KVM booted the ISO from virtual CD and USB under SeaBIOS and OVMF.
The desktop without a 6300 rejected test 7 and reported the lab
unavailable. Separate fixture guests exercised the DMA error, final Q4
timeout, saved report and successful batch layouts. The physical
Intel 6300 scan and shutdown still need testing.

SHA-256 of `DeadOS-0.1.471-Intel-6300-Quiet.iso`

```text
7f13d75ccc5811ecc7280e795807d84ad3d0036f670ad63b482c160e998250cb
```

## Direct tuning on the private development image

The EliteBook photo of the quiet wait shows the power reply at index 5,
Q4 at 6 before the 780-byte request, RX at 8 before and after the wait,
and an unavailable Q4 at 1235294 us. Interrupt 80000001 and stop mask
1E do not establish the cause. The initial DevLink image on this same
laptop reported firmware size zero, RF allowed and 13/24 channels.
The physical guest built and unloaded the receiver DLL and passed its
synthetic beacon test over the paired session. It could not run the lab.

The new /LISTEN actions exercise RXON and the power command separately
on each channel. They avoid the long scan descriptor and the scan-specific
link settings. A successful test would not isolate which difference mattered.
The hardware interface reference is Intel's DVM commands.h, including
REPLY_RXON, iwl_rx_phy_res and iwl_rx_mpdu_res_start. See DESIGN-REFERENCES.txt
and licenses/iwl6300/INTERFACES.txt.

The Windows x64 workspace library suite passed 600 tests with 15 ignored.
The standalone device harness passed 43 tests. Cases include a 13-channel
pass over a wrapping clock and ring, a two-channel 5 GHz pass, excluded
channels, stale power ACK, mismatched PHY, telemetry between notifications,
a valid beacon and silence. Two mock controller runs each exercised 32
starts, including both new actions, and a final injected stop failure.
The release build passed. The private image matched the built kernel,
CMD, runtime, dc.exe and the Intel firmware envelope and payload.

QEMU booted the exact image using BIOS, a Sandy Bridge CPU model and
a disposable whole-disk SATA FAT32 volume of 250069680 sectors. The
kernel logged WLAN firmware integrity=true, writable D: and seed rotation.
All three new jobs and the saved report returned the expected unavailable
lab failure without a 6300. Binary transfers, Ethernet diagnostics, session
shutdown, seed readback and a read-only FAT check passed. A VM cannot
establish reception on the Intel card.

SHA-256 of `DeadOS-0.1.471-DevLink-WLAN.iso`

```text
1dba0e8b29eca2563c0deda06b50e8e158c67bee7f17e7c804893f56870e0f28
```

### EliteBook hardware result

The same image booted on the 8460p with Intel 8086:4238 revision 3E,
NVM 043A and radio 771C. The kernel reported firmware integrity and
initialized the lab with RF allowed. The SATA work volume retained
the deployed source snapshot across the change of image. The paired
Windows host received the following results over wired Ethernet on
one boot. No network names or packet payloads are included here.

| Pass | GHz | Completed intervals | Matched PHY/MPDU pairs | Names returned | Job seconds |
| --- | --- | --- | --- | --- | --- |
| 1 | 2.4 | 13/13 | 75 | 12 | 3.370 |
| 2 | 5 | 9/9 | 3 | 3 | 2.548 |
| 3 | 2.4 | 13/13 | 70 | 12 | 3.374 |
| 4 | 5 | 9/9 | 4 | 3 | 2.527 |
| 5 | 2.4 | 13/13 | 77 | 12 | 3.386 |
| 6 | 5 | 9/9 | 3 | 2 | 2.515 |
| 7 | 2.4 | 13/13 | 77 | 12 | 3.465 |

Each 2.4 GHz inventory reached the 12-name limit. Each test reported
one calibration record, mask 00000200, a final 95 reply at index 29 or
21 and a clean stop. The last two passes used the Windows wlan-scan
command and saved both inventories. A wired diagnostic after pass 5
reported DHCP bound and gateway reachable. This confirms repeatable
passive discovery on this board with direct tuning. The cause of the
firmware SCAN stall remains unresolved. There was no association,
wireless data transmission or wireless address acquisition.

### Reloadable discovery on the same EliteBook boot

Transferred the updated agent to the SSD over the existing DevLink
connection. Its 60416 bytes matched the Windows binary after readback.
The agent switched once with the kernel and boot image unchanged.
On the same boot, the laptop built and tested two DLLs from different
source snapshots. The same SSD agent remained connected between builds.

| Operation | Initial policy | Replacement policy |
| --- | --- | --- |
| Native compile and link | 9.047 s | 8.419 s |
| Synthetic receiver test | 0.994 s | 1.003 s |
| Worker scan | 6.673 s | 6.440 s |
| 5 GHz channels, pairs, names | 9, 3, 3 | 9, 3, 3 |
| 2.4 GHz channels, pairs, names | 13, 66, 12 | 13, 75, 12 |
| Distinct names returned | 15 | 15 |

Both inventories flagged omitted names. The initial result was in discovery
order. The replacement result was in ascending byte order. Neither sample
contained an identical name on both bands. The synthetic policy cases cover
duplicate names with different trailing bytes, malformed lengths, invalid
version and size, a failed second band and stale batch data. The ordering
assertion failed before the change and passed afterward. Run the tests with
`rustc --edition 2024 --test scripts/verify_wlan_driver.rs -o target/policy-tests.exe`
and then run the test executable.

The original scan receipt failed verification after the policy changed.
Sync sent only rust_discovery.rs. The host refused to run the old DLL
after sync. After deployment, the new scan receipt matched all five
source files. Kernel log entries confirmed DLL unload and process mapping
retirement for both tests and both scans. No SSID bytes were included
in the kernel messages from the worker. Session output remains private.

A separate QEMU BIOS run with a disposable AHCI volume verified the
missing-radio return (50), refusal to scan before a successful receiver
test, native builds, local controller operations and clean session exit.
The seed advanced and the read-only FAT check passed. The DLL controls
band selection and result handling. The kernel still owns the per-channel
operations and exposes no frame transmission or association in this build.

## Exact network lookup, 2026-12-16

The paired EliteBook stayed on the previous kernel and discovery worker.
The first Windows find request returned inconclusive after name truncation.
The second returned an exact 2.4 GHz match. The worker receipt verified
against all five sources. This confirms reception and the host fallback
only. No credentials were supplied to the tools. Ethernet remained up.

The release kernel and providers built. All 602 workspace library tests
passed on x86_64-pc-windows-msvc, including the overflow and RSN decoder
cases. The standalone driver harness passed 45 tests. The two simulated
controllers each completed 32 runs and a fault test. Synthetic frames
covered the thirteenth distinct name, repeated observations, a second
BSSID, inconsistent channels, invalid transmitter, mixed PSK and SAE
selectors, vendor selectors, truncation and the optional PMKID tail.

A new BIOS guest with a disposable AHCI volume exercised the command
through the local listener and updated guest agent. Malformed hex jobs
returned 87. Valid names including a 32-byte value reached NETDIAG and
reported the unavailable Intel lab. Ethernet DHCP, session exit, seed
rotation and the read-only FAT check passed. QEMU had no Intel radio.
The new lookup has not been run against the physical receiver. Channel,
security, association, authentication and wireless data remain unverified
on the target network.

## Unassociated station table, 2026-12-16

The initial synthetic 2.4 GHz run stopped after 31 submissions when
35 were expected. After the change, a matching beacon on channel 1
followed by twelve quiet channels caused a retune, power command and
two 92-byte ADD_STA bodies. The 5 GHz case returned to channel 36.
The simulated transport verified queue, index, BSSID, unassociated
RXON, exact table slots and zeroed unused fields. A failed broadcast
reply stopped the run before the AP command. A missing, stale, generic,
zero or rejected AP reply failed setup. Every case checked shutdown,
reset and disabled bus mastering. The padded status is a tested parser
case. Actual Intel response size remains unconfirmed.

The focused suite passed 47 tests, including 64 combinations of profile
restrictions. Both simulated controllers completed 32 runs and a fault
case. The release build and 604 Windows-hosted workspace library tests
passed. In a disposable BIOS guest, malformed station jobs were refused
and a 32-byte name and a controller request with spaces and punctuation
reached the unavailable-lab result. Ethernet, session exit, seed rotation
and read-only FAT verification passed.

The older physical listener reported the unsupported operation without
falling back to discovery. No station commands reached the EliteBook.
This pass does not verify physical station setup or association.

## Legacy retry tables and empty management queue, 2026-12-16

The 50 focused driver tests included synthetic link setup on channels
1 and 36. The test beacons advertised their basic rates in the extended
element. The simulated radio saw 37 and 15 commands respectively, with
two 88-byte retry tables. The command queue stayed on FIFO 7. The
management queue had a separate ring and no nonzero doorbell. The
simulator verified refusal of missing mandatory rates, a failed or stale
table reply, missing or overlapping ring storage and a failed channel
enable. It checked the DMA stop mask with channel 3 busy and channel 7
idle, and the queue stop mask when Q0 failed to deactivate. The checks
also covered disabled bus mastering, receive shutdown and processor reset.

The release build passed, as did 607 workspace library tests. The
isolated controller harness passed 32 runs and a fault test on each of
two simulated controllers with the fourth pinned allocation. The BIOS
QEMU run used a disposable FAT32 AHCI disk. The guest rejected malformed
link jobs and reported the unavailable Intel lab for valid names through
both the agent and the Windows command path. The file transfer, session
teardown, seed rotation and read-only FAT checks passed.

The physical listener on the prior boot rejected the unsupported command
and stayed connected. Hardware rate table acceptance, Q0 operation and
over-the-air management traffic remain unverified. No frames were posted.

## One Open System authentication exchange, 2026-12-16

The 54 focused tests passed. The simulated radio checked the Q0
descriptor, command and single management frame. The exchange required
both successful transmit completion and a matching AP response, in
either order. Cases included a refusal, a missing response, a different
AP, stale receive metadata, failed transmission and an RF switch change.
Ordinary discovery continued to run without posting a frame.

The release build passed. Windows x64 workspace library tests reported
611 passed and 15 ignored. The controller harness completed 32 cycles
and a shutdown fault case per simulated controller. The host command
tests and freestanding driver build passed.

On the EliteBook, the running agent built, ran and unloaded the receiver
with synthetic authentication checks. All six source files matched the
receipt. Eleven passive surveys reached the previous kernel's 12-name
limit without listing the requested hotspot. Reception was inconclusive.
This boot could not submit the management frame. No password was used.

The BIOS QEMU guest booted DeadOS-0.1.471-DevLink-WLAN-Auth.iso
(SHA-256 82b045145c74f22f742e19d55379bbb6053d0ebcf3cce56413e29df170f97bce).
It verified the firmware integrity check, malformed job rejection and
unavailable hardware results for valid WLAN jobs. File transfers,
session teardown, seed rotation and read-only fsck.fat passed on a
disposable 128 GB AHCI disk. QEMU had no Intel radio. Over-the-air
authentication remains unverified. Association, WPA2 key exchange and
wireless data transfer are outside this test.

## One association request after Open System authentication, 2026-12-16

The 56 focused tests passed. The simulator compared the second descriptor,
scratch address, timeout, SSID, rates and RSN bytes with expected values.
It completed authentication and association with separate Q0 slots and
accepted either event order. It rejected a stale pre-request reply, an
invalid AID, incompatible mandatory rates, a wrong completion and truncated
frames. The checks covered refusal at either step, missing TX or peer
events, firmware failure, RF block before the second doorbell and a
shutdown fault. Authentication failure prevented the second post. The
authentication-only job still posted at most one descriptor.

On the running EliteBook the updated receiver built, passed its synthetic
checks and unloaded. The host verified all six source files against the
receipt. The running kernel cannot transmit the client frames. This test
did not use a password or exercise over-the-air association.

The Windows x64 workspace library suite reported 613 passed and 15
ignored. Both simulated controllers completed 32 cycles and a shutdown
fault case. Host pairing, transfer and receipt checks passed.

The main checkout release build passed. BIOS QEMU booted the resulting
DeadOS-0.1.471-DevLink-WLAN-Assoc.iso
(SHA-256 9cfa5063a54cda738fea152401773084b3031796ede256bdf7593b6ebb50dca3).
The guest verified firmware integrity, rejected malformed association
jobs and reported the unavailable Intel lab for valid requests through
both the agent and CLI. File transfer, session teardown, persistent seed
rotation and read-only fsck.fat passed on a disposable 128 GB AHCI disk.
QEMU had no Intel radio. This run does not establish hardware acceptance,
WPA2 key exchange or wireless data transfer.

## Offline WPA2-Personal exchange, 2026-12-16

The 618 Windows x64 workspace library tests passed with 15 ignored.
The 56 focused radio tests and the host listener checks passed. AES
checks included the portable inverse cipher, RFC 3394 section 4.1 and
erasure of invalid output. Expected EAPOL replies and keys came from an
independent synthetic exchange. Cases included stale counters, a newer
retry, a wrong peer, changed wrapped keys, malformed padding, a mismatched
RSN element, a failed MIC and a delayed transmit receipt. Repeating the
third message did not release a second key bundle.

The same development agent passed its local check on the Windows host
and the remote diagnostic under BIOS QEMU on a simulated Sandy Bridge
CPU with AES-NI disabled. The guest rejected extra arguments, reported
unavailable Intel hardware for physical tests and passed file transfers,
session teardown, seed rotation and read-only FAT verification. A fresh
agent was staged in the test ISO with existing release binaries.

On the running EliteBook the larger combined receiver exhausted the
compiler heap. Failed compiler processes each logged 256 VM allocations,
consistent with the existing heap segment bound. Moving the management
and cryptographic checks into the precompiled agent let the reloadable
receiver compile and exercise synthetic EAPOL framing on the same boot.
The receiver passed, unloaded and matched its seven-file receipt on the
older listener. The new agent was transferred separately and its bytes
verified by readback. The agent check was not executed on this laptop.
No credentials, live WPA exchange, firmware key install or encrypted
wireless data were involved.

## First EAPOL message and software CCMP, 2026-12-16

The 56 focused radio tests passed. The simulator delivered a first
EAPOL message before and after the association TX completion, and
rejected an early message before the AP response, a bad receive status
and a wrong AP. No completion prevented success even with a valid
first message. The new action posted exactly two Q0 descriptors.
The two controller simulations passed 32 cycles and a shutdown fault
each. No physical radio exchange was attempted.

The Windows x64 workspace library rerun passed 621 tests with 15 ignored.
The first run failed the unrelated enlarged volume geometry case, which
passed on the rerun after concurrent filesystem edits. The host command
tests and release build passed. The synthetic client compared ciphertext
and decrypted Ethernet frames against independent AESCCM vectors. The
checks included a failed fourth-message transmission, stale completion,
successful retry, replayed third message, distinct group and unicast
packet numbers, integrity failure, wrong address, short buffers and MTU
boundaries. On Windows the development agent passed the combined test.
The separately built agent on the EliteBook development drive matched
its host copy by SHA-256 after transfer. It was not run on the laptop.

BIOS QEMU booted DeadOS-0.1.471-DevLink-WLAN-EAPOL.iso
(SHA-256 9ec87afdfcd8390f213ea743767017272c8b27112d7686adf8d13a0c441273dc)
with AES-NI disabled. The guest verified the firmware image and passed
the combined synthetic handshake, Intel framing and CCMP check. It
rejected malformed EAPOL jobs and reported the missing Intel adapter
for valid calls through the agent and CLI. File transfer, teardown,
seed rotation and read-only fsck.fat passed on a disposable AHCI disk.
DHCP in this run used emulated Ethernet. Live client replies, encrypted
over-the-air traffic and IP configuration over Wi-Fi remain untested.

## Associated receiver for the first EAPOL message, 2026-12-16

The original simulator stopped after 37 control commands in the
two-record, thirteen-channel fixture. The new assertion for 40 failed
before the fix. The updated test checks the 20-byte timing record, a
64-bit beacon timestamp, AID, legacy ACK masks, receiver filters, the
bounded power command and exactly two management submissions. It delivers
message one before TX completion, before a control command, during the
RXON wait and after the power reply. An intervening command reply breaks
a PHY and MPDU pair. An early message cannot override a rejected timing
command, stale RXON reply, power timeout or shutdown fault.
Missing and invalid TIMs
prevent management transmission. The association-only test still stops
after the AP response and TX completion.

All 58 focused tests passed. Each controller simulation passed 32 cycles
and a shutdown fault. Windows x64 workspace library tests passed 623 with
15 ignored. The host command tests passed. The first laptop DLL failed
to link a remainder panic helper. A nonzero interval type resolved it.
The standalone receiver also runs the timing check so its build produces
the expected compiler transcript. The final receiver compiled on the
running EliteBook and passed its synthetic checks and unload. Receipt
0128 matched seven working files at snapshot
541114a821d820283b05826201390096474a892d055161da35647846a69a64e5.
The laptop kept its existing kernel throughout. This exercised the
shared parser on the CPU without issuing new radio commands.

BIOS QEMU booted DeadOS-0.1.471-DevLink-WLAN-RXON.iso
(SHA-256 98c20e1a1745083b0f075e2624f23a0510c1aeab7c2434b0be637065f5b55cb9).
The guest verified the WLAN firmware and reported no wireless hardware.
The synthetic WPA2 exchange, Intel framing and CCMP passed with AES-NI
disabled. The agent rejected malformed jobs and the hardware tests
reported the unavailable adapter. Ethernet transfers, process teardown,
seed rotation and a read-only FAT check on disposable AHCI storage passed.
The test did not verify physical receiver programming or Wi-Fi traffic.

## Bounded WPA2 client transmission, 2026-12-16

The Intel RX simulation used its own synthetic AP, station and EAPOL
vectors. Python hmac and cryptography AES key wrap supplied the expected
handshake bytes. The simulation compared both outgoing messages, DMA
descriptors, offsets, flags, retry tables and power command. The first
antenna assertion failed because the general retry table rotates among
three chains. The new operation uses only the chain covered by its
power check. A separate regression reproduced a false positive when a
matching final completion was already queued before submission. The
driver now snapshots the RX backlog before advancing the Q0 tail.

Cases passed for normal and early third messages, a failed fourth
transmission followed by a peer retry, an invalid MIC, a failed second
transmission, retry exhaustion, stale and preposted completions, a
missing final TX status, RF interruption and failed shutdown. Both
controller simulations passed 32 runs and a shutdown fault each. The
standalone Windows test harness passed 71 tests including shared crypto.
The Linux verification harness compiled in Debian with an unused
re-export warning. It did not access a physical controller.

Windows x64 workspace library tests passed 623 with 15 ignored. The
host tests checked the public IEEE derivation example, input validation,
success and failure reports, and absence of a command receipt. The
release build and the Windows agent's synthetic exchange passed.

BIOS QEMU booted DeadOS-0.1.471-DevLink-WLAN-WPA2.iso
(SHA-256 e83f7314c8807917d29ee848d4c45ae8ab0a89cc1e75f47b615c82ff50d0922a).
The guest verified the WLAN firmware, rejected malformed binary requests
and returned the missing-device result for valid input through the agent
and paired controller. The public test input produced no new job file.
The offline exchange ran with AES-NI disabled. Ethernet transfers, guest
process retirement, seed rotation and read-only FAT verification passed
on a disposable AHCI volume. The desktop agent on the physical laptop
remained on the previous build. The new radio commands, access point
acceptance, persistent connectivity and wireless IP remain unverified.

## Retained Intel 6300 receiver, 2026-12-16

The standalone Windows harness passed 72 tests including shared crypto.
The device simulation retained DMA ownership only on success, rejected
a second start and consumed 40 beacons interleaved with statistics
across several ring wraps. An independent AES-CCM group vector was
accepted once and rejected on replay. Cases covered disconnect, expiry,
missed beacon reports, RF block, deauthentication, a bad handshake MIC
and a stuck queue on shutdown. Each ended with bus mastering disabled.
The two controller simulations passed 32 runs and a fault each.

The Windows x64 workspace library suite passed 624 with 15 ignored.
Host checks exercised completion-state separation, malformed status
reports and command output. The release build passed on rerun after
a provider export mismatch during concurrent changes.

BIOS QEMU booted DeadOS-0.1.471-DevLink-WLAN-LINK.iso
(SHA-256 21a954ace0881c53580fcf51fbb9b48e63ea027b1fad9b29cc9b26ffecca0c75).
Firmware integrity, synthetic WPA2 and CCMP, Ethernet DHCP and transfers,
agent exit, seed rotation and read-only FAT verification passed on a
disposable AHCI volume. With no WLAN adapter, the agent rejected malformed
requests and reported the missing device for both exchange modes, status
and disconnect. No new job receipt appeared and the public test key was
absent from the kernel log. The guest did not exercise a live link,
owner exit with an active radio or wireless IP. The physical laptop
remained on its previous build.

## Encrypted station traffic and private DHCP, 2026-12-16

The Windows standalone harness passed 82 tests including the shared
protocol and crypto tests. With the simulated 6300, the entire DHCP
discover matched an independently generated Python hmac and AESCCM
vector. Encrypted broadcast offer and ACK packets advanced the real IP
client through three ARP conflict probes before binding 10.42.0.10/24.
Encrypted unicast ARP and ICMP replies advanced gateway status to
reachable. Lease expiry removed the address and gateway. The synthetic
peer and clock are test inputs, not observations on a real network.

Two full-MTU runs crossed slot 255. Each counted a failed ACK, advanced
the packet number and checked the three DMA transfer buffers. Duplicate
completion and missing completion respectively failed the two runs as
expected. Teardown revoked DMA. Both separate controller simulations
passed 32 cycles plus a shutdown fault. Workspace library tests on
Windows x64 passed 627 with 15 ignored. The host checks covered
inconsistent lease reports and the distinction between pending and bound.

The release build passed after an unrelated concurrent SearchPathW
build error cleared. BIOS QEMU booted DeadOS-0.1.471-DevLink-WLAN-DHCP.iso
(SHA-256 c8976b5f0890d4e9a373f3f24096ac319735c8cee37ab2b6a0ae989ce1c43db9).
Firmware integrity, synthetic WPA2 and CCMP, Ethernet transfers, guest
exit, seed rotation and read-only FAT verification passed on disposable
AHCI storage. With no wireless controller, malformed DHCP requests
returned 87 and a valid request reported the missing device through
the paired agent. The existing laptop session stayed on its earlier
kernel. Physical data transmission and wireless DHCP remain unverified.

## Desktop WPA2-Personal and application routing, 2026-12-21

The EliteBook 8460p running Gentoo reported 8086:4238 revision 3E,
subsystem 8086:1111, with the radio allowed. The installed Intel
firmware matched the pinned image. The i5-2520M did not advertise
RDRAND. The host reported an Infineon 15D1:000B TPM 1.2 at FED40000.
These observations identify the target hardware. No access point was
joined during inspection.

Windows x64 workspace library tests passed 855 with 15 ignored. The
simulated 6300 bound a lease after encrypted DHCP and conflict probes,
received gateway replies, opened an outbound stream on that client and
posted a protected frame. Expiry removed the stream. Separate transport
tests covered DNS, TCP delivery and adapter ownership. This did not
complete a TCP handshake over a physical radio.

The TPM FIFO tests covered short responses, inconsistent counts,
locality release, firmware handoff and refusal to interrupt a command.
An isolated QEMU build selected a virtual TPM in place of the hardware
identity checks. The first run failed with locality zero already active.
After accepting a command-ready handoff, the swtpm 1.2 guest reported
successful seeding and reached the desktop. A separate Explorer fixture
supplied two synthetic network names. Win+B, keyboard selection, masked
typing, backspace, short-password feedback, Escape, reopening with an
empty password and a failed join were checked in the guest.

The release image used an isolated build tree to exclude concurrent
graphics work. Its Wi-Fi sources matched the workspace after removing
the test substitutions. The BIOS QEMU/KVM guest booted
`DeadOS-IntelWiFi.iso` (SHA-256
`42d5ce6a89814c5c464b497bccf3a28a3ce505e42e09b0bfe7c49723b28654b8`).
Firmware integrity passed. Win+B, F5 and connection details showed no
wireless adapter and desktop shutdown completed. On the same image
`scripts/verify_usb_ethernet.py` passed DHCP, gateway echo, the 512-byte
echo delimiter, cable recovery, USB reattachment and shutdown.

The guest has no 6300 model. Physical TPM seeding, desktop association,
lease acquisition, application traffic and radio loss on the EliteBook
still need a DeadOS boot with the target card and a compatible AP.

## Saved desktop networks and automatic association, 2026-12-21

The kernel stores up to four exact SSIDs and their WPA2 PMKs. Each PMK
is a credential. The 296-byte DWIFI001 file uses the workspace implementation of
[AES-GCM](https://csrc.nist.gov/pubs/sp/800/38/d/final)
with a random 96-bit IV, a 128-bit tag and the format identifier and
adapter MAC as additional authenticated data. The kernel uses its
portable AES path. Every connection gets a fresh supplicant nonce.
The [private Wi-Fi image](../HARDWARE.md#desktop-wi-fi-on-the-intel-6300)
holds the wrapping key. The file has no rollback protection. Forgetting
a profile does not securely erase old disk blocks or other copies.

The Windows x64 workspace library suite passed 867 tests with 15 ignored.
Checks covered authenticated roundtrip, modified files, wrong key and
adapter, exact binary SSIDs, fresh handshake nonces, capacity, failed
updates, removal, scan selection and suppression after manual disconnect.

A separate QEMU/KVM fixture exposed one synthetic 2.4 GHz name and
substituted the radio association and release results. It retained the
actual shell, private service, PMK derivation, encryption, disk I/O and
S0 idle path. The first run failed to create the profile on a fresh
DOSFS data disk. Constructing a temporary OwnedHandle for an invalid
handle closed it immediately, replacing the original open error with
error 6. Constructing the guard only on success preserved the open error.

Three boots with the same private fixture ISO and disposable disk then
covered masked password entry, keyboard opt-in, mouse navigation to
Saved networks, automatic association on wake and restart, manual
disconnect across another sleep, explicit reconnect, Forget while
connected and an empty list with no association after another reboot.
Screenshots and association counts were checked. The disk contained
the file signature and neither the test passphrase nor SSID in plaintext.
The fixture did not simulate DHCP or a working Internet connection.

The release build used the isolated build tree to exclude concurrent
graphics work. Its Wi-Fi sources matched the workspace after removing
the fixture substitutions. With no radio, the release QEMU guest passed
firmware integrity, displayed the unavailable adapter state, accepted
Win+B, F5 and connection details, and shut down cleanly.
Physical Intel 6300 reconnection, real AP
and DHCP traffic after wake, and alternate data volumes remain unverified.

## Saved Wi-Fi link recovery, 2026-12-21

The x86-64 Windows workspace library suite passed 872 tests with 15
ignored. Reconnect policy tests covered deadline consumption, capped
backoff, brief and stable connections, switch interruption, manual
disconnect, one-time connections and terminal errors. The 140-byte
shell record retains its size and name offsets.

The isolated release image excluded concurrent graphics changes. In a
QEMU/KVM guest with no radio, firmware integrity passed. Win+B, F5 and
connection details displayed the unavailable adapter state and desktop
shutdown completed.

A separate guest fixture supplied a synthetic name, allowed switch,
association results and link loss while using the real Explorer panel,
saved profile path, network pump transition and retry clock. A saved
association dropped at 12058 ms. Opening the panel held the first retry
past the five-second deadline. Closing it allowed discovery at 19293 ms,
which returned no matching beacon. The next attempt recovered the
association at 49538 ms. A second loss triggered the pending indicator.
Mouse navigation to Saved networks and keyboard activation of Stop
automatic retries suppressed another attempt across sleep. Connecting
the saved profile manually re-enabled automatic association on the
next wake. Disconnect suppressed it across a third sleep. The guest
shut down cleanly. The fixture substitutions were removed and the
isolated Wi-Fi sources matched the workspace.

No physical switch, Intel 6300 association, DHCP lease or application
traffic was exercised by this fixture.
