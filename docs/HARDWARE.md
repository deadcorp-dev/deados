# Hardware and storage support

Current supported hardware, filesystem and networking profiles. This reference
describes implementation limits, not a hardware compatibility certification.

## Boot and input

The standard AMD64 ISO uses DeadBoot. The same bytes can be presented as
a CD-ROM or a disk with 512-byte logical sectors. Use raw image mode for USB.
Extracting the ISO or moving files within its embedded FAT32 volume can break
the BIOS sector addresses. Boot trusted images only. The loader is unsigned
and does not authenticate the kernel or modules.

- UEFI needs x64 firmware, four-level paging, Simple File System on the
  boot device and a compatible GOP framebuffer. The removable-media entry
  is `\EFI\BOOT\BOOTX64.EFI`. Boot services end before the kernel starts.
- Legacy BIOS needs El Torito no-emulation or a USB hard disk with INT 13h
  extended reads, at least 448 KiB conventional memory, E820 and linear VBE.
  BIOS USB keyboard support is firmware-dependent until the kernel takes over.
- Both paths need NX and contiguous RAM below 4 GiB for each of the kernel,
  boot package and handoff. Large verification trees increase memory use.
  ARM64 and RISC-V have separate boot paths.

The standard image starts in verbose mode after five seconds. **Up** and
**Down** pause automatic startup and wrap through the menu. Press
**Enter** to start the highlighted row. The firmware mode is selected
automatically. Change resolution in [Display Properties](#desktop-display).
Press **N** for a verbose boot without [EHCI USB](#ehci-usb) if USB
handoff causes problems. This setting lasts one boot.
**W boots immediately** with experimental
[USB FAT32 writes](#experimental-usb-fat32-writes) enabled for every eligible
drive in the session. Use only disposable test disks with the write option.

The other choices are normal startup, a checkpoint that stops before the
desktop, and [basic display](#desktop-display), which keeps the firmware
mode. The checkpoint leaves an on-screen summary of firmware and display
geometry, memory, processors, PCI, storage controllers and input channels.
Restart to leave the checkpoint. Verbose startup reports progress after
framebuffer validation. Check the loader screen for early failures and
COM1 (115200 baud) for kernel messages. See the [DeadBoot guide](audits/deadboot.md)
for the image layout, troubleshooting and verification steps.

Routine memory operations write nothing to COM1 unless they fail. The kernel
command line option `trace-vm` adds a line for each successful allocation and
release, stack growth, page read from a mapped file or the paging disk, and
reclaim of cached pages, and for the image pages that processes share.
`scripts/image.py --trace-vm` puts it in the first menu entry. Programs that
allocate often run much slower with it.

PS/2 keyboard and mouse are admitted independently. The desktop can start
without either. The i8042 driver negotiates the
[three-button IntelliMouse mode](https://learn.microsoft.com/windows-hardware/drivers/hid/keyboard-and-mouse-hid-client-drivers#activating-buttons-4-5-and-wheel-on-ps2-mice)
for a vertical wheel (ID 3). Standard mice (ID 0) retain three-byte packets.
The USB profile below supports a boot keyboard and mouse independently
of PS/2. General PCI INTx routing is outside this profile. Analog
playback is limited to the HD Audio profiles below.

## EliteBook touchpad

The HP EliteBook 8460p (161C) has experimental support for the Synaptics
7.5 pad on AUX3 and a separate PS/2 pointing stick on AUX0. Startup checks
the active multiplexing controller, pad identity, capabilities and mode
readback. If the native probe fails, DeadOS retries ordinary PS/2 input.
Other boards skip the probe.

| Action | Gesture |
| --- | --- |
| Move the pointer | Slide one finger |
| Left-click or double-click | Tap once or twice with one finger |
| Drag | Tap once, then touch again within 300 ms and slide. Lift to release. |
| Scroll vertically | Slide two fingers up or down |
| Right-click | Tap with two fingers |
| Middle-click | Tap with three fingers |

The physical buttons remain available. Scrolling sends wheel detents to
the focused window. Wide contacts are filtered as possible palms.
Horizontal scrolling, pinch zoom and per-finger touch input are unsupported.
See the [hardware observations and verification](audits/elitebook-touchpad.md).

## Sleep, lid, screen blanking and power button

On the HP EliteBook 8460p with BIOS 68SCF F.22, closing the lid
turns off the native Intel panel backlight after two consecutive
closed readings. Reopening restores the previous duty setting.
After an open reading, closing the lid also requests sleep once.
A system execution hold, disk installation or unavailable wake source
leaves the desktop running with the panel blank. Booting with the lid
already closed does not request sleep. Basic display and external
displays have no backlight control.

The same panel blanks after ten minutes of display inactivity. Keyboard
or pointer input wakes it while the lid is open. An application display
request prevents idle blanking. Closing the lid takes precedence.

A short power-button press opens **Shut Down DeadOS**. Choose **Cancel**
to keep working or confirm the selected power action. Repeated presses
do not confirm the action. The supported fixed-button profiles are the
EliteBook and QEMU PC with matching firmware tables and ACPI handoff.
Firmware retains control of the long-press override.

By default **Sleep** in that dialog uses suspend-to-idle. Wake with a short
power-button press or by opening the lid. The wake press is consumed.
Keyboard and pointer input do not wake the session. Waking with the lid
still closed leaves the internal panel blank until the lid opens.

Sleep freezes applications in RAM and clears the display. It leaves the
machine in S0 with powered devices and periodic wake checks. It does not
lock the session or protect work against power loss. Save before sleeping
and shut down for transport. Hibernation is unsupported.

An opt-in QEMU PC image can use ACPI S3 for the same **Sleep** action.
It requires SeaBIOS, i440FX/PIIX4, standard VGA, PS/2 keyboard and mouse,
a complete set of online CPUs and no active storage. One QEMU
`intel-hda` controller (`8086:2668`, subsystem `1af4:1100`) with a working
polled driver is optional. Playback and microphone clients can stay open
across sleep. A running recorder gets a discontinuity on the first new packet.
Other additional PCI devices or a failed audio startup select suspend-to-idle.
Boot the ISO as an IDE CD with networking disabled. Use `system_wakeup`
in the QEMU monitor to wake. See the [S3 profile and commands](audits/sleep.md#qemu-acpi-s3).
Unmatched configurations, including the EliteBook, retain suspend-to-idle.
The [power AML interpreter](audits/sleep.md#power-method-interpreter) reads
root sleep packages and evaluates the EliteBook lid method with a read-only
input. On the supported QEMU configuration, supplemental tables can supply
`_PTS` and `_WAK` methods using integers, flat integer packages,
private mutexes and short waits. Hardware writes from AML remain
blocked. The [HP sleep service check](audits/sleep.md#elitebook-sleep-service)
simulates requests in memory. Physical S3 still requires firmware I/O
and device restoration.

The kernel flushes mapped files and writable volumes before sleep.
A failed flush cancels sleep. Leave mounted disks connected. The Wi-Fi
link disconnects. The [desktop Wi-Fi profile](#desktop-wi-fi-on-the-intel-6300)
can reconnect a saved network after wake. Active audio streams
pause and restart on wake, with a discontinuity for microphone clients.
Clocks keep advancing, so deadlines can expire while apps are paused.

See the [power controls verification](audits/power-controls.md) and
[sleep verification](audits/sleep.md) for hardware checks and limits.

## EliteBook battery and AC power

The EliteBook 8460p power monitor is experimental. It requires the
HP 161C QM67 LPC controller and the ACPI EC0 layout observed on BIOS
68SCF F.22. Other layouts get no controller traffic. The kernel polls
on demand at most once per second using ACPI EC reads. Startup and
successful wake force a fresh sample. An incomplete command stops
monitoring until reboot.

Click the taskbar battery to see the last sampled charge and power
source. A crossed-out battery indicates empty slots. The gauge shows
a bolt while charging and a plug on AC when idle. On systems without
a recognized battery provider the icon stays hidden.

When the F.22 firmware memory layout matches, the monitor evaluates
the captured EC0 methods for adapter and battery presence. It reads
HP's AC override under the ACPI Global Lock. If the lock is busy or
ACPI mode is unavailable, the sample is unknown until a later poll.
On a recognized EC0 without that firmware layout the monitor uses
the controller bits directly. The fixed-button driver handles ACPI mode.

Capacity and charging state require one installed pack already selected
by the controller. Two packs or a mismatched selector leave battery
status unknown. The monitor never writes the selector or charge limits.
Time estimates and automatic low-battery actions are unsupported.

On the matching F.22 thermal profile, a successful startup or wake
sample also records the fan counter and the firmware's RPM result
on COM1. DeadOS leaves fan targets and temperature limits untouched.
The [thermal wake check](audits/sleep.md#elitebook-thermal-methods)
runs in private memory and does not enable physical S3.

See [power verification](audits/battery.md) and ACPI 6.6 sections
[10](https://uefi.org/specs/ACPI/6.6/10_Power_Source_and_Power_Meter_Devices.html)
and [12](https://uefi.org/specs/ACPI/6.6/12_Embedded_Controller_Interface_Specification.html).

## Desktop installer

Boot the standard DeadBoot ISO and double-click **Install**. Choose a disk
by slot, transport and capacity, select FAT32 or FAT16 and click **Install**.
Check the disk again in the confirmation window. **Cancel** is the default.
**Erase and install** deletes every partition on the selected disk,
including any other operating systems and recovery partitions. Back up
files before proceeding. Setup does not securely erase unused sectors.

Attach the disk before booting the ISO. Setup accepts blank and previously
used fixed disks of at least 65 MiB with 512-byte logical sectors, including
MBR, GPT and unrecognized layouts. Supported targets are the primary ATA
master and writable VirtIO or AHCI data slots. USB devices, native SD
cards, the paging slot and the active DOSFS system store are excluded.

After confirmation, Setup checks the capacity and compares the first,
second and final sectors with the boot scan. It dismounts only the selected
disk's volumes. Close open files on that disk and retry if it is busy.
Restart from the ISO if the layout changed. Once writing starts, a failure
can leave the disk unusable. Setup invalidates the old boot record and
replaces both [GPT headers](https://uefi.org/specs/UEFI/2.10/05_GUID_Partition_Table_Format.html)
when present.

Setup writes a 64 MiB system volume at the 1 MiB boundary. It also
initializes the largest of these DOSFS partitions for C: user files that
fits the disk:

| Disk sectors, at least | Partition | Entries | Limit per file |
| ---: | ---: | ---: | ---: |
| 21,110,016 (10.07 GiB) | 10,242.6 MiB | 640 | 8 MiB |
| 1,446,656 (706.4 MiB) | 641.4 MiB | 320 | 1 MiB |
| 256,256 (125.1 MiB) | 60.1 MiB | 30 | 1 MiB |

Setup flushes and verifies both volumes' new metadata and the system
package before publishing the MBR. Smaller targets receive a system-only
install. Any remaining space is unallocated. Use FAT32 for UEFI or
legacy BIOS and FAT16 for legacy BIOS.
Keep boot files in place because the BIOS loader and the installed data
volume selector address them by sector. After success, remove
the ISO and boot the selected disk. The installed system starts directly
from its own DeadBoot package and omits the live installer.

System files remain immutable. The installed desktop stores user-created
files, supported application settings and saved Wi-Fi profiles on the
same disk. Directories count as DOSFS entries too. An existing
installation keeps the partition and limits it was created with. The
default profile tree uses five entries. The second
bank of each file is reserved for transactional replacement. Registry
hives remain read-only.

The live ISO never mounts the installed DOSFS partition as C:. The
installed package selects a single matching fixed-disk layout by its
installation tag. A missing store, duplicate tag or two invalid roots
leave persistence disabled. Boot never formats or repairs such a disk.
There is no in-place upgrade, migration, dual boot configuration or
registration of UEFI boot variables. Reinstalling also erases user data.

## USB enumeration, hubs and boot input

### EHCI USB

The `usbehci` service can own two EHCI functions (class `0c0320`) with
32-bit non-prefetchable BAR0. Normal startup enables the QEMU `usb-ehci`
profile (`8086:24cd`, subsystem `1af4:1100`) and both HP EliteBook 8460p
controllers (`8086:1c26` and `8086:1c2d`, subsystem `103c:161c`).
Firmware handles input in the boot menu. **N** selects
`verbose-boot no-ehci-usb` and skips EHCI ownership on both profiles.
Use PS/2 or xHCI input for that session. The previous **E** shortcut
still starts verbose boot with EHCI enabled.

Each controller polls one boot keyboard and one relative boot mouse.
The driver accepts high-speed root devices and follows up to two
high-speed hub levels, each with up to eight ports.
Full- and low-speed devices need a high-speed parent hub. The driver uses
its default transaction translator. It addresses up to 32 devices per
controller. An unsuccessful handoff or a failed control transfer stops
startup on that controller. The serial log identifies each addressed device
and reports the resulting keyboard and mouse channels.

Keyboard, mouse and [USB storage](#ehci-storage) can connect at boot
or on the desktop. The driver checks root changes and polls one downstream
port per 20 ms interval. It debounces connections for 100 ms and resets
one port at a time. Unplugging a hub retires its children. The driver
stops the periodic schedule before relinking queues and preserves the
data toggle of each remaining HID endpoint.

Extra boot keyboards and mice wait on the same controller. Losing an
active channel promotes the first eligible spare in USB address order.
The other channel keeps its data toggle, including when both interfaces
share a receiver. A removed hub's entire branch leaves the candidate
list before promotion. A failed interface is retired until reconnection.

Mouse input uses the same [HID report layouts](#xhci-input) as xHCI.
The driver enables vertical scrolling only for a recognized report
descriptor. A short, stalled or unsupported descriptor falls back to
boot mouse motion and buttons. There is no companion controller support.
An ambiguous reset or address failure stops further hot-plug
enumeration on the affected controller. Physical controller takeover and
hub transfers still need [hardware verification](audits/ehci.md).

### Classic Bluetooth on EHCI

Experimental and unverified on hardware. Open **Start > Programs >
Accessories > Bluetooth**, put a device in pairing mode and choose **Find**.
The list shows up to six candidates by device class and Bluetooth address.
Use **Connect** on the intended device. Check the displayed code if the
device has a display. For a keyboard, type the passkey on the new keyboard
and press Enter. Keep a working input device available during setup.
Closing the panel leaves established links open. Pair again after sleep,
adapter removal or restart.

The first supported EHCI radio must expose a standard USB HCI device and
interface zero with class/subclass/protocol `e0/01/01`, an interrupt IN
endpoint and two bulk endpoints (64 bytes at full speed or 512 at high
speed). Full-speed adapters require a high-speed hub on this controller.
The radio must already run its firmware and support BR/EDR Secure Simple
Pairing. There is no vendor firmware upload or radio power switch.

- One boot-protocol HID keyboard and one boot mouse with three buttons
  and relative X/Y. No report-mode extensions or wheel.
- One stereo A2DP sink supporting 48 kHz SBC. Close active playback before
  connecting. Use **Test sound** or start a new playback client. Taskbar
  volume and mute apply to the wireless output while connected. A broken
  connection invalidates that client. Close and reopen playback to use
  the speakers.
- No Bluetooth LE, legacy PIN pairing, stored bonds, incoming connections,
  automatic reconnect, headset microphone, call audio or media keys.
  Discovery uses device class and fixed profile channels. Devices needing
  SDP service discovery, additional profiles or vendor commands may fail.

See [Bluetooth implementation and verification limits](audits/bluetooth.md).

### xHCI input

The `usbxhci` PnP service owns one PCI xHCI function (class `0c0330`)
with a 64-bit, non-prefetchable BAR0. The driver requires memory decode, disabled message interrupts,
4 KiB pages, default speed IDs and at most 16 scratchpad pages.

| Controller | PCI ID | BAR0 | Coverage |
| --- | --- | --- | --- |
| QEMU `qemu-xhci` | `1b36:000d` | 16 KiB | Guest enumeration and desktop input |
| Intel C610/X99 PCH | `8086:8d31` | 64 KiB | Experimental, modeled register and handoff tests only |

With the legacy USB capability present, the driver requests OS ownership
and waits up to one second for BIOS release before changing legacy interrupt
enables or resetting the controller. A timeout cancels the request. The
driver leaves firmware port routing intact. On Intel systems, use a direct
port routed to xHCI by firmware. Ports routed to EHCI require a supported [EHCI controller](#ehci-usb).

The driver polls the event ring on the boot processor, allows connections
to stabilize, resets USB 2 ports and waits for USB 3 links. It addresses
up to eight devices total, including the hub. Direct connections on up
to 32 root ports get priority over devices behind a hub. The driver reads
the device descriptor and configuration index zero (up to 1,024 bytes and
eight default interfaces).
The serial log reports port, slot, USB address, speed ID, VID/PID,
interface class, subclass, protocol and first interrupt IN endpoint.
The downstream port is zero for devices connected directly to the controller.

One directly attached full- or high-speed hub can supply up to eight
downstream ports. The hub must expose its descriptor while addressed so
the first Configure Endpoint command can set the hub parameters. Only
the default single-transaction-translator interface is used at high speed.
The driver powers ports, waits for stable connections and resets one port
at a time. A downstream port change retires input from that port. Removing
the hub or losing its status endpoint retires all its input. Nested and
SuperSpeed hubs are not configured. Guest coverage uses full-speed hubs.

The driver uses one boot keyboard and one relative boot mouse at a time.
They can share a composite receiver. All active interfaces on a selected
device must be HID, each with one interrupt IN endpoint and an
optional interrupt OUT endpoint. Low, full and high speeds are admitted
with packet sizes up to 64 bytes (8 at low speed). The controller reserves
all endpoints together. Only selected boot interfaces receive SET_PROTOCOL
and input transfers. Other HID interfaces and OUT endpoints stay idle.
Mixed-class devices remain addressed but unconfigured. Standalone
[USB storage](#usb-mass-storage) has a separate driver.

For interactive QEMU use, add `-device qemu-xhci,id=hc -device usb-kbd,bus=hc.0`
and `-device usb-mouse,bus=hc.0`. The desktop polls USB alongside PS/2.
The driver keeps one interrupt transfer pending for the keyboard and
up to 12 for the mouse, each with a separate report buffer. This lets
the controller collect mouse reports between desktop polls. Keyboard
input uses the shared set-1 key mapping with software repeat and separate
modifier state. A disconnect or failed interrupt transfer stops that
stream and signals input loss.

USB mouse input covers signed relative motion and three buttons. Each
report moves the pointer one pixel per count through six counts on both
axes. If either absolute delta exceeds six, both deltas double. This
fixed threshold leaves wheel, button, PS/2 and programmatic pointer
input unchanged. It does not model the Windows Enhance Pointer Precision
curve.

For a boot mouse, the driver probes one HID report descriptor of up to
256 bytes. It selects report protocol for a single Mouse/Pointer report
with an optional nonzero report ID, a button byte, signed relative X and
Y of equal width (8, packed 12 or 16 bits each) and a signed 8-bit
relative vertical wheel, in that order. Motion saturates at the signed
16-bit event limits after acceleration. The report must fit one endpoint
packet. A wrong ID or length during input stops that mouse stream.

Other layouts, multiple report IDs, short descriptor replies and an
explicit stall on the optional probe use boot protocol and ignore
trailing bytes. An ambiguous transfer failure or failed recovery remains
a transport error. There is no horizontal or high-resolution wheel,
keyboard LED control or general report descriptor support.

The desktop handles removal and insertion on root ports and on the
supported hub. It retires affected input immediately, stops endpoints
and disables child slots before their parent. A slot's contexts and
transfer rings are reused only after Disable Slot completes. New
connections wait 100 ms before reset and enumeration. Other endpoints
retain their pending reports. Resets and enumeration are synchronous
and may briefly stall the desktop.

When an input stream stops, an already connected spare can take over
without a reconnect. The driver tries direct devices first, then devices
on the hub, in slot order within each group. A new arrival leaves working
channels alone. A fully idle spare stays addressed until needed. A receiver
already providing one channel can supply the other without repeating
SET_CONFIGURATION. Each slot has its own report buffers. Failed streams
stay retired until the device is reconnected.

An enumeration or transport error fails the optional controller start.
After takeover, rollback and shutdown attempt a controller reset and
disable PCI bus mastering. The driver releases acquired firmware ownership
only after a successful reset and confirmed bus master disable.
The HAL retains the DMA pages through terminal handoff, including on reset
failure. Command and control rings wrap between submissions. If a
runtime command times out or returns an unexpected completion, the
driver stops hotplug and hub polling until reboot and retains the
affected memory. Independent direct input can continue.

After a release build, run `python3 scripts/verify_xhci.py` on a Linux
host with the ISO tools and QEMU. Add `--kvm` for hardware acceleration.
The script creates disposable images, checks absent and empty controllers,
then checks a keyboard, mouse and read-only USB storage fixture together.
It verifies controller shutdown in the enumeration boots. Desktop boots
with the i8042 disabled use both direct connections and an eight-port
hub. Both launch Winver, one from USB and one from the system directory,
remove the keyboard and use the mouse to click OK. Both devices are
reconnected and used to open Run,
switch between Start submenus and launch About DeadOS. The tests also
remove an idle spare, transfer input to a newly attached hub and transfer
it back to direct devices after hub removal. A Notepad fixture checks
that the mouse wheel scrolls the text three rows down and back up.
A separate desktop boot inserts two disks in succession on the same
port and checks the drive list, removal with a running program and the
contents of a file on the replacement disk.
With QEMU `usb-redir` available, add `--receiver` to exercise a synthetic keyboard and mouse
sharing one slot, an idle HID interface and a keyboard OUT endpoint.
The fixture exercises bursts of mouse reports during keyboard takeover
and checks boot fallback for a padded report, a stall and a short reply.
A numbered 16-bit mouse moves and clicks in Run and scrolls Notepad.
The keyboard must still close Notepad after an invalid mouse report ID.
The same option tests a synthetic high-speed storage device with command,
data and status faults. Both fixtures use local Unix sockets and require
no host USB devices.
Serial logs and desktop screenshots are written under the printed target
directory.

References include [Intel xHCI 1.2b](https://cdrdv2-public.intel.com/625472/625472_xHCI_Rev1_2b.pdf)
sections 4 through 7, the [Intel C610/X99 PCH datasheet](https://www.intel.com/content/dam/www/public/us/en/documents/datasheets/x99-chipset-pch-datasheet.pdf)
chapter 17 and the [USB 2.0 specification](https://www.usb.org/documents?search=usb+2.0+specification)
figure 7-29 and chapters 9 and 11.
Input reports follow [HID 1.11](https://www.usb.org/sites/default/files/hid1_11.pdf)
sections 6.2 and 7, Appendix B and the [HID Usage Tables](https://www.usb.org/sites/default/files/hut1_5.pdf)
Generic Desktop (0x01) and keyboard (0x07) pages.

## EliteBook webcam

Open **Start > Programs > Accessories > Camera** and choose **Start**.
The window shows **Live** when a complete frame arrives. **Stop** freezes
the last frame. **Save photo...** stops capture and opens the file picker.
Choose a writable folder for the 24-bit BMP. Cancelling leaves the frame
available for another save. Choose **Start** to resume preview.

Minimizing or closing the window stops capture. Sleep also stops capture
and waking requires an explicit restart. Enumeration and opening the
window leave the camera off. The accessory runs in Explorer. Only the
registered desktop shell can request frames through its private service.

This experimental profile targets the high-speed Chicony HP HD Webcam
(`04f2:b230`) on the EliteBook 8460p EHCI hub. It requests UVC 1.0 YUY2
at 320 by 240 and 15 frames per second. It requires EHCI ownership.
Other cameras, MJPEG, video recording, microphone capture in Camera,
DirectShow and Media Foundation clients are outside this profile.

See [webcam verification](audits/camera.md) for the device descriptor,
synthetic stream checks and remaining physical tests.

## Native SD cards

DeadOS can read SD, SDHC and SDXC memory cards through one native PCI
SD host. Insert a card before boot or while the desktop is running.
Supported volumes appear in **My Computer** using free data letters
from D through G. The existing partition and filesystem limits apply
to whole cards and to MBR and GPT partitions. All native SD volumes
stay read-only, including when booting with **W**. USB card readers
use the separate [USB storage path](#usb-mass-storage).

Select the drive and choose **Eject** to retire every volume on that
card and turn off slot power. Close programs and files on the card
first. Reinsert it to mount again. Unexpected removal withdraws the
old volumes. Open references may delay replacement. A card change
invalidates earlier disk reads even if the new card has the same size.
The USB taskbar indicator counts USB volumes only.

The driver admits the QEMU SDHCI PCI device (`1b36:0007`, subsystem
`1af4:1100`) and experimentally the EliteBook 8460p JMicron standard
SD host (`197b:2391`, subsystem `103c:161c`). It expects PCI class
`080501`, a single idle 256-byte BAR0 register set, SDHCI 1.00, 2.00
or 3.00 with a usable base clock and 3.3 V power, and working card detection.
It leaves other JMicron functions alone. The driver uses one-bit,
default-speed signaling up to 25 MHz and polls single-block PIO reads.
Mount validation runs synchronously and can take time on large media.
Reinsert after a card initialization or transfer failure. There is no
DMA, UHS negotiation, MMC, SDIO or SDUC support.

See [native SD verification](audits/sd.md) and the SD Association
[simplified specifications](https://www.sdcard.org/downloads/pls/),
Physical Layer 6.00 sections 4–5 and SD Host Controller 3.00 section 2
and appendix C.

## USB mass storage

### EHCI storage

Connect a high-speed drive directly or below up to two
supported high-speed hubs. Each EHCI controller can address two storage
devices. The driver accepts one default SCSI transparent Bulk-Only Transport
interface (08/06/50), with one 512-byte bulk endpoint in each direction.
Only LUN 0, 512-byte logical sectors and READ CAPACITY(10) are supported.
Normal startup keeps EHCI storage read-only. The **W** boot entry permits
[experimental FAT32 writes](#experimental-usb-fat32-writes) on eligible
test disks under the same conditions as xHCI. A transport failure or loss
of reliable port tracking invalidates access to the disk and all its partitions.

The controller transfers up to 32 sectors per READ(10) into a pinned 16 KiB
buffer. Keyboard and mouse polling remains scheduled during bulk transfers.
The driver checks the data length, command tag, residue and completion
status before copying the response. A failed read retires that disk.
An asynchronous schedule timeout blocks further control and bulk operations
on that controller until reboot.

EHCI uses the same partition scanning, drive letters and ejection path
as xHCI. Eject before unplugging. Each new connection gets a fresh identity,
even when it reuses a USB address. Old open files or mappings can delay
the release of the original drive letter.
Booting through firmware does not guarantee that the boot medium or its
filesystem can be mounted on the desktop.

### xHCI storage

Connect the drive directly to a supported xHCI root port at boot or
while the desktop is running.
The `usbstor` service accepts one default SCSI transparent Bulk-Only
Transport interface (08/06/50) with one bulk endpoint per direction.
It supports full, high and SuperSpeed devices with 512-byte logical
sectors and a capacity representable by READ CAPACITY(10). Only LUN 0
is used. Alternate layouts, streams, UAS and storage behind a hub are
outside this profile.

The controller serializes requests on the BSP. Each storage slot has
separate IN and OUT rings and dedicated command and status buffers.
The controller uses one shared 32 KiB data buffer for synchronous
transfers. An extra 15 pinned pages cover this buffer and its alignment
padding. Each data phase fits one transfer TRB without crossing a 64 KiB
physical boundary, as required by [xHCI 1.2b, section 6.4.1](https://cdrdv2-public.intel.com/625472/625472_xHCI_Rev1_2b.pdf).
READ(10) transfers up to 64 sectors at once. The driver validates the
completion and status wrapper before copying data to the caller. USB
storage cannot supply paging space. Normal and verbose boots mount
USB volumes read-only.

For a Bulk-IN stall the driver clears the halt and continues to the
command status, retrying a stalled status transfer once. A stalled
command, repeated status stall, invalid status, phase error or incomplete
successful response triggers Bulk-Only Reset Recovery. The driver sends
the class reset, clears Bulk-IN then Bulk-OUT and restores the endpoint
contexts. It retries the read-only command once with a new tag. A valid
SCSI failure does not trigger a replay.

An unrecovered read failure retires that connection. A matched stall on
a recovery control request aborts recovery for the drive. A controller
timeout or ambiguous completion can still stop USB on that controller
because the outstanding DMA cannot safely be reused.

USB disks can use free external data slots after PCI storage. The existing
MBR/GPT and filesystem checks determine which volumes receive letters.
Supported whole-device FAT, exFAT and NTFS volumes can also mount
read-only. USB guest verification covers FAT16 and FAT32.

On disconnect, the desktop hides the affected letters and blocks new
opens. Open files, mapped images and sections can delay reuse of the
letters. After the last reference closes, the system discards the old
file nodes and cached pages, then releases the partitions and disk.
Each attachment has a distinct identity. A read through an old disk
handle cannot reach replacement media, even on the same controller slot.
An open My Computer window refreshes on insertion and removal.

### Ejecting USB storage

While any USB volume is mounted, the taskbar shows one flash drive icon
beside the network and sound icons. Click it to open My Computer with the
mounted USB volumes highlighted. If several are highlighted, select one
on the device you want to eject.

In My Computer select a USB drive or open a folder on it, then choose
**Eject**. This affects every drive letter on the same USB device. If a
file, running program or mapped section is still in use, close it and try
again. A busy request leaves all the drive letters accessible.

DeadOS checks all mounted volumes, flushes writable filesystems and
retires the attachment before reporting that it is safe to unplug.
The device stays offline until disconnected and reattached. This is
logical removal. The port remains powered. A failed flush can remove
the drive letters without making the data safe. Check the disk before
using it again.

### Experimental USB FAT32 writes

Use disposable test disks only. Disconnect other USB disks before
pressing **W** in the boot menu (kernel argument `usb-fat32-write`).
On standard and development images this enables writes to **all eligible
EHCI and xHCI drives** connected at boot or inserted during that session.
The next normal boot returns to read-only USB access. The driver never
formats a disk.

FAT32 can occupy the whole device or a validated data partition.
Eligible partitions are inactive primary MBR types 0x0B and 0x0C or
Microsoft Basic Data partitions with zero attributes and two consistent
GPT copies. The FAT hidden sector count must equal the partition start.
Each transfer is checked against that partition before translation to a
physical sector. Partition tables are never modified.

MODE SENSE(6) must return a valid unprotected header and SYNCHRONIZE
CACHE(10) must succeed. A drive that refuses either probe can still mount
read-only. A transport error during the probe retires the connection.
The [writable FAT limits](#writable-foreign-volumes-and-paging)
allow up to 2,048 entries per FAT32 volume, counting files and folders
across the entire tree. Mounted FAT32 volumes share the extra capacity.
Unicode long names and nested folders are supported. Each FAT32 file
can contain up to 32 MiB. Saving a replacement requires enough free
space for its entire new contents.

Writable FAT32 accepts Read-only, Hidden and Archive on regular files.
An attribute-only change updates the short directory entry in the parent
without allocating a replacement chain or rewriting the file. Clearing
the last flag writes zero to the FAT attribute byte. System files remain
outside the writable profile.

A disk outside that profile can still mount if it passes read-only
validation. FAT12/16, exFAT and NTFS remain read-only on USB.

WRITE(10) transfers up to 32 sectors on EHCI or 64 sectors on xHCI.
Replacement writes split at gaps in the destination allocation.
The FAT owner flushes the dirty marker before changes and flushes data
and metadata before marking the volume clean. The driver never reissues a write or flush
after an ambiguous result. A failed write or flush retires the disk.
Use Eject or shut down DeadOS with the disk attached before removal.
Unplugging during a save can leave the filesystem dirty or incomplete.

See [USB storage verification](audits/usb-storage.md),
[USB Bulk-Only Transport 1.0](https://www.usb.org/sites/default/files/usbmassbulk_10.pdf)
sections 3 and 5–6 and the
[SCSI Commands Reference Manual](https://www.seagate.com/content/dam/seagate/migrated-assets/staticfiles/support/docs/manual/Interface%20manuals/100293068m.pdf)
sections 3.13, 3.18, 3.24, 3.40, 3.55, 3.57, 3.64 and 5.3.3.

## Desktop display

DeadBoot draws its menu in a conservative mode near 1024 by 768.
At startup it automatically selects a firmware mode using the first
progressive preferred timing in a validated EDID base block when available.
It tries an exact match and then a smaller mode within one percent of
the same aspect ratio. Fallbacks include the current GOP mode, 1366 by
768 when offered and the menu mode. If the switch fails, the loader
restores the working menu mode and continues booting. If it cannot
reacquire a valid framebuffer, it stops with an error.
Zero-timeout fixture images keep the menu mode for reproducible coordinates.

The loader accepts linear 32-bit BGRX or RGBX framebuffers from 640 by 480
through 8192 by 8192. The base and pitch must be four-byte aligned and
the pitch must cover the visible row. BIOS needs the entire surface below
4 GiB. UEFI can also hand off a surface entirely above that boundary
within the low canonical address range. The kernel checks the CPU address
limit, aperture capacity and rounded MMIO overlap with RAM and other claims.
Software drawing remains BGRX. The display owner converts RGBX at the
framebuffer boundary.

**BasicDisplay** keeps the physical firmware mode and its row padding.
A native 1920 by 1200 desktop fits the [software compositor](../user/CONTRACTS.md#desktop-compositor)
and uses a RAM copy to avoid rewriting unchanged pixels. Larger desktops
use direct kernel composition and update damaged areas in place.
Open Display Properties from Start > Settings, then select Settings and
choose a screen resolution. The software scaler can shrink desktops up to
1366 by 768 with bilinear filtering. It enlarges smaller desktops with
nearest-neighbor sampling. Both preserve aspect ratio and center the image.
For example, 1366 by 768 on a 1024 by 768 output occupies 1024 by 576 with
black bars above and below. Physical output still depends on the modes that
the firmware exposes. Matching sizes use one-to-one pixels. Apply starts a
15-second confirmation. Saving a choice requires a writable user profile.

The kernel option `basic-display` disables runtime hardware mode changes.
The fixed path also handles an unmatched adapter, inconsistent mode
registers or a refused larger mapping. If PnP rejects the Bochs or Intel
service configuration before startup, the firmware service can still bind. A
missing or unsafe boot framebuffer cannot provide a graphical desktop.

**Intel Sandy Bridge LVDS** is experimental on the HP EliteBook 8460p
(8086:0126, subsystem 103c:161c, host bridge 8086:0104). The
`intelpanel` service can replace a smaller firmware source with a
1366 by 768 BGRX plane at a 5504-byte pitch. It requires one progressive
pipe already driving the internal panel at 1366 by 768 with its panel
fitter enabled. Startup preserves the backlight duty, panel power, pixel
clock and link training. It cannot bring up an unlit panel or change the timing.
The driver automatically tests [Gen6 desktop copies](#experimental-gen6-desktop-copies)
and [application rendering](#experimental-gen6-application-rendering).

Select either Start entry and choose 1366 by 768 in Display Properties.
**Basic display** skips the Intel probe.

**Experimental EliteBook mirroring** supports one external screen.
Connect a powered monitor to the 8460p's DisplayPort or VGA port. For
HDMI use a compatible DisplayPort-to-HDMI adapter. Apply **1024 by 768**
in Display Properties, then press **Win+P** or click **Settings > Project
(Win+P)**. Repeat to stop. The button appears on the supported Intel boot
configuration. The shortcut reports which output started or why it failed.

The driver requires GPU revision 09, QM67, LVDS on pipe A with the
1024 by 768 firmware surface at a 4096-byte pitch, an active non-spread
reference and an unused second display path. It reads EDID on each start
and requires an established or standard 1024 by 768 timing at 60 Hz.
It checks digital ports B, C and D in order before VGA. Use one cable
at a time. An incompatible responding display can prevent selection of
a later port.

- Native DisplayPort uses a single stream at 1.62 Gbit/s on two lanes.
  An active adapter with a native DP receiver appears as DisplayPort.
- A passive dual-mode adapter uses TMDS. An HDMI vendor block in the
  first CTA extension selects HDMI signaling. Other suitable digital
  displays use DVI-compatible video.
- VGA requires an analog display with separate syncs.

All three paths are video only. Both screens share one desktop. Stop
mirroring before switching to the native panel resolution or exchanging
monitors. Blanking or sleep ends mirroring. Use Win+P again after wake.
Extended desktops, automatic hotplug switching, MST hubs and digital
audio are unsupported. Physical output still needs [verification with
monitors](audits/intel-display.md#elitebook-digital-mirroring).

On the EliteBook, use **Fn+F9** to dim and **Fn+F10** to brighten.
**Win+F9** and **Win+F10** also work from an external keyboard.
**Display Properties > Settings** shows the current level and **Dimmer**
and **Brighter** buttons when the Intel driver detects a running panel
with supported backlight control. Brightness changes immediately in steps
of five percentage points, with limits of 5% and 100%. Cancel does not
undo these changes and DeadOS does not save the level across boots.
Basic display and other adapters omit the controls.

With an active audio output, use **Fn+F6** and **Fn+F7** for volume
and the mute button to toggle mute. The taskbar briefly shows the result
of a volume or brightness key press. See the
[EliteBook key and backlight checks](audits/intel-display.md#elitebook-keys-and-backlight-2026-12-21).

Open **Display Properties > Settings > Advanced** to compare the boot
framebuffer, current output and desktop without restarting. On this Intel
profile, look for a 1366 by 768 output with 5504 bytes per row and a
desktop of the same size. A smaller output with a 1366 by 768 desktop
indicates software scaling. The Intel startup details show the active
pipe, panel dimensions and number of consecutive graphics pages when
available. They describe the initial probe even after a mode change.
If the desktop is inaccessible, **Stop at boot checkpoint** also shows
the probe result and geometry.

On the HP profile, **GGTT test space found** means two reads found
six empty graphics page table slots and an empty slot on each side.
The read-only search skips the first 32 MiB of graphics addresses and
stops at the first candidate or 512 MiB. **GGTT changed on reread** and
**GGTT reads unavailable** stop the search. If there is no suitable gap,
the report distinguishes scattered zeros, nonzero entries with the valid
bit clear, and a fully mapped range. **GGTT repeated mappings** means
the range is fully mapped and at least two neighboring entries refer to
the same page. This does not establish that the driver can reuse it.

The search never reserves memory or enables acceleration. At the boot
checkpoint the [CPU copy check](audits/gears.md#gen6-copy-check) uses a
private table in RAM. If the driver finds no all-zero range, **GGTT
invalid span (CPU only)** means eight non-present entries survived a
second read. The check copies those values to RAM and verifies their
exact restoration, including both guards. No live mapping is claimed.
Without either kind of range the Intel check skips the copy. Regular
desktop boots skip the allocation and copy.

The driver requires a linear primary plane at the aperture base, 32 MiB
of locked graphics memory, a 2 MiB translation table and 1032 consecutive
valid graphics pages starting at the preallocated base. It reads the
existing page table without modifying it during panel setup. Compression, low power
watermarks, sprites, active secondary pipes and unsupported layouts
prevent takeover. A read-only probe failure retains BasicDisplay.
The driver changes the stride, panel fitter window and pipe source
during active scan and checks readback after the next vertical blank.
Other sizes use the original firmware plane. See the
[verification notes](audits/intel-display.md) for test coverage.

**QEMU VirtIO-GPU** uses the VGA-compatible device as the primary display.
To boot a disposable guest without attaching a data disk, run

```sh
qemu-system-x86_64 -machine q35 -m 1G -smp 2 -cdrom target/deados.iso \
  -vga none -device virtio-vga,xres=1024,yres=768 -nic none -serial stdio
```

The `virtiogpu` miniport matches PCI 1af4:1050 class 0300 with the active
firmware aperture at BAR 0. It accepts tightly packed BGRX up to 16 MiB
and reads the modern common and notification capabilities in BAR 2.
The firmware size stays fixed. Desktop scaling follows BasicDisplay.
The basic display and CPU checkpoint entries bypass the driver.

The [Virtio 1.2](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)
PCI transport uses a polled split control queue and direct guest physical
addresses. One pinned color buffer backs a persistent host 2D resource
on scanout zero. Each update transfers and flushes the bounding rectangle
of changed rows, or the full target when scaling. Cursor updates use the
same queue. Completion requires the matching fence. The plain
`virtio-vga` device provides 2D display updates. Hardware cursors and
additional heads are outside this profile.

A rejected startup allocation returns to the firmware plane after reset.
Runtime command failure takes the path offline. Shutdown disables the
scanout, detaches the backing and releases the host resource. After queue
activation the guest can reclaim the queue page and color buffer only
after confirmed reset. See the [guest checks](audits/graphics.md#virtio-gpu-2d-scanout).

**VirtIO-GPU with VirGL** adds triangle rendering for selected OpenGL and
Direct3D 10, 10.1 and 11 draws on x86 and x64. Eligible [OpenGL display
lists](audits/ioquake3.md#immutable-textures-and-display-lists) and
windowed DXGI swaps share the direct scanout and cursor paths. Direct3D
can retain color and depth across submissions and blit the fenced color
to an unobstructed client. DXGI can leave [unrelated desktop damage](audits/d3d11.md#disjoint-desktop-damage)
queued while presenting. WGL still needs a clean desktop at `EndPaint`.
Other fixed-function OpenGL triangles, such as vertex arrays in games,
and GLSL triangles that reduce to a fixed combine use [retained device
frames](../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks). The host
keeps color and depth between swaps. Eligible frames can reach the
display directly. Other swaps read color back for GDI presentation.
The EliteBook's [Intel render engine](#gen6-retained-frames) uses
the same frame interface.
Use QEMU's [GL backend](https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html)
with matching SDL and OpenGL modules and virglrenderer. The following
launches a live guest from the repo root in Linux or Debian WSL.

```sh
sh scripts/virgl.sh target/deados.iso
```

The launcher uses `-device virtio-vga-gl -display sdl,gl=on`. On WSL
with `/dev/dxg` it selects Mesa D3D12 unless `GALLIUM_DRIVER` is set.
Check the host renderer with `GALLIUM_DRIVER=d3d12 glxinfo -B`.
VirGL can also run on a software host renderer. Open **Programs > Gears**
and press **T** to cycle through nearest filtering, linear filtering and
untextured rendering. **M** toggles a 256 by 256 mipmapped texture
and restores the previous mode. Compatible lists share a submission.
For Gears, a vertex shader transforms positions and normals and applies
ambient and directional lighting. Each gear has its own matrix and
material, so rotation can reuse the same device geometry. At the end of
painting, VirGL can copy a fully visible client directly from the color
target to the desktop scanout. Up to two frames with registered
geometry can be in flight. Each slot has a command packet, a descriptor
chain and separate color and depth targets. The second slot adds
128 KiB of guest command storage and 1 MiB of guest color backing.
Its depth target stays on the host.

[Retained frame presentation](audits/d3d11.md#large-retained-windows)
drains those slots before copying the client color. Clients up to
512 by 512 use the second color target. A larger client uses a separate
BGRA image and guest backing reserved on first use. Both dimensions are
bounded by the screen and 2,048 pixels. This costs 3 MiB of guest RAM
on a 1,024 by 768 desktop and at most 16 MiB. The driver keeps the
backing through device reset.

On an idle queue the driver submits a registered draw and its blit
together. An overlapping frame renders offscreen. The scheduler checks each
completion by descriptor and fence, then issues the next blit only
after the older flush completes. A third frame needs one free slot.
Readback, changes to resident resources, 2D updates and shutdown
drain both slots. Registering or releasing a mesh or texture can leave
the published color on the GPU if no paint is staged. Uploads and
buffered draws remain synchronous.

A whole client that needs composition at the end of painting can still
use the captured GPU draw. The driver drains outstanding frames, renders
offscreen and transfers only color into the window. The compositor
handles occlusion by other windows. The application retains the
batch for later OpenGL access to color and depth.

For a [stationary cursor](audits/graphics.md#resident-cursor-points)
over an otherwise unobstructed client, each frame carries clipped
opacity and color masks of at most 21 rows. The driver blits the
client, draws one point per opaque cursor pixel onto the scanout and
flushes once. A dedicated 14,112-byte host vertex buffer holds the
last cursor. Matching masks, placement and screen geometry reuse the
points across frames. WGL draws with inline vertices can fill the
packet, so their blit and cursor draw travel separately. A [plain DXGI
draw](audits/d3d11.md#combined-dxgi-draw-and-blit) fits all three
operations in one packet even at the vertex limit. The scanout flush
still has its own fence.

On a clean desktop, queued keys and [button-free pointer movement](audits/graphics.md#moving-the-cursor-over-a-published-client)
can leave the published color on the GPU. For a move touching the
client, the driver copies the old glyph's box from the latest clean
color target to scanout, draws the new clipped glyph and flushes
their combined bounds. The copy covers at most 21 by 21 pixels.

The [cursor queue](audits/graphics.md#asynchronous-cursor-movement)
holds one GPU operation and one pending destination. The input
handler queues the move without waiting for its fences. Further
moves replace the pending destination while keeping the original
erase box. Returning to the start cancels the pending move.

[Cursor and frame overlap](audits/graphics.md#overlapping-a-frame-with-a-cursor-update)
uses the same two slots. After outstanding frames retire, the cursor
takes the slot of the last published color and keeps it through the
flush. A draw using registered geometry and resident textures can
render into the other slot immediately. Its blit waits for the cursor
flush. A matching full frame carries the latest glyph and replaces
any unsubmitted move for that same client and screen. CPU transfers,
resource changes and shutdown still drain outstanding work.

The desktop updates glyph pixels outside the client with separate
2D transfers on each side so their bounds cannot cross a corner.
These transfers remain synchronous. While a [new paint is staged](audits/graphics.md#cursor-movement-during-a-staged-paint)
for the same owner, window and region, the cursor keeps using the
previously published color. Without a published frame a staged paint
requires 21-pixel clearance at both endpoints to avoid a restore. Shutdown
reports retained input, input barriers, cursor requests, submissions,
retirements, waits, vertex uploads and pixels copied to erase old glyphs.

The driver keeps vertex and index buffers across frames. WGL can
register immutable object geometry and submit its process-owned handle
with updated matrices and lighting. The vertex shader evaluates
[up to eight directional lights](audits/ioquake3.md#directional-lights-on-resident-geometry)
for eligible lists. SoftGL compiles these lists and reuses their
registered draw ranges on subsequent frames. At window destruction
WGL reports list assembly, reuse, skipped vertices, successful
resident readbacks, accepted swaps and object replays. Textures can also stay
registered across filter and wrap changes. WGL saves the sampler
used for each successful swap so switching textures before a full
clear can skip color and depth readback. An untextured swap of lit
object groups can [survive context deletion](audits/graphics.md#retiring-the-last-untextured-swap)
and retire with the window without reading either plane. Ordinary draws
can still use an unpinned geometry range and texture slot. Shutdown counters track
how much geometry and texture data the kernel copies from the process.
Separate counters report device uploads, handle lifetime, lit groups, reuse,
direct presents, full buffered draws, composed draws, published color
restores and readback bytes.
The asynchronous counters report submissions, completed flushes,
submissions with a previous frame outstanding and blocking waits.
Draw waits include separately submitted blits. The optional
[`virgl-profile` kernel feature](audits/graphics.md#virgl-timing-profile)
adds per-stage timing for Gears verification. At shutdown it also
reports [frame submission intervals](audits/graphics.md#timer-driven-frame-submission)
and when the driver observed each previous flush. The measurement
hooks and their storage compile out of ordinary kernels.

To check visible D3D11 presentation, run
`sh scripts/virgl.sh --compare target/deados.iso --dxgi-benchmark`.
The verifier runs three DxDiag trials and checks reports on a temporary
disk against the driver's shutdown counts. A kernel with `virgl-profile`
also reports separate blit and flush waits, direct presents with pending
damage elsewhere, the first failed window check for each fallback
and desktop calls that triggered color restoration.

The miniport negotiates the VirGL feature and checks overlapping
triangles, two transformed and lit groups, changed texture samples and
a pinned mip chain under cache pressure in a private context before
exposing it to WGL. Before binding the display it also submits six
frames, checks cursor ordering and verifies distinct colors in the
two targets. If a probe or
scanout attachment fails, the driver
resets the device and starts a fresh 2D queue.

The driver gives each fenced [VirGL submission](audits/graphics.md#virgl-submission-deadlines)
two seconds. Resource, transfer, scanout and other control requests
keep their one-second deadlines. Before reporting a timeout the driver
checks the used ring again. A timeout alone never releases the packet
or permits reuse of its descriptor chain.

Direct3D 11, Direct3D 12 and [OpenGL compute](audits/ioquake3.md#opengl-compute-dispatch)
can submit [buffer transforms](audits/d3d11.md#virgl2-compute-dispatch)
on x64 and x86. The CPU maps [three-dimensional Direct3D 12 grids](audits/d3d12.md#three-dimensional-compute-on-virgl2)
to the same linear packets. The driver queries the VirGL2 capset on demand.
It needs shader storage, memory barriers and a work group with 256
threads along X. Each dispatch uses a compute sub-context and a private
4 KiB buffer. Every result must carry the current completion sequence.
The driver accepts integer chains and [binary32 addition and multiplication](audits/d3d11.md#virgl2-floating-point-compute).
When the capability is absent the runtime keeps the CPU path.

The first optional format or mipmapped texture request queries the
VirGL v1 capabilities. When texture LOD queries are available, the
[frame shader](audits/d3d12.md#virgl-mip-filtering) can interpolate
between two explicitly selected levels for direct samples and color
modulation. This includes [OpenGL sampler objects](audits/ioquake3.md#sampler-objects)
with a signed LOD bias. The shader clamps the biased level to the
[sampler limits](audits/d3d11.md#sampler-lod-limits) before selecting
the two levels. It uses the [same spatial filter for both samples](audits/d3d11.md#device-minification-and-magnification)
even when the lower level is zero. Native VirGL filters receive the limits
in sampler state.
The Gen6 backend bounds both limits by the last uploaded mip and encodes
them in the sampler's U4.6 fields.
The [sampler border](audits/d3d11.md#sampler-border-colors) uses four
linear RGBA components on VirGL. The Gen6 backend accepts only zero.
Clients check this before recording a draw. Gen6 also rejects a
nonzero border during stream validation before touching the engine.
[Mirror-once addressing](audits/d3d11.md#mirror-once-addressing)
uses the Gen6 normalized sampler and a coordinate limit in the VirGL
fragment shader. Only VirGL supports the linear GL_CLAMP limit.
The [fragment color product](audits/d3d11.md#fragment-color-products)
uses the four texture coordinate components for a second perspective
RGBA input. It accepts no texture, sampler state or fog. VirGL multiplies
both inputs in the fragment shader before blending.
[Two-texture draws](audits/d3d11.md#two-texture-draws) use STRQ as
two UV pairs. With fog disabled, the fog word holds the second handle.
Both handles must belong to the submitting process. VirGL and
[Gen6](audits/d3d11.md#independent-samplers-on-gen6) can bind
[independent samplers](audits/d3d11.md#independent-samplers) with
separate wrap modes, mirror-once axes, filters, biases and mip limits.
VirGL also accepts [different border colors](audits/d3d11.md#independent-addressing-on-two-textures).
Gen6 requires transparent black on both units. Older streams use
the same settings for both units.
[Encoded color textures](audits/d3d11.md#virgl-srgb-sampling) require
R8G8B8A8_SRGB. [BC4 and BC5 sampling](audits/d3d11.md#virgl-bc4-and-bc5-sampling)
in Direct3D 10, 10.1, 11 and [Direct3D 12](audits/d3d12.md#bc4-and-bc5-textures)
shares the [OpenGL RGTC](audits/ioquake3.md#rgtc-textures) decoder.
After CPU decoding the device samples R16G16_UNORM for unsigned data
and R32G32_FLOAT for signed data. The [D3D10 through D3D11](audits/d3d11.md#virgl-r16-and-r32-sampling)
and [D3D12](audits/d3d12.md#r16-and-r32-textures) texture paths also
use those samplers for one or two UNORM16 or binary16 channels and
for single-channel binary32. Both [Direct3D 10 and 11](audits/d3d11.md#virgl-packed-and-rgba16-sampling)
and [Direct3D 12](audits/d3d12.md#packed-and-rgba16-textures) can upload
R16G16B16A16_UNORM, R16G16B16A16_FLOAT, R10G10B10A2_UNORM and
R11G11B10_FLOAT unchanged. A missing sampler format keeps only the
draws that require it in software.
The existing compositor handles occlusion, scaling and the cursor. The
[provider contract](../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks)
and [VirGL verification](audits/graphics.md#virgl-display-lists) describe
the limits and host setup.

**QEMU Standard VGA** requires PCI 1234:1111, class 0300, memory decode,
a matching 32-bit memory BAR0 and an active linear DISPI ID4 or ID5
mode with 32-bit tightly packed rows and zero offsets. The miniport
owns the index and data ports at 0x1ce and 0x1cf. ID5 reports video
memory in 64 KiB units. ID4 uses the number of complete virtual rows at
the boot pitch. When GOP reports an unaligned width but the matching DISPI
adapter reports both widths rounded down to eight pixels, the verified
stride takes precedence even for fixed scanout. A 1366 by 768 desktop
can scale to the verified boot output or an aligned 1360 by 768 mode.
The mapping stops at the largest admitted plane. Device
Manager reports the PCI adapter when the miniport starts.

The table lists physical modes that the Standard VGA driver can program.
It also advertises 1366x768 as a scaled desktop source.

| Mode group | 32-bit modes, subject to available video memory |
| --- | --- |
| Standard and 5:4 | 800x600, 1024x768, 1280x1024 |
| Widescreen | 1280x720, 1280x800, 1360x768, 1440x900, 1600x900, 1920x1080 |

Programming verifies geometry, pitch, enable bits and offsets by readback.
A failed change attempts to restore the previous mode. If that fails too,
the path goes offline and blocks framebuffer access until reprogrammed.
Shutdown attempts to restore the boot mode.

The firmware handoff has no refresh event. [QEMU Standard VGA](https://www.qemu.org/docs/master/specs/standard-vga.html)
exposes the [Bochs DISPI viewport registers](https://github.com/bochs-emu/VGABIOS/blob/master/vgabios/vbe_display_api.txt).
Their offsets can select a different visible region of virtual storage,
but the interface gives no vertical-blank latch or flip completion
guarantee. DeadOS uses immediate CPU copies with a fixed viewport.
It does not poll for retrace, synthesize a refresh rate or promise
tear-free display. Frame statistics use elapsed TSC ticks through CPU
publication. Physical monitor latency is unknown.

See [graphics resource and presentation contracts](../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks)
for software rendering, memory limits and ownership.

### Rendering and the Gears demo

Start **Programs > Gears** or run `glxgears.exe`. Use the arrow keys
to rotate the view, Space to pause or resume, R to reset and Escape to
close. This AMD64 port of the Mesa demo uses WGL and the shared
[software OpenGL subset](../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks).
The title reports successful swaps over five seconds. Display Properties
identifies the display adapter independently of the OpenGL renderer.

### Experimental Gen6 application rendering

Build `target/deados.iso` with `python scripts/build.py --iso`. The live
and installed systems use the same kernel and x64 graphics providers.
Both Start entries try the copy and render engines automatically on
the supported EliteBook 8460p. No graphics flags or DevLink are required.
**A GPU hang during startup can require a power cycle.** Choose **Basic
display** to skip the Intel panel and both engines.

After both engines pass their startup checks, the x64 runtime can
offload selected OpenGL, Direct3D 9, 10, 10.1, 11 and DirectCompute
operations. Supported work runs in software when the driver is absent,
a check fails or an operation cannot use the GPU. The [API limits](../user/CONTRACTS.md#direct3d-10-and-11-devices)
apply on either path. This does not provide complete feature levels.

Use `python -B scripts/verify_gpu_suite.py --standard` to check the
[software fallback](audits/d3d11.md#automatic-graphics-selection) on
virtual VGA. For automated physical checks with the same runtime and a
private agent, use the [paired comparison](DEADCTL.md#standard-runtime-comparison).

Each eligible tile requires synchronous GPU readback. The CPU still
prepares inputs, merges pixels and handles ineligible work. Enabling
the driver can make small draws slower. No application speedup has
been established.

The live Gen6 driver uses the existing guarded global graphics
translation table (GGTT) mappings. After a verified draw by the same
process it compares the relocated 4 KiB state page with the previous
CPU image. Only changed 64-byte lines of vertex, shader, sampler and
texture data need another DMA upload. A change of process, process
exit or rejected submission invalidates reuse. The driver always
refreshes commands, targets, guards and completion data.

The boot checkpoint also constructs an inactive per-process graphics
translation table (PPGTT) in RAM. The kernel reserves virtual addresses
from 512 MiB to 1 GiB with one invalid guard page after each allocation.
Each staged directory includes only the pinned resources for one
submission. The checkpoint checks backing allocation, translation,
ownership and delayed release. It never writes the directory to the
GGTT or enables PPGTT. Enabling translation affects both rendering
and blits and requires coordinated changes to both engines. See
[Intel Sandy Bridge PRM volume 1 part 2, section 2.3](https://cdrdv2-public.intel.com/690968/snb-ihd-os-vol1-part2.pdf#page=8).

### Experimental Gen6 desktop copies

The EliteBook 8460p can use the Intel blitter to
copy large, unscaled BGRX updates to the existing primary plane. The
laptop passed the offscreen pixel check and completed a full 1366 by 768
desktop copy using multiple guarded regions. This path accelerates
the final copy to the display. The blitter alone leaves application
rendering and composition on the CPU. Use the paired [copy comparison](DEADCTL.md#intel-desktop-copy-comparison)
to measure the cost of each path on the same boot.

The driver requires the validated single LVDS plane, GPU revision 09,
PCI memory and bus mastering already enabled, direct DMA, an unused
blitter and disabled render and video rings. It requests GT wake and
checks the acknowledgment, thread state and register FIFO. The driver
assumes exclusive ownership of the upper global GTT after firmware
handoff. Between 256 and 384 MiB, beyond this board's graphics aperture,
it looks for up to 1033 consecutive non-present entries. The range from
384 to 512 MiB belongs to the [frame backend](#gen6-retained-frames). Six setup pages
normally share a region between two untouched guards. If there is no
eight-slot run, three separate four-slot runs can each hold two pages
with their own guards. The pairs hold the ring and batch, the status
and completion pages, and the two pixel surfaces. Each pair starts at
an 8 KiB boundary. The log reports the number scanned, non-present count
and longest aligned span seen, including guards. The search stops early
if a full frame fits. Invalid entries may contain metadata. The driver
checks each selected span twice before writing. The read-only display
survey alone never authorizes writes. A partial mapping before status-page
publication is rolled back only where entries still match the driver's
writes.

The driver pins 1031 pages for the boot. Six pages hold commands,
status, completion and two offscreen test surfaces. It maps up to 1025
additional pages for uploads as space permits. After status-page
publication the mappings stay reserved even if the test fails. The probe
requires the expected ring head, a matching 64-bit completion value, an
idle and disabled engine, and a byte comparison of the source and
destination pages.

When there is no room in the setup region for two more pages, the
driver reuses the two test surfaces after verification and explicitly
flushes the CPU writes. It can also use up to 64 separate gaps, each
providing two or six upload pages between untouched guards. Split
setup uses pairs throughout. With contiguous setup, the driver selects
the group size that offers more full-width native rows per submission. Each strip packs whole rows
of the damaged rectangle into one region. A submission can contain one
copy per region followed by a single completion store. The driver waits
for completion before reusing the regions and makes at most 16 submissions
per update. The CPU copies remaining rows, or all the original damage
on failure.

Display Properties > Settings > Advanced shows **BCS offscreen copy passed**
after that probe and **BCS desktop copy active** after the first completed
desktop transfer. The latter records successful use, not a speed measurement.
A failure replaces the message with the reason. Search the kernel log for
`Gen6 BLT` for the same events. The log also reports the primary mapping
size, additional region count and the first fully fenced desktop repaint
at a new size. Cursor updates, scaling and sparse frames
stay on the CPU. The first failed submission disables further attempts
for the boot. There is no GPU reset or recovery from a hardware hang.
See [verification notes](audits/gears.md).

### Gen6 retained frames

After the desktop copy probe and the render checkpoint pass, the kernel
starts a third client of the GT for
[retained device frames](../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks).
It owns the global GTT from 384 to 512 MiB for the rest of the boot.
Every entry there maps a live frame object or a private scratch page.
Firmware entries in that range are overwritten. The frame backend pins
about 4.6 MiB at boot for its ring, status and scratch pages, shader
programs, three 1 MiB batches and a 1 MiB staging buffer. Each surface
adds a linear BGRA color plane and a Y-tiled 32-bit float depth plane,
and each texture adds its mip chain. Reads and writes of a plane go
through a linear copy sized for the largest plane used so far. The
backend clears the ARB_MODE swizzle bit, so the render engine does not
swizzle bit 6 of Y-tiled addresses.

The [untextured product program](audits/d3d11.md#fragment-color-products)
interpolates eight components with PLN and multiplies the two sets of
four before the render target write. It issues no sampler requests.
The [two-texture programs](audits/d3d11.md#two-texture-draws) use
[samplers zero and one](audits/d3d11.md#independent-samplers-on-gen6)
with binding table entries one and two. The render target occupies
entry zero. The page-aligned program allocation is 28 KiB.
Physical Gen6 validation of these programs is pending.

The render ring stays enabled only while frames use it. A submission
takes the ring. Before any desktop copy or tile render, the display
waits for the submitted frames, stops the ring and restores the ring
start, head, tail and status page registers that the other render user
left. Each call holds forcewake only while it runs. A timeout or page
fault disables frames for the boot, and clients return to the CPU.
There is no GPU reset.

A present copies a surface's color plane into the panel plane at GTT 0
and into a private linear copy, with one nearest-sampled triangle each,
queued behind the frame's draws without waiting. The panel plane must
be the copy engine's verified BGRX plane with an unscaled desktop. The
desktop reads the private copy when it needs the client's pixels back,
because reading the aperture would be uncached. The copy grows to the
largest presented size and stays pinned for the boot. At 1366 by 768 the
two copies took about 6 ms of render-engine time in the Linux lab, where
the GT ran at 650 MHz of its 1300 MHz limit. DeadOS does not program the
GT frequency.

The pixel shader writes render targets with SENDC, which waits for the
pixel scoreboard. With SEND, later threads could overwrite pixels before
earlier overlapping primitives on the HD 3000.
Search the kernel log for `Intel frames`. The backend passed
[with i915 unbound under Linux](audits/graphics.md#intel-retained-frames-in-the-linux-lab-2026-12-19)
on the EliteBook, and ioquake3's OpenGL 1 renderer ran on it under
DeadOS there.

### Gen6 3D boot diagnostic

**Stop at boot checkpoint** runs the [offscreen render test](audits/gears.md#render-ring-checkpoint-2026-12-16)
with a private register model and ordinary RAM. It checks three draws
of an overlapping triangle pair, including completion and shutdown.
It then injects a wrong far color into one batch, checks rejection and
verifies a new draw with the same simulated registers and memory.
The [64×64 checkpoint](audits/gears.md#single-submission-mesh-replay-2026-12-16)
then reuses the allocation for two full frames with one submission each.
Its 16-page model uses four pages each for linear color and Y-tiled depth,
with a separate guard page after each target.
This entry can run on standard VGA. It does not activate the Intel
render engine or change the desktop OpenGL provider.

The **experimental physical test** [passed on the EliteBook 8460p](audits/gears.md#physical-render-result-2026-12-16)
with the Intel HD Graphics 3000 on a BIOS boot. Both Start entries now
attempt the test automatically on eligible hardware. **Basic display**
bypasses both engines. A separate Linux test uses the
[i915 offscreen test](audits/gears.md#sandy-bridge-offscreen-3d-checkpoint-2026-12-16).

On the supported EliteBook profile the offscreen copy must pass first.
The render ring must be disabled and idle with zero head, tail and base.
On this exclusive boot path the initial status page register may be zero
or a stable, page-aligned address outside the documented 512 MiB global
range. The driver never translates that old address. An in-range nonzero
address, reserved bits or a changing value blocks takeover. After programming
the private status page, ownership checks require its exact address.
Both the original ten-page layout and the
[sixteen-page layout](audits/gears.md#physical-single-submission-mesh-2026-12-16)
passed on the EliteBook. The driver searches
for two five-page ranges and three pairs between 256 and 384 MiB. Each range
also requires a non-present page on each side. The two large ranges
hold color and depth with one mapped guard page each. The driver checks
the unused three pages of each surface for stray writes on smaller draws.
If space is insufficient before any mappings are written, it looks for
five guarded pairs and maps only the first ten pages. That boot can
still run the 32×32 tests. It never switches layouts after installation.
It draws only to private targets. Search
the kernel log for `Gen6 RCS` to see the last scene staged or verified.
The `initial` lines record the ring, parser and fault registers before
the first render mapping. On failure, `install` or `run` shows their
state after the attempt. A verified scene reports red, green and
background pixel counts. A readback mismatch gives the first failed
check in hexadecimal after the engine has stopped and flushed.
After all three pass, the copy driver can present the desktop. A render
failure disables accelerated presentation for the boot. The DMA pool
retains published pages even if the driver cannot confirm shutdown.
There is no GPU reset.

The [runtime diagnostic](DEADCTL.md#intel-offscreen-rendering)
[passed between desktop copies on the EliteBook](audits/gears.md#physical-runtime-rendering-2026-12-16).
The current driver pins sixteen device pages and a separate sixteen-page
CPU staging area, including on a tile-only boot.
It serializes individual render submissions with the existing desktop
copy owner. Each request requires the idle, disabled ring, the same
mappings and the previous scene's final completion marker. On a later
wake the 8460p can report both ring offsets at zero. The driver accepts
that pair or the previously retired end position. The pair must remain
stable through staging. It then uses a new generation in both halves of
all four completion markers. It leaves the hardware status page untouched and
never republishes the ring base. An uncertain transaction retires both
engines. The desktop then continues using software copies.

One specific runtime batch failure can leave both engines available.
Every wrong pixel must show the first covering far face where a near
face should have won. The depth histogram must contain only known
values, with unchanged background coverage and at most one lost near
sample per bad pixel. The driver also checks input bytes, completion
markers, padding, guards, ring shutdown, mappings, ownership and
forcewake release. It discards the frame and consumes its sequence.
It never retries the draw or returns its pixels. The next request must
pass the ordinary ownership and previous-fence checks. Physical testing
of this exception is pending.

The [local triangle window](DEADCTL.md#intel-offscreen-rendering)
[passed on the EliteBook](audits/gears.md#physical-windowed-rendering-2026-12-16).
It changes the near triangle's three XY positions between draws. The kernel
keeps the depth values, colors, far triangle, shader programs and 32 by 32
targets fixed. It checks every returned pixel before copying RGB to
the application. Window scaling and painting use the CPU and GDI.

The [mesh diagnostic](DEADCTL.md#intel-offscreen-rendering) uses
the near triangle's red samples to determine which pixels each face
covers. It submits one tile per face and combines the results in an
88 by 88 drawable. The CPU computes lighting, tests depth across
faces and enlarges the image fourfold. The GPU still uses 32 by 32
targets. See the [physical mesh check](audits/gears.md#physical-mesh-rendering-2026-12-16).

The experimental [batch mode](DEADCTL.md#intel-offscreen-rendering)
reuses the same color and depth pages for four quadrants of a 64 by 64
canvas. Each submission contains up to 20 flat triangles, with a
kernel-generated constant color program per face. The application
computes lighting and assigns front and back faces of the convex solid
to two depth layers. The GPU clips against the tile, tests depth and
writes colors. General per-vertex depth and hardware WGL contexts
remain unsupported. Batch submission requires a development boot.
The paired host can send one tile at a time through the foreground
agent with local screen opt-in.

The [visible-face test](DEADCTL.md#full-rotation) selects faces on the
CPU before submitting each quadrant. The [EliteBook readback](audits/gears.md#elitebook-visible-tile-readback-2026-12-16)
and the [live window](audits/gears.md#elitebook-visible-mesh-window-2026-12-16)
matched SoftGL for the full rotation of the closed mesh. The selected
triangles in this test cover disjoint pixel centers. Unfiltered batches
with overlapping layers remain experimental.

The [x64 graphics runtime](audits/d3d11.md#signed-raster-tiles)
can also submit one clipped triangle per 64 by 64 tile. The kernel
snapshots three signed 24.8 XY pairs from the canvas record, rejects
coordinates beyond 4096 pixels in either direction and requires
positive area. It supplies the depth, color, shader, drawing rectangle
and all addresses. The driver checks the output against integer edge
equations at half-integer sample centers before returning any pixels.
This path requires the full sixteen-page layout. Hardware validation
of off-tile coordinates and exact edge ties remains pending.

A [fixed SIMD16 pixel program](audits/d3d11.md#affine-rgb-shading)
uses the same tile geometry and one render target. It expands the WM
subspan coordinates and computes RGB from nine validated coefficients.
The fourth byte distinguishes covered samples from the diagnostic clear
color. The private service checks every BGRA value before copying the
result. This program still awaits physical Gen6 testing.

The [nearest texture program](audits/d3d11.md#nearest-texture-sampling)
uses one sampler and one extra binding table entry. The state page
holds a private linear 16 by 16 BGRA8 copy with a 64-byte row pitch.
The command stream invalidates the texture cache on each such draw.
Both graphics and integer programs use normalized 2D coordinates.
The driver divides the U and V planes by 16 before interpolation.
The upload and sampler state reuse space reserved for additional
faces in flat batches, so textured submissions have one face.
The [bilinear mode](audits/d3d11.md#bilinear-texture-filtering)
uses the same program and bindings with linear minification,
magnification and rounded U and V addresses. The driver validates
each sample against the four surrounding texels using integer
weights and a single final rounding step. Physical sampler precision
and cache behavior remain unverified.

The [RGBA variant](audits/d3d11.md#texture-alpha-and-coverage)
also writes the sampler response in registers 18 and 19 to the fourth
render target channel. The driver checks all four channels and the
depth histogram before copying the snapshot. It publishes a separate
coverage bitmap. Samples matching the clear value use the original
triangle's top-left rule to resolve whether they are covered.

The [perspective program](audits/d3d11.md#perspective-correct-sampling)
interpolates U/W, V/W and 1/W in registers 20 through 25. Two
eight-lane reciprocal instructions produce W in registers 26 and
27. Two sixteen-lane multiplies supply normalized coordinates for
nearest or [bilinear sampling](audits/d3d11.md#perspective-correct-bilinear-filtering).
The linear sampler sets both spatial filters and selects U and V
rounding in sampler state. The driver checks each result using
integer division of the original planes and, for linear reads,
four weighted texels per channel. Physical reciprocal and sampler
precision remain unverified.

[Mip generation](audits/d3d11.md#automatic-mip-generation) reuses the
affine bilinear program. A 16 by 16 texture supplies up to 64 averages
at even pixel coordinates inside a single triangle. No new GPU command
or additional kernel allocation is required. The CPU adjusts halfway
values for the Direct3D 10/11 rounding convention.

[S3TC and DXT textures](audits/d3d11.md#compressed-texture-inputs)
use the RGBA sampler after CPU decoding. The diagnostic tracks
point sampling at the base of each view separately for OpenGL, D3D9
and the [D3D10/11 provider](audits/d3d11.md#dxgi-block-compression).
The compute results distinguish BC loads from ordinary RGBA loads.
These paths upload decoded texel windows to Gen6.

For [sRGB textures](audits/d3d11.md#srgb-texture-views), OpenGL,
[Direct3D 9](audits/d3d11.md#direct3d-9-srgb), Direct3D 10/11
point sampling and compute loads retain encoded bytes
through readback. The CPU converts each result to linear light before
mip interpolation or blending. Spatial filtering and mip generation
for typed sRGB levels run on the CPU so each tap is decoded before
averaging. D3D9 uses an independent sampler state and keeps mip
generation separate from sampling. The diagnostic counts sRGB point
sampling separately for GL windows, [GL framebuffers](audits/d3d11.md#opengl-srgb-framebuffers),
D3D9 and D3D10/11. OpenGL sRGB targets can consume point samples
without an intermediate linear byte conversion. Affine color and
bilinear readbacks lack the precision required for those targets,
so their color calculations stay on the CPU.

[Compute image loads](audits/d3d11.md#directcompute-image-inputs)
reuse the affine nearest sampler with unit gradients and a half-texel
offset. The top-left 16 by 16 region of a 64 by 64 result holds
all source lanes. The provider verifies coverage even for texels
whose value equals the clear color.

The [integer compute path](audits/d3d11.md#integer-compute-tiles)
uses the same private render ring. A single input uses R32_UINT.
[Paired inputs](audits/d3d11.md#paired-vector-compute) use a 16 by 16
R32G32_UINT surface with a 128-byte row pitch. Its interleaved words
occupy the last 2 KiB of the state page. The sampler returns the two
components in registers 12 through 15. The target stays R32_UINT.
A fixed triangle covers a 16 by 16 block. The pixel shader
reconstructs the global thread index from the pixel coordinates and a
validated base. It uses two partial products to retain all 32 low bits
of integer multiplication. The kernel checks all 4096 words, including
the extra covered pixels and untouched clear region.

[Binary32 compute](audits/d3d11.md#binary32-compute-tiles) reuses both
integer surface layouts as bit-preserving transport. SIMD16 ADD and
MUL interpret registers 12 through 15 as floats. A fixed move copies
the accumulator bits to the integer render target. The kernel checks
each chain before submission and verifies the returned words with
integer arithmetic, including round-to-nearest-even at each step.
The same requests implement [fragment arithmetic](audits/d3d11.md#fragment-arithmetic)
on covered texture samples. The renderer gathers the values and returns
them to the engine in separate submissions for red, green, blue and
alpha. Sampling and arithmetic share a completion sequence.
The diagnostic reports paired texture reads and arithmetic separately
for GL framebuffers, [D3D9](audits/d3d11.md#direct3d-9-two-sampler-shaders)
and the shared D3D10/11 pipeline.
The [EliteBook comparison](audits/d3d11.md#elitebook-two-sampler-shader-readback)
verified two affine nearest RGBA reads and paired floating-point
multiply and add on Gen6. The [DirectCompute test](audits/d3d11.md#elitebook-directcompute-dispatch)
also verified integer, raw, scalar and paired binary32 requests through
the installed D3D11 diagnostic runtime. The CPU gathers inputs and
scatters results. The GPU executes eligible arithmetic. The input
modifier test used the updated compiler linked into the benchmark.
[Two-stage compute](audits/d3d11.md#independent-compute-inputs) uses
the same kernels. The CPU passes the active words from a scalar result
to the second column of the paired request without converting them.
[Two-dimensional dispatches](audits/d3d11.md#two-dimensional-compute-dispatches)
use the same 256-lane packets. The CPU converts thread coordinates to
buffer offsets and stages output until all components have completed.
For [shared memory](audits/d3d11.md#thread-groups-and-shared-memory)
the CPU resolves which thread wrote each value before the barrier
and gathers its inputs. The GPU executes the resulting arithmetic
without a hardware barrier or a change to the kernel interface.
The [DxDiag scene](audits/d3d11.md#elitebook-graphics-profiles) also
completed raster requests through the installed D3D9, D3D10, D3D10.1,
D3D11 and OpenGL providers on the EliteBook. The
[texture check](audits/d3d11.md#elitebook-texture-filters-and-channel-selection)
exercises nearest and bilinear sampling in the installed OpenGL
runtime, then runs the newer shader compilers in the benchmark.
The [packed depth-stencil draw](audits/ioquake3.md#depth-and-stencil-renderbuffers)
uses two Intel sampler requests. The CPU handles shader discard,
stencil operations, depth comparison and output storage.
The [depth readback test](audits/ioquake3.md#gen6-depth-texture-reads)
uses the same point sampler to transport binary32 depth. The CPU
performs shadow comparisons after the GPU fetch.
[Independent texture weights](audits/d3d11.md#independent-texture-weights-on-gen6)
use a scalar request followed by a paired request for each channel.
These results apply to the experimental runtime and the tested draws only.

## Intel HD Audio playback

The AMD64 boot driver supports a single polled analog output at 48 kHz,
16-bit stereo. It serves Beep, MessageBeep and a single
[WASAPI render client](../user/CONTRACTS.md#wasapi-rendering).
One [microphone stream](#built-in-microphone) can run alongside playback.
HDMI and mixing are unsupported.

| Controller and PCI subsystem | Codec profile |
| --- | --- |
| HP EliteBook 8460p, 8086:1c20 and 103c:161c | Experimental IDT 92HD81B1X5, codec 111d:7605 at address 0 with subsystem 103c:3587 |
| QEMU intel-hda or ich9-intel-hda, 1af4:1100 | Direct analog stereo output, short connection list |

The HP profile prepares both the speaker path (DAC 0x13 to pin 0x0d)
and headphone path (DAC 0x14 to pin 0x0b) for the same stereo stream.
Both paths must pass the connection, format and pin checks. The driver
enables the external amplifier where advertised. It reads headphone
presence at startup and every 100 ms while the desktop is running.
On a change it disables the old output, verifies that it is off and
enables the new one without restarting the stream. A failed sense or
pin operation stops playback and disables the endpoint until reboot.
The wiring was inspected under Linux. DeadOS playback and physical jack
changes on the laptop remain unverified.

Right-click the taskbar speaker and select **Test speakers** or
**Test headphones**. The test plays a low tone on the left followed by
a higher tone on the right. It uses the current master level. The option
is disabled when muted, at zero volume or while a program owns the stream.
Reopen the menu after changing the jack to see the current output.

The driver requires a decoded, aligned 16 KiB BAR0, idle DMA engines,
inactive firmware MSI/MSI-X, 256-entry command and response rings and
a dedicated output stream. It polls the response ring with interrupt
delivery disabled. The two-entry buffer descriptor list addresses two
seconds of interleaved audio in pinned low memory. The PCM queue holds
up to one second. The kernel captures user packets outside the descriptor
list, polls link position, clears consumed frames and halts on drain.
A service gap of one second invalidates a running stream. A delay of a
full revolution can replay stale audio before the driver detects the gap.
Controller shutdown stops DMA and disables PCI bus mastering.

After building the regular ISO, run `python3 scripts/verify_hda.py`
from the repository root in WSL. It creates a separate test ISO under
`target` and checks captured PCM and shutdown without attaching a disk.
The verification boot option `verify-hda` plays two short tones and
halts. Ordinary boot does not play a test tone.
For the [desktop sound test](audits/audio.md), run
`python3 scripts/verify_hda.py --desktop target/deados.iso --kvm`.

The separate user probe `user/tests/modules/audio_services.rs` defaults to
silent packets. Pass `p` for native 48 kHz stereo PCM or `r` for 44.1 kHz
PCM with conversion. Both swap channels after one second. Pass `s` for
silent 44.1 kHz packets. Check a 48 kHz stereo QEMU capture with
`python scripts/verify_hda.py --render capture.wav`.

See the [Intel High Definition Audio specification, revision 1.0a](https://www.intel.fr/content/dam/www/public/us/en/documents/product-specifications/high-definition-audio-specification.pdf),
sections 3, 4 and 7 for controller registers, stream descriptors and codec verbs.

### Built-in microphone

The EliteBook 8460p profile uses the fixed internal microphone on IDT pin
0x11, input four of selector 0x17 and ADC 0x15. It verifies the widget
types, connections, amplifier ranges and PCM capabilities before offering
a [WASAPI capture endpoint](../user/CONTRACTS.md#wasapi-capture).
Gain settings follow the observed internal microphone boost and capture
levels. The external microphone jack is not selected. This hardware route
is experimental. QEMU can instead use a direct stereo input with
`hda-micro`. An output-only codec continues to support playback.

An application starts recording through WASAPI. A red light appears on the
taskbar speaker during capture. Right-click it to see **Microphone in use**.
The volume slider and mute control apply to playback only. The indicator
reports activity and does not prompt for permission.

Input uses its own stream descriptor, converter tag and two-second pinned
DMA ring. The driver allows for the controller FIFO before copying complete
10 ms packets to a separate bounded queue. No user pointer reaches DMA.
The kernel withdraws the stream on a controller fault, a stalled cursor or
a one-second service gap. Stop disconnects the ADC and gates the EliteBook
pin. Closing the owner or exiting the process also clears buffered samples.
See the [capture checks](audits/audio.md#microphone-capture).

## Experimental ARM64 boot

The optional ARM64 ELF target brings up the first CPU on QEMU `virt` with
secure and virtualization modes disabled. It requires an EL1, MMU-off
entry and firmware-generated version-17-compatible flattened device tree
at the start of RAM. It discovers one RAM bank (below 4 GiB), one direct
PL011 serial controller and its fixed clock rather than using PC firmware
or x86 port I/O. The tree is bounded to 2 MiB. Separate reserved-memory
nodes, initrds, translated serial buses and multiple banks/controllers
are not admitted by this bootstrap. Firmware reservation records and
the retained DTB and kernel image are excluded from the shared allocator.

Build from the repository root in PowerShell:

```powershell
rustup target add aarch64-unknown-none
cargo build -p deados-kernel --release --locked --offline --target aarch64-unknown-none --bin deados-kernel
```

From WSL (with the host package `qemu-system-arm` installed):

```sh
qemu-system-aarch64 -machine virt,secure=off,virtualization=off \
  -cpu cortex-a57 -m 256M -smp 1 -nographic -nodefaults -serial stdio \
  -kernel target/aarch64-unknown-none/release/deados-kernel
```

Success is the serial checkpoint `arm64 early boot PASS; executive unavailable`
after a real physical page allocation, write/read and release. The CPU
then parks; terminate the emulator with Ctrl+C. This is not an ARM64 desktop
or Raspberry Pi image. ARM64 page tables, exception vectors, timer/GIC,
SMP, runtime drivers, user-mode execution and Pi firmware/board support
remain unimplemented. The standard AMD64 ISO is unchanged as the distribution
format.

Interface references: [QEMU virt boot contract](https://www.qemu.org/docs/master/system/arm/virt.html#hardware-configuration-information-for-bare-metal-programming),
[Devicetree Specification, flattened format](https://devicetree-specification.readthedocs.io/en/stable/flattened-format.html),
[Arm DDI 0183G (PL011)](https://support.arm.com/documentation/ddi0183/g/).

## Experimental RISC-V boot

The optional RISC-V target starts every hart on QEMU `virt`, mounts a volume
from a VirtIO disk and runs test threads on all harts. It covers steps 1, 3 and
4 of the [RISC-V plan](RISCV.md). No board has run it yet.

The firmware must start one hart in S-mode with paging off, the hart number
in `a0` and the address of a version-17-compatible device tree in `a1`. The
image can be loaded at any 2 MiB boundary in RAM and always runs at the same
high address. It starts with the RISC-V boot image header, so U-Boot's `booti`
should accept the flat form. The header gives the memory the image needs from
its load address, about 21 MiB. The device tree must lie outside it.

Memory comes only from the device tree:

- Every enabled bank below 64 GiB is used, up to 64 banks and reservations in
  total.
- The kernel, the device tree, page zero, header reservations and
  `/reserved-memory` nodes with an address are excluded. A disabled
  reservation is still excluded.
- An initrd is not used, and its memory counts as free.

The processor must support Sv39 paging. The upper half of the address space
belongs to the kernel and is the same in every address space:

| Address | Contents | Access |
| --- | --- | --- |
| `0xffffffc000000000` | Usable RAM below 64 GiB, by physical address | Read and write. The device tree is read-only. |
| `0xffffffff00000000` | Stacks of every hart but the first | Read and write |
| `0xffffffff40000000` | Device registers | Read and write |
| `0xffffffff80000000` | Kernel image | Code: read and run. Constants: read. Data and stack: read and write. |

Reserved memory, the kernel's own RAM and a guard page below the stack have no
address in the first range. The boot log lists the reservations. The other
stacks have guard pages too. User addresses range from `0x10000` through
`0x3ffffeffff`.

The kernel uses up to 16 of the enabled harts in the device tree and starts them
through the firmware's hart state calls (SBI HSM). Each needs about 1 MiB of RAM
for its stacks. The others go on without a hart that does not start within a
second.

The timer uses the hart's own deadline register (Sstc) if the firmware has
enabled it. Otherwise it uses the firmware's timer call. Its rate comes from
`timebase-frequency` in the device tree, which is required.

The console is the 16550 UART that `/chosen` names, directly or through an
alias, or the first supported one if none is named. Buses with translated
addresses and 32-bit registers are supported. Line settings stay as the
firmware left them. If there is no usable UART, output goes to the firmware
(SBI) console. The first two lines and all boot failures always go there.

Disks are found through the first PCI Express host bridge that the device tree
describes as `pci-host-ecam-generic`, if it is cache coherent. The kernel gives
the devices on its first bus their addresses, because no firmware has. Devices
behind further bridges stay off. The one driver so far is the
AMD64 kernel's for VirtIO disks. It needs the bridge's port window and QEMU's
default `virtio-blk-pci`, not `disable-legacy=on`. The kernel mounts the
first FAT partition that it finds on an MBR or GPT disk. A disk without a
partition table is ignored. Without a disk, the boot continues.

The volume is only read, unless the kernel command line contains
`verify-storage`. The boot then creates a file of 300 KB, mounts the volume
again, compares the file, removes it and mounts the volume once more. Use this
option only with a disk made for testing.

The option `run=NAME ARGUMENTS` runs a native program from the volume's root
directory. It takes the rest of the command line, or the part up to the next
`run=`, so other options come first. The kernel loads the program, `ntdll.dll`
and the DLLs that they import, and logs the exit status or the reason for a
refusal. The boot continues when the program has ended. Only programs made for
this stage work: they need an `ntdll.dll` with `DeadosProcessStart`. x86 and x64
programs are refused. See the [plan](RISCV.md#step-5-first-native-program) for
the interface and its limits.

Build from the repository root in PowerShell:

```powershell
rustup target add riscv64imac-unknown-none-elf
cargo build -p deados-kernel --release --locked --offline --target riscv64imac-unknown-none-elf --bin deados-kernel
```

Run it with QEMU's bundled OpenSBI firmware:

```sh
qemu-system-riscv64 -machine virt -m 256M -smp 4 -nographic \
  -nodefaults -serial stdio \
  -kernel target/riscv64imac-unknown-none-elf/release/deados-kernel
```

Add `-drive if=none,id=disk,file=test.raw,format=raw` and
`-device virtio-blk-pci,drive=disk` for a disk, and `-append verify-storage` to
test writing. `python scripts/verify_riscv.py --qemu PATH` makes such a disk,
builds test programs and boots 20 combinations of harts, memory, processor
features, devices and programs. The programs need
`rustup target add riscv64gc-unknown-none-elf` and a processor with vector
registers, for example `-cpu rv64,v=true,vlen=256`.

Boot loaders on boards need the flat image. QEMU accepts it too. The
toolchain includes the tool that writes it:

```powershell
$tools = "$(rustc --print sysroot)/lib/rustlib/x86_64-pc-windows-msvc/bin"
& "$tools/rust-objcopy.exe" -O binary target/riscv64imac-unknown-none-elf/release/deados-kernel target/deados-riscv64.img
```

Success is the serial checkpoint `riscv64 early boot PASS; executive
unavailable`. Before it, the kernel:

- allocates, writes, reads and releases a page in each RAM bank
- causes faults on purpose, including a stack overflow, and compares the
  reported cause and addresses
- activates a user address space and compares what each page protection allows
- overflows the stack of every other hart
- takes 100 timer interrupts at 1 kHz on every hart. `missed` counts ticks that
  came too late, which is normal in an emulator.
- reads the largest file of up to 1 MiB on the volume
- runs 54 user threads in three processes on all harts, with the scheduler,
  dispatcher objects, address spaces and memory accounting of the AMD64 kernel.
  They check mutexes, events, timeouts, preemption, file reads, new and shared
  pages, floating-point and vector registers, and changes of page protection
  while other harts use the page.

These threads use services made for this check, not NT system calls. `at_once`
is the largest number of harts that handled traps from user code at the same
time.

The harts then park. A refused boot prints its reason. Any other trap prints
its cause and all registers, then stops every hart. The NT system call layer,
device interrupts and drivers other than the VirtIO disk are not implemented.

Interface references: [RISC-V boot requirements](https://docs.kernel.org/arch/riscv/boot.html),
[boot image header](https://docs.kernel.org/arch/riscv/boot-image-header.html),
[Supervisor Binary Interface](https://github.com/riscv-non-isa/riscv-sbi-doc),
[privileged architecture](https://github.com/riscv/riscv-isa-manual),
[generic PCI host binding](https://www.kernel.org/doc/Documentation/devicetree/bindings/pci/host-generic-pci.yaml),
[Devicetree Specification](https://devicetree-specification.readthedocs.io/en/stable/).

## AMD64 address translation and 32-bit execution

The kernel image, physical-memory window and high MMIO aperture share
supervisor slots in the upper half of the address space. The boot CPU
retires its low identity map after loading its permanent GDT. Secondary
CPUs use a startup root that identity-maps only the selected SIPI pages
and switch to the kernel root after installing their descriptors.

The bootstrap mapping covers the low 4 GiB. Before starting secondary
processors the kernel extends the supervisor window to usable RAM at
physical addresses below the smaller of 64 GiB and the CPU address limit.
Only complete, aligned 2 MiB spans of free high RAM are mapped. Firmware
holes, reserved pages, retained objects and partial high spans stay out
of the allocator. Device apertures above 4 GiB remain separate. The
[high RAM check](audits/deadboot.md#amd64-high-ram) exercises the same
mapping in the desktop and compositor.

Usable memory is the managed RAM total. Available memory counts free
pages and excludes the kernel, boot files and other allocated pages.
These figures can be lower than the installed DIMM capacity. Boot objects,
the secondary CPU startup root and device DMA buffers still use low
addresses. Per-process mapping limits are independent of total RAM.

The explicit `verify-compat32` boot profile uses a separate inactive
four-level page-table root with the ordinary I386 user layout. The
shared executive mapping owner allocates noncontiguous table/data/metadata
frames on demand, and the reservation and image-loader policies share the
same layout. General reservations can use 0x10000 through 0x7ffdffff;
the 64 KiB unit at 0x7ffe0000 holds the read-only system facts page. The permanent GDT
holds the NT KGDT64 compatibility code (0x23) and data (0x2b) selectors; a
private interrupt-return gate is installed solely for this stopped-BSP
verification, before AP/device startup. The verifier restores the boot CR3
and IDT on return. The import-free PE32 passes through the shared
PE image-admission and binding path, and its machine identity survives
construction. The executable's stack reserve and commit are distinct.
The probe checks the actual return value and CS/SS/ESP, protection and stack
guard faults, a read-only shared page with a fixture marker, demand-zero
commit/materialization, protection changes, unmapping, and retirement of all
owned frames. Native AMD64 user addresses range from 0x10000 through
0x7ffffffeffff with the same shared-data unit reserved.

The same shared normalized process-parameter planner now supports four-byte
pointer slots. The initial x86 PEB and two-page TEB allocation contain the
selected image, process-parameter, stack, self, client identity, version and
LastError fields. The boot lane installs a bounded DPL3 FS data descriptor
with the current TEB base, restores the kernel's original FS selector and MSR
base on every return, and clears the temporary descriptor. Two explicit
user transitions with distinct TEBs and stacks share one PEB and independently
retain LastError; these are not scheduled threads. IDs in this diagnostic
are fixture-local. The reference NT version fields come from the guest's
authored registry, not from the Windows test host.

To repeat the check, build the normal ISO first (`python scripts/build.py
--iso`), then compile the authored freestanding I386 fixture in PowerShell:

```powershell
$sysroot = rustc --print sysroot
$linker = Join-Path $sysroot 'lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe'
rustc --edition 2024 --target i686-pc-windows-msvc --cfg large_image `
  -C panic=abort -C opt-level=2 -C lto=fat -C codegen-units=1 `
  -C "linker=$linker" `
  -C link-arg=/entry:start -C link-arg=/nodefaultlib `
  -C link-arg=/subsystem:windows -C link-arg=/base:0x51000000 `
  -C link-arg=/stack:16384,16384 user/tests/modules/compat32_startup_probe.rs `
  -o target/compat32-startup-probe.exe
```

From WSL at the repository root, with a fresh output path:

```sh
python3 scripts/image.py . --output target/compat32-verification.iso \
  --compat32-fixture target/compat32-startup-probe.exe
qemu-system-x86_64 -machine pc -m 256M -smp 1 -display none \
  -serial stdio -monitor none -no-reboot -nic none \
  -device isa-debug-exit,iobase=0xf4,iosize=4 \
  -cdrom target/compat32-verification.iso -boot order=d
```

The fixture is mapped at 0x50000000 (not its preferred base) and reads its
distant data pages, FS-relative fields and normalized UTF-16 startup data
before returning 42. The same import-free binary can run under Windows WoW64
with the argument `-compat32-startup` and environment variables
`DEADOS_COMPAT32=probe` and `DEADOS_COMPAT32_BUILD` set to the reference
Windows build number. It reports 42 for all 14 checks, or a failure mask
with bit 28 set. The test also checks a low private
reservation using the actual detached/stopped-root memory APIs. Expect the
serial checkpoints `compat32 FS-backed startup` and
`compat32 separate TEBs` (including boot_fs_restored=true and
last_error_isolated=true), plus
`compat32 shared address space` with stack_guard=true, system_data=true and
commit_materialize_protect_unmap=true, plus
`compat32 PE32 return=42 ring3=true`, denied protection checks,
`frames_retired=true` and QEMU exit 33. The production ISO excludes the fixture, and normal
boot never installs the private return gate. See the ordinary 32-bit process
profile in [user/CONTRACTS.md](../user/CONTRACTS.md) for runtime support and limits.

Reference: [Intel 64 and IA-32 SDM](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html),
volumes 1 and 3A (IA-32e compatibility mode, interrupt gates, segment
descriptors and paging). ABI references:
[PEB](https://learn.microsoft.com/windows/win32/api/winternl/ns-winternl-peb),
[TEB](https://learn.microsoft.com/windows/win32/api/winternl/ns-winternl-teb),
[RTL_USER_PROCESS_PARAMETERS](https://learn.microsoft.com/windows/win32/api/winternl/ns-winternl-rtl_user_process_parameters)
and the selected compatible x86 declarations referenced in the
[Wine notices](../licenses/wine/NOTICE.md).

## Hardware abstraction and device inventory

The boot hardware owner validates the checksummed ACPI MCFG table and
maps each admitted PCI Express enhanced configuration access (ECAM)
allocation. An allocation base is bus-zero-relative even for nonzero
start bus numbers; the admitted mapped range covers only the reported
bus interval. Segment groups and nonoverlapping ranges in one segment
are kept distinct. Malformed lengths, reserved bytes, conflicting bus
ranges, overlapping physical windows and mappings that intersect RAM,
firmware tables or the framebuffer are refused. The current ACPI firmware
table reader itself requires table bytes below 4 GiB; ECAM apertures may
be above that boundary. Uncovered segment-zero functions and systems
without an admitted MCFG window use conventional configuration mechanism 1.

One inventory records segment/bus/device/function, vendor and device IDs,
revision, class/subclass/programming interface, firmware-assigned I/O and
32/64-bit memory BAR bases, bridge bus numbers and interrupt pin/line hints.
The transport supports aligned dword reads through the 4 KiB ECAM function
extent and 16-bit command writes, preserving the adjacent status word.
Validated conventional capability chains identify PCIe, MSI and MSI-X;
ECAM additionally walks extended AER, ARI and SR-IOV capability headers.
Malformed/cyclic chains supply no usable offsets. Enumeration never
programs capabilities, sizes BARs, renumbers bridges or enables unbound
devices. The 252-function and 32-MCFG-window limits are bounded; omitted
functions and refused windows are reported. Dynamic ACPI _CBA, ARI
function enumeration, hotplug and resource reassignment are not supported.

The common MMIO mapper owns permanent pre-SMP translated device intervals.
It rejects overflow, out-of-range addresses (including the CPU physical
address width), overlap with retained boot memory, RAM, ACPI/NVS/bad
memory and already claimed registers. Validation covers the entire
2 MiB mapping span. Below 4 GiB it uses the UC/NX physical-memory window. Above 4 GiB
it grants a checked virtual address from a 16 GiB supervisor-only UC/NX
aperture in boot-root PML4 slot 509, separate from the snapshot aperture
(slot 510) and absent from user roots. High MMIO is accessed by the
stopped BSP, not directly from device interrupts or user contexts.
Validated aligned register reads/writes use the exact claimed byte
extent, not its surrounding huge pages. Framebuffer/Bochs, local APIC,
and ECAM reuse the same owner. BAR lengths are supplied by a matched
driver from documented device register geometry; unknown BARs are
inventory only. Dynamic mapping/unmapping, mappings across the 4 GiB
boundary and high-RAM allocation remain future work.

The shared DMA pool obtains exclusive contiguous FrameRun allocations from
ordinary physical memory, zeroes them before publication, checks page
alignment and the requested DMA address width, and retains the pins for
the complete boot. RTL8139, VirtIO block and AHCI drivers use this owner instead
of separate static arrays. The current coherent DMA profile
uses at most 32 buffers below 4 GiB; no IOMMU, scatter/gather, bounce buffers
or runtime DMA recycling yet. No possibly device-owned PFN returns to the
ordinary allocator after an error.

The legacy PIC owner centralizes initialization and exclusive deferred
IRQ claims (IRQ0 timer and IRQ2 cascade reserved), mask-on-delivery,
acknowledgement of both PICs when appropriate, spurious IRQ7/15 handling,
pending notification and explicit rearm/retirement. Timer wake and user
return change only the timer mask. Drivers may claim an established route;
the raw PCI interrupt-line byte is only a hint, not an ACPI routing result.
The explicit `verify-hal-irq` boot option programs a temporary RTC periodic
source to verify two real slave-PIC deliveries and retirement, then restores
the RTC configuration.

The MADT parser retains I/O APIC descriptors, ISA source overrides (polarity
and trigger) and reserved NMI GSIs. The interrupt fabric validates each
controller's ID and redirection range and claims only initially masked,
unreserved lines. It preserves firmware routing outside those claims.
ISA claims also reserve and mask the corresponding legacy PIC input;
the PIT continues to use the existing virtual-wire timer path. The
xAPIC BSP owns a bounded pool of 32 device vectors (0x50..0x6f), with
atomic deferred delivery, I/O APIC mask-before-EOI and explicit rearm after
source acknowledgement. Retired vectors are quarantined for the rest of
the boot rather than risk attributing a delayed message to a new owner.

PCI MSI supports one physical-destination message, 32/64-bit layouts and
optional per-vector masking. MSI-X validates table/PBA BAR ranges and
entry counts (up to 64), masks other entries, and supports an individually
masked message and pending-bit observation. Both owners admit only an
already bus-master-enabled, quiescent device with neither message mode
active, and restore original PCI state on retirement. MSI-X also restores
table contents and masks. Current transports still poll; the owners are
boot/BSP-only, not a complete NT interrupt object or runtime ISR/DPC API.
No general AML `_PRT` evaluation, shared INTx, x2APIC, interrupt remapping,
vector recycling or asynchronous PCI transport is implemented.

`devmgmt.exe` lists the retained CFGMGR32/PnP snapshot, including the
actual PCI hardware IDs and stable boot-topology instance identifiers.
Each supported backend is started only after matching and resource
admission; detected unbound devices are present with Code 28 and no
service, while resource conflicts report Code 12 rather than pretending
the device works. The firmware framebuffer and fixed legacy I/O owners
remain separate from otherwise unbound PCI controllers. A matching
Bochs adapter is represented by its PCI node, not a duplicate synthetic
device. Device Manager defaults to grouping by class, displays identifiers
and status, supports properties and refresh, and hides absent devices
unless explicitly requested.

**View > Devices by connection** uses the retained PCI type 1 bus numbers
([Intel 6 Series/C200 datasheet](https://www.intel.com/content/dam/www/public/us/en/documents/datasheets/6-chipset-c200-chipset-datasheet.pdf#page=764)).
A function attaches to the unique PCI-to-PCI bridge in its segment whose
secondary bus matches the function's bus. The primary bus must match the
bridge's location and be below the secondary bus, which must be at or
below the subordinate bus. Other nodes stay under the local root. This
view leaves firmware routing untouched and does not infer ACPI or ISA
relationships. Device installation, disabling, removal, hotplug and
resource views remain unsupported.

For the EliteBook, the Intel chipset descriptions cover Sandy Bridge DRAM
(`8086:0104`), QM67 LPC (`8086:1C4F`) and 6 Series/C200 PCIe root ports
1–3 (`8086:1C10`, `1C12`, `1C14`). A named or populated bridge can still
have Code 28. Each downstream function has its own driver state.

## Native AHCI storage

The first native SATA backend matches PCI class 01:06:01 and uses the
shared MMIO owner and pinned DMA allocator. The firmware-assigned and
memory-decoded BAR5 is validated using CAP, PI and AHCI version before
claiming the implemented port register span. The controller service is
`ahci` (class match `PCI\CC_010601`); each direct ATA child has its own
`ahcidsk` owner and controller-BDF/port instance. Identified disks report
the ATA model in Device Manager. Attached ATAPI or inactive/unsupported
links are detected but not reported as started disk drivers.

A controller supporting BIOS/OS handoff must relinquish ownership within
a bounded deadline. Each implemented port's command and received-FIS
engines are stopped in the required order before replacing firmware DMA
addresses. The polled driver uses one active command slot and a contiguous
32 KiB transfer buffer per disk, with checked command-list/FIS/table/PRD
alignment and low physical DMA addresses. ATA IDENTIFY validates direct
ATA, DMA, 48-bit LBA, capacity, logical sector length and optional checksum;
FLUSH CACHE EXT support is required for writable mounts. READ DMA EXT,
WRITE DMA EXT and FLUSH CACHE EXT run synchronously with bounded TSC
calibrated deadlines, checked transferred-byte counts and error status.
Invalid ranges are refused before submitting a command. Failed commands
retire the port; if engine ownership cannot be proved, bus mastering is
disabled for the controller, and DMA pins remain retained. Shutdown
flushes writable ports, stops command then FIS engines, clears their DMA
bases, and disables controller bus mastering.

The VirtIO block driver uses the transitional PCI interface. It accepts
request queues with a power of two between 4 and 1,024 entries, which covers
QEMU's `queue-size` range, and keeps up to 16 requests in flight. Other queue
sizes leave the disk unavailable.

The legacy ATA driver uses [bus-master DMA](https://pdos.csail.mit.edu/6.828/2018/readings/hardware/IDE-BusMaster.pdf)
on QEMU's PIIX3 IDE function (`8086:7010`, subsystem `1af4:1100`). The drive
must report a selected DMA mode, and a first 64 KiB read must match programmed
I/O. Each command moves up to 64 KiB through a pinned buffer below 4 GiB.
Completion is polled and the primary IDE interrupt line stays masked. If a
transfer fails, the driver disables bus mastering, resets the drive and repeats
the request with programmed I/O, which it then uses until restart. Other
controllers always use programmed I/O, because the driver does not program
transfer timings. Shutdown disables bus mastering.

The existing FAT16/FAT32/NTFS/exFAT and paging implementations use a common
block owner (VirtIO or AHCI). The [installer](#desktop-installer) can
place the DOSFS C: store on AHCI, VirtIO or legacy ATA. Unpartitioned
authored DOSFS images still use legacy ATA. Existing VirtIO slots keep
their drive assignments. Other admitted SATA disks fill remaining slots
in BDF/port order, up to D:-G:
and the reserved fifth paging slot. Recognized whole-device filesystem
images may be mounted writable; unrecognized formats are not formatted
or mounted for writing. A whole-device FAT or exFAT volume that the
writable profile refuses, for example for a file beyond its size limit,
mounts read-only instead. The paging slot still requires the authored
paging header. Up to two AHCI controllers are admitted, within the shared
MMIO, DMA and disk capacity limits. Only already-active direct SATA links
and 512-byte logical sectors are admitted; no link reset/spin-up recovery,
NCQ, port multiplier, ATAPI I/O, hotplug, IRQ-driven completion or NVMe
are implemented yet.

## Read-only disk partition discovery

The common 512-byte-sector block interface now admits MBR and GPT layouts
prior to any whole-device filesystem or paging mount. A legacy MBR supports
four primary records and one validated extended container (types 05, 0F,
85); EBR logical data offsets are relative to each EBR while next-link
offsets are relative to the original container. Bounds, overlaps, boot
flags, cycles and EBR/data overlap are rejected. Extended containers are
metadata, not mounted volumes. GPT revision 1.0 uses its protective MBR,
92-byte headers, CRC32 header and entry-array checks, 64-bit LBA geometry,
unique partition GUIDs, type GUIDs, attributes and UTF-16 names. Primary
and backup copies are checked independently; a sole valid copy is reported
as primary-only or backup-only without repairing either. Two individually
valid but disagreeing copies, bad or hybrid protective MBRs, overlapping
entries and impossible ranges are rejected. MBR is limited to its 32-bit
address space. GPT can address sectors beyond 2^32; the streaming array
reader accepts power-of-two entry sizes from 128 bytes, with a 256 KiB
array limit and up to 32 populated entries per disk (also the EBR limit).
Unsupported larger layouts remain withheld rather than partially published.

Each discovered data partition is represented by a `partmgr` child node
in the Device Manager **Disk partitions** group. Its stable instance is
the physical disk instance plus its on-disk partition number; the retained
layout contains actual disk/partition identifiers and geometry. The
reported type and size come from the partition entry. A checked, exclusive
read-only partition-relative `Block` loan probes only the candidate
filesystem boot record; this discovery alone does not establish a mounted
filesystem.
All write methods on that loan refuse access before the underlying
transport is invoked. Invalid table/read errors produce a failed table
node and no partition mount. Exact starting sectors, lengths, GUIDs,
attributes and names are also reported on serial. Different physical
disks with duplicate on-disk GUIDs remain distinct boot-topology instances;
no identity is rewritten. No public raw-disk IOCTL ABI is implied.

Partitioned or ambiguous physical disks, including ones in the reserved
paging slot, are retained under a separate owner and never enter the
whole-device mount or paging paths. Eligible partition views can be mounted
read-only by default. Existing whole-device mounts keep their
original slot letters.
Unpartitioned legacy ATA must have authored DOSFS geometry and a root
signature before it can become the writable C: data store; other media
remain unmounted so the desktop can boot from its immutable files.
Shutdown retires partition nodes before their transport and does not
flush or write discovered-only disks. Ambiguous MBR-looking boot code is
conservatively withheld even if a VBR might otherwise be recognized.
There is no automatic table repair, partition creation, formatting or
4Kn support. Writable exceptions include the installed DOSFS store,
eligible fixed-disk exFAT partitions and
[experimental USB FAT32 writes](#experimental-usb-fat32-writes).

## Read-only partition volumes

The volume manager retains each partitioned disk under one physical
owner. A read-only filesystem holds a bounded view of the
validated extent; each I/O obtains exclusive access to the owner for the
duration of the operation. Multiple partitions can share the same physical
disk, without independent controller owners or a writable block handle.
Reads cannot cross the partition boundary. Removing a physical owner at
shutdown revokes its views after the mounted filesystems are retired.

Visible MBR FAT12/16/32 and type 07 NTFS/exFAT entries can be mounted if
their declared type matches their detected filesystem. GPT must have two
consistent valid copies; only Microsoft Basic Data entries are candidates.
Platform-required, hidden and no-drive-letter GPT entries, EFI, MS reserved,
recovery, degraded GPT and invalid layouts remain inventory-only. The
exFAT boot-sector PartitionOffset must be zero or match the actual extent.
Filesystem admission still follows the strict, bounded profiles described
below (including read-only FAT, exFAT and NTFS directory hierarchies); discovery does not
imply general support for existing laptop system volumes or encrypted
volumes.

Eight logical foreign-volume slots (D: through K:) are available. Whole-disk
slots D: through G: retain their existing assignments and take precedence.
Eligible partition candidates reserve vacant slots in physical-disk and
partition order; an unsuccessful filesystem admission can leave a gap.
Only a successfully imported filesystem is published in logical-drive
queries and My Computer, and its partition device description names the
assigned letter. On read-only mounts, roots and files retain a private
media restriction, separate from individual file attributes. Public volume
queries report FILE_READ_ONLY_VOLUME. Reads, enumeration and read-only
file-backed mappings use the existing persistent I/O path; create,
overwrite, write, truncate, rename, delete, directory creation, metadata
mutation and writable mappings are refused. The block view independently
refuses writes. exFAT partitions on internal disks are the exception; see
[writable exFAT partitions](#writable-exfat-partitions). Whole-disk writable
filesystems and the authored paging store remain unchanged. There is no general Windows mount-manager IOCTL
interface.

Drive space is measured in the data clusters of each mounted filesystem.
FAT excludes the reserved sectors, allocation tables and fixed root area.
For exFAT the count covers the cluster heap. NTFS uses its volume bitmap,
including occupied clusters outside the admitted user streams. Read-only
mounts retain the free count from validation after returning their scratch
bitmap. Writable mounts count the live map on demand. A failed mutation
that poisons a mount prevents further space reports for that mount.

## Read-only FAT directory hierarchies

FAT12, FAT16 and FAT32 partitions now have a separate read-only filesystem
owner. The existing whole-device writable FAT profile is not expanded.
The read-only owner shares BPB, mirrored allocation table, directory
record, VFAT name and file-chain parsing with the writable owner. It
validates directories in depth-first order (using a bounded explicit stack
and one directory working set, without recursive kernel stack frames),
validates the self and parent cluster references in the
first two entries of each subdirectory, and claims every directory and
file allocation chain in one volume-relative bitmap. Cycles, crosslinks,
duplicate sibling name/alias collisions, orphan allocations and invalid
parent links reject the entire mount. The root does not contain dot
entries; subdirectory dot entries are interpreted as structural links,
not independent user-visible nodes. Repeated leaf names in different
directories have distinct identities. FAT32 accepts Unicode long names.
FAT12/16 accept ASCII long names. Read-only, hidden, system, directory
and archive attributes are retained. Files with no attributes map to
FILE_ATTRIBUTE_NORMAL.

Only the mounted root is published at boot. A complete integrity pass
verifies metadata and allocation ownership before admission, but does not
preload child paths, file bytes or file-page checksums. Path lookup and
native directory queries parse the relevant directory on demand. Each
open directory description owns a physical entry-set continuation cursor,
independent of other searches and of resident namespace nodes.
Enumeration returns actual names, timestamps, attributes, file sizes and
cluster-rounded allocations without creating a file node per result.

A successful lookup materializes immutable metadata in the ordinary
NT namespace. A regular file's first admitted open stamps its contents in
bounded windows for the existing checked page cache. Attribute queries do
not read file contents. Sixteen shared lazy namespace slots are reserved
for FAT, exFAT and NTFS partition lookups: idle nodes and their cached frames can be
retired and their slots reused, but an open description, executable image
or data section pins its node until the last reference is released. Disk
identifiers use the parent directory's first cluster and entry-set slot;
reopened resident nodes cannot alias stale namespace generations. Exhausting
all live slots reports a resource error rather than evicting an active
owner. Raw writable mounts retain their original reserved per-drive quota.
All three read-only partition owners now use this on-demand namespace and
cache rather than preloading a catalog.

There is no longer a 32-record total limit for read-only FAT volumes.
Native paths are bounded to 512 UTF-16 units (ASCII subset for FAT12/16 and exFAT)
and directory depth to 64 levels. Each directory can occupy up to 128 KiB
on FAT32 and 32 KiB on FAT12/16. A regular file can have any length its
directory entry expresses, up to 4 GiB minus one byte on FAT32. Its chain
is kept as runs of physically consecutive clusters; a file with more than
32,768 runs cannot be read.
The BPB, actual partition length, reserved cluster values and FAT capacity
constrain the volume size. Sectors are 512 bytes and clusters are at most
32 KiB. At read-only admission a temporary ownership bitmap covers the
actual cluster count, reused from
the boot I/O arena where it fits and loaned from the exclusive physical
memory owner otherwise. If the required contiguous RAM is unavailable,
the mount fails without publishing a root. The complete tree claims
each cluster exactly once; a sequential 32 KiB-window reconciliation of
the FAT32 allocation table and every consumed mirrored sector rejects
orphans, invalid links, dirty/I/O-error flags and mismatches. FAT12/16
retain their packed-entry handling. The temporary bitmap is released on
both success and failure; the already validated immutable owner uses
only bounded directory and file-chain working sets at runtime. The entire volume is withheld
if a geometry or integrity check fails. Long names are canonical; short
aliases are validated for collisions. Read-only FAT32 resolves stored
8.3 aliases for files and directories and uses the same name comparison
and encoding limits as writable FAT32. FAT12/16 still use primary names
only for lookup.

## Read-only exFAT directory hierarchies

The separate read-only exFAT owner shares verified main/backup boot
geometry, allocation bitmap and up-case table checks, and the checksummed
File/Stream Extension/File Name set parser with the writable root owner.
The root follows its FAT chain; a child directory follows the stream's
declared allocation. Both contiguous NoFatChain and FAT-linked allocations
are supported for directories and ordinary files. Contiguous streams do
not consult their FAT entries. FAT-linked streams must end at exactly the
cluster count implied by DataLength. Complete allocation ownership is
checked in a temporary ownership bitmap across the root, the complete
FAT-linked allocation bitmap, up-case table and all descendants, then
reconciled against the streamed on-disk allocation bitmap. Cyclic, overlong, crosslinked, unallocated or orphaned
clusters and duplicate sibling names are rejected. Entry sets can cross
cluster boundaries; unknown active metadata is still refused. exFAT does
not use FAT-style dot records. The complete mount validation uses a bounded
explicit traversal stack and a single directory working set; it does not
retain a whole-volume record catalog or read regular stream contents.
The shared on-demand path resolver, directory query provider and lazy
namespace/cache ownership rules used by FAT also apply to exFAT.
An exFAT identity includes the parent's first cluster, allocation length
in clusters and NoFatChain flag plus the primary entry slot, so a file
can be located even when its parent directory is fragmented and no
ancestor namespace node is resident. Unused directory slots and system
metadata are not returned as ordinary files. Entry-set cursors are
independent of the single shared backend working set.

Regular streams distinguish DataLength (logical file size and allocation)
from ValidDataLength (initialized bytes). Only the initialized range is
read from media; any portion after that boundary and before EOF is returned
as zero, for both ordinary and file-backed section reads. Directory
ValidDataLength must equal DataLength and the allocation must be a whole
number of clusters. The existing read-only media restriction and file
attributes apply to nested files and directories.

The total 32-record limit no longer applies to read-only exFAT. FAT, exFAT
and NTFS share sixteen evictable namespace slots; any description, image
or section pins the corresponding node. Limits remain ASCII names,
512-unit native paths, 64 directory levels and 128 KiB per directory.
Regular files can reach 16 GiB; a FAT-linked stream with more than 8,192
runs of consecutive clusters cannot be read.

Files on read-only FAT and exFAT volumes are read on demand. Opening one
reads no file data, and its cached pages carry no checksums because the
kernel never writes that media. The cache index takes seven bytes per
page in one contiguous physical run, so a very large file can fail to
open when memory is fragmented. A read request larger than 32 MiB moves
in successive snapshots of at most 32 MiB. Data sections of these files
map at most 32 MiB.
Read-only exFAT requires revision 1.00, single-FAT media, 512-byte
sectors and clusters no larger than 128 KiB. A set VolumeDirty flag is
accepted because reading changes nothing. The FAT-linked bitmap is
streamed, and directory identities accommodate high cluster numbers using
a geometry-dependent parent descriptor layout. Admission bounds the payload
encoding and temporary ownership storage at 64 MiB. The read-only owner withholds unknown allocation state rather than
mounting a partial tree. The whole-device writable implementation
continues to require clusters of at most 4 KiB, a single-cluster allocation
bitmap and root, contiguous root regular files and fully initialized data.
Unicode names remain unsupported.

## Writable exFAT partitions

An exFAT partition on an internal AHCI or VirtIO disk that reports itself
writable mounts read-write through the same on-demand tree owner. Its
partition view checks every request against the partition extent before
it reaches the shared disk owner, so writes cannot touch the partition
table or another partition. USB and legacy ATA disks, FAT and NTFS
partitions stay read-only. A volume whose VolumeDirty flag is set, or
whose allocation bitmap cannot be loaded, mounts read-only instead.

Files and directories can be created, written, truncated, renamed or moved
(including replacing an existing file), deleted and given new attributes
and times; only empty directories can be removed. ReplaceFileW works when
the replacement, the replaced file and the backup name are in one
directory, with or without a backup; an existing backup file is refused. A write replaces the
whole file by copy-on-write, so files are limited to 32 MiB. New data
takes one contiguous NoFatChain run where possible, otherwise up to 64
runs linked in the FAT. A full directory takes the adjacent free cluster
or is converted to a FAT chain, up to 128 KiB. Names and path limits match
the read-only tree. File identities survive renames and directory growth
through two 64-entry tables; the rename table is recycled as namespace
nodes retire. A change that needs an entry in a full table is refused as
disk full, as is one that needs more clusters than are free. Both are
detected before anything is written.

Each change is one transaction. The first transaction after a quiet period
writes VolumeDirty and flushes it before any metadata changes. Every
transaction ends with a device flush, so a completed write is on the
medium when the call returns. VolumeDirty is cleared after one second
without changes, on FlushFileBuffers and at shutdown. PercentInUse is
written as unknown (0xFF). A device error during a transaction poisons the
mount and leaves the volume marked dirty. There is no journal: after a power loss
during a burst of changes, the next mount is read-only until a checker
such as chkdsk or fsck.exfat clears the flag. These volumes do not report
FILE_READ_ONLY_VOLUME, so the C runtime does not keep read buffers across
seeks on them.

## Read-only NTFS directory hierarchies

The read-only NTFS owner builds on the existing verified NTFS 3.1 volume
metadata: boot copies, MFT and MFT mirror, clean volume state, erased
journal, allocation bitmaps, on-volume upcase table and security-ID
catalog. The writable owner retains its existing restricted profile.
Directory enumeration uses the real `$I30` indexes, not a scan that
guesses filenames from unrelated records. Resident `$INDEX_ROOT` leaves
and external `$INDEX_ALLOCATION` nodes are traversed in order, including
internal separator keys and terminating child pointers. Each active
index VCN must be visited exactly once and match its INDX record header;
multisector update-sequence fixups, entry bounds, collation and leaf depth
are validated. Bitmap mismatch, repeated/cyclic child pointers, bad
parent or obsolete MFT sequence references, name mismatch and duplicate
or missing index keys reject the entire mount. Unreachable ordinary allocated
base records are refused; reserved NTFS metadata and the `$Extend`
metadata subtree are not exposed as ordinary files.

Directory `$ATTRIBUTE_LIST` records may reference up to three additional
FILE records. Each named/type/instance entry must refer to an allocated,
sequence-correct extension owned by that directory, and the list must
cover all attributes exactly once except itself. Split nonresident
attributes (nonzero lowest VCN) and file attribute lists are not supported.
Actual allocation ownership is checked across both base and extension
records, including system metadata. This allows independently formatted
larger directory indexes where `$INDEX_ROOT` is stored in an extension
record. Ordinary files may have resident data, contiguous or multiple
non-sparse data runs; reads are clipped to initialized data and zero-filled
through logical EOF. No data is read from uninitialized media tails.

Both 72-byte standard information with verified `$Secure` IDs and 48-byte
standard information with a structurally checked bounded self-relative
security descriptor are admitted. Directory identity comes from the FILE
record and filename index, and ordinary attributes from standard
information. On-volume security descriptors are not enforced as Windows
ACLs; the existing DeadOS access and read-only media policy applies. This
is a storage-reader milestone, not Windows security or full NTFS parity.

NTFS partitions no longer use a 32-entry resident catalog. Mount validates
the complete directory tree using a bounded explicit stack and an MFT
reachability bitmap, and publishes only the drive root. The runtime owner
caches one directory's decoded resident root, up to eight decoded external
index blocks, and compact in-order key locations. A validated run map
locates nonresident index blocks on demand when a key's block is absent
from the cache. Case-folded component lookup
binary-searches those verified keys and reads only the matching base
record and its extensions for metadata. Each open directory query has
its own continuation position in that immutable index order, independent
of namespace eviction or a different directory replacing the working
set. The node identifier encodes the actual MFT record number and
sequence within the logical volume. File reads validate that reference
directly rather than looking it up in an eager catalog. As with FAT and
exFAT, attribute queries and enumeration do not stamp file contents;
a successful file open admits contents to the checked cache. Resident
stream bytes may be physically present in the MFT record that contains
their metadata, but no per-file cache is registered by the mount.

All read-only partition owners share the sixteen evictable namespace
slots. The former 80 extra eager-tree namespace and file-cache records
are no longer reserved; the writable whole-device limits are unchanged.
Well-formed Unicode NTFS components up to 255 UTF-16 units are supported;
512-unit native paths, 64 directory levels and 8 MiB regular-file bounds
remain. FAT12/16, exFAT and writable NTFS names retain their ASCII profiles.
There are up to 256 external 4 KiB index blocks (1 MiB of index allocation)
per directory and at most four levels below the resident index root.
Active and visited bitmaps cover all 256 VCNs; every active node must be
reachable exactly once, with ordered keys and correct update sequences.
The index allocation may span up to 64 physical runs in one attribute. The expanded read-only NTFS
geometry retains 512-byte sectors, 4 KiB clusters and 1 KiB FILE records,
but admits up to 536,870,912 clusters (2 TiB of data clusters) and
262,144 MFT records. The MFT's unnamed data attribute may have up to 64
validated physical runs, all contained in the base record. Its allocation
bitmap may be resident or nonresident, including multiple runs, and may
occupy up to 32 KiB. MFT allocation and reachability bitmaps live in the
per-volume backing storage rather than on the runtime kernel stack. The
volume allocation bitmap is streamed through its validated runs. The
volume-information flags must be zero, except the exact observed 0x0080
value with a verified clean checkpoint. Its meaning is unresolved. The read-only log
limit is 128 MiB; admission accepts either an entirely erased log or
two consistent, protected LFS 1.1 restart pages that reference a clean
NTFS client restart record with no recovery tables. Other log versions,
mismatched/torn copies and non-clean checkpoints are refused. No
transactions are replayed. The writable geometry and erased-log
requirement are unchanged. Directory hard links, sparse/compressed/encrypted data,
alternate streams, general attribute-list extents, reparse points,
partition writes, journal replay and enforcement of NTFS ACLs remain
unsupported. A typical existing Windows installation can exceed these
bounds and must not be assumed mountable yet.

### Clean NTFS journal

The read-only owner verifies an explicit clean-dismount LFS 1.1
checkpoint. It checks both 4 KiB restart pages (including all update
sequence fixups, page and file sizes, version, client list, sequence
encoding and matching complete restart areas), locates the final client
restart record by its LSN, and validates its record identity and empty
open-attribute, attribute-name, dirty-page and transaction recovery
tables. A restart record crossing a page boundary is read through the
next regular page, including circular wrap. The entire erased log
continues to be checked; the populated clean profile reads only three
or four pages. LFS 2.0, older closed-client profiles and any need for
replay remain unsupported. The writable owner requires an erased journal.

### NTFS security and volume flags

The read-only owner verifies security IDs through the actual numeric
`$Secure:$SII` index rather than scanning unused bytes in `$SDS`.
The bounded index tree validates fixups, VCNs, active/visited bitmaps,
leaf depth and key order. Every indexed descriptor is checked against
both copies, including its entire body, structural fields and hash.
Up to 1,024 IDs, a 64 MiB descriptor stream and 4 KiB entries are admitted;
these are implementation limits, not NTFS limits. The writable owner
retains its original smaller profile. Empty nonresident mappings with
HighestVcn = -1 are accepted only with zero lengths and an immediate
runlist terminator. Unnamed resident 16/64-byte object IDs are admitted
structurally without exposing object-ID APIs.

The exact
observed volume-information flags 0x0080 are admitted only read-only
and with the verified populated clean checkpoint; other nonzero flag
combinations, erased-log 0x0080 and writable 0x0080 are still refused.
The bit's semantics are not inferred from the observed sample.
Full Windows security enforcement and unrestricted Windows system
volumes remain unsupported.

### NTFS Unicode names

The read-only NTFS owner loads the full 65,536-entry `$UpCase` stream
into 128 KiB of per-volume backing storage. It checks size, initialized
length, ordinary run mapping, ASCII mappings, mapping idempotence and
surrogate identity. Both directory-index validation and binary search
compare UTF-16 code units through this table rather than truncating
bytes, using the host's Unicode version, or normalizing the name.
Case-sensitive lookup verifies the original code units. Well-formed
components have at most 255 UTF-16 units; canonical paths and directory
records preserve those units, including supplementary characters.
Read-only lazy namespace nodes use the provider's canonical spelling
and retain the same file ID across alternate casing. Writable NTFS
still requires ASCII names.

### NTFS DOS aliases

A single Win32 FILE_NAME and a separate same-parent DOS FILE_NAME are
now admitted as one logical child. The bounded profile validates the
ASCII 8.3 grammar, the base record's reference count, name namespaces,
parent and directory type, and requires both actual index keys to
refer to the same sequence-correct MFT record. It does not synthesize
short names or regard them as distinct logical hard links. A combined
Win32/DOS name remains one name without a separate alternate spelling.
Directories are traversed once through their long names. Either name
in a path resolves to the identical file ID and canonical long path,
including alias directory components. Non-ASCII DOS aliases remain
outside this profile; bounded separate file hard links were added later.

The shared NT directory provider matches filename expressions against
both spellings and returns each child once. FileBothDirectoryInformation
sets the byte length and the 12-WCHAR alternate-name field, and
FindFirstFileW/FindNextFileW propagate it into WIN32_FIND_DATAW
without changing the ABI. No alternate name is invented when none
exists. Other filesystems keep their prior behavior.

### NTFS hard links

The read-only reader admits multiple long-name FILE_NAME attributes
in a regular file's base record, including different names in one
directory and links in different directories. The on-disk reference
count must match the total number of FILE_NAME keys, including any
DOS-only aliases. An additional packed four-bit-per-record admission
workspace counts outstanding directory keys (up to 15 names in the
bounded profile). Each observed key must match the FILE_NAME parent,
namespace, sequence-correct record identity and name; duplicate,
omitted or ambiguous keys are refused. The existing directory tree
walk and reachability checks remain intact. Each directory may still
have only one logical link; DOS names pair only where the same-parent
Win32 name is unambiguous. No eager hard-link path catalog is retained.
General file attribute lists, directory hard links, reparse points
and writes to existing partitions remain unsupported.

Logical link counts exclude DOS-only names. The lazy namespace reuses
one live node by drive-local MFT identity, even when different verified
links are opened, so sharing, cache pages and image/section pins refer
to the same owner. A multi-link file description separately retains
its selected volume-relative canonical link path for FileNameInformation
and FileAllInformation; separate handles have separate positions.
FileStandardInformation returns the verified logical link count.
The native file information bindings have explicit AMD64 layout checks.

## Writable foreign volumes and paging

The selected QEMU profile admits four whole-disk data-volume slots (D: through G:)
for transitional PCI VirtIO or native AHCI disks. VirtIO assignments are
retained in PCI enumeration order; SATA disks fill unused slots. The original
primary-master owned data disk and C: boot namespace retain their format.
The kernel shares 8,192 in-memory namespace entries among boot files,
directories, writable names and mounted files. A directory created for an
implicit parent path also consumes an entry. The on-disk DOSFS record
limit is independent of this table.

A fresh DOSFS volume uses five records for the Default user directory tree,
including Local and Roaming under AppData. Each directory or file uses one
record with two banks. Only one bank contributes to usable capacity.
The default 16-record and optional 30-record images use 1 MiB banks and
64 KiB root banks. For a larger disposable data disk, run
`python scripts/storage_image.py --files 640 new-data.raw`. This geometry
uses 1,344 KiB root banks and allows 8 MiB per file. With `--files 320`,
the root banks are 704 KiB and files stay limited to 1 MiB.
The [desktop installer](#desktop-installer) chooses the layout of the
data partition from the disk size.
The sector count and root geometry must match. Existing images keep their
original geometry. A full older volume without a roaming directory
stays mounted without that directory.

FAT12/16/32, exFAT and NTFS are first-party Rust implementations based on
published on-disk format documentation and independently formatted test
disks. No third-party Cargo dependencies, native libraries or FFI are used.
Writable FAT12/16, exFAT and NTFS accept ASCII names. Each volume has
eight dedicated slots for files and folders, including temporary and
backup files. Writable FAT32 volumes also share 2,048 additional slots,
with a maximum of 2,048 entries per volume. A volume with 2,048 entries
uses 2,040 shared slots, leaving eight extra for other volumes.
The root, volume label and dot records do not consume these slots.

The first 256 catalog entries use per-drive storage. Further entries
require contiguous RAM in blocks of 256 on import or creation. Deleting
a file frees its slot for reuse. The volume retains the allocated blocks
until removal or shutdown. An unsuccessful mount returns them immediately.
A volume that exceeds the available capacity at USB mount can fall back
to read-only. Freeing a slot on a writable drive or retiring that drive
returns capacity for future creates and mounts. A read-only drive must be
reconnected to try a writable mount again.

Regular files can grow to 32 MiB on FAT32 and 8 MiB on FAT12/16, exFAT
and NTFS. Writes require free space for a complete replacement allocation.
FAT supports 512-byte sectors, clusters up to 32 KiB, mirrored tables,
VFAT long names and non-contiguous file and directory chains. FAT12/16
retain their 32 KiB fixed-root limit.

Writable FAT volumes retain one ownership bit per cluster plus the two
reserved entries. A small map fits in the existing per-drive buffer.
Larger FAT32 volumes borrow contiguous physical memory sized to the
cluster count, rounded up to whole pages. For example, a 32 GiB volume
with 32 KiB clusters needs about 128 KiB for the map. The driver checks
the entire directory tree against the allocation tables before using
the map to choose free space. Ejection, final withdrawal, mount failure
and shutdown release the loan. If a USB disk cannot obtain the memory,
DeadOS tries read-only validation before publishing a drive letter.

FAT32 supports nested directories and Unicode long names. Each component
can contain up to 255 well-formed UTF-16 units. The driver preserves
spelling without normalization and rejects U+FFFF, the VFAT padding
value. Short names still require the supported ASCII 8.3 subset, including
the aliases paired with long names on imported disks. Generated aliases
substitute an underscore for each unsupported character in the retained
prefix and extension and use numeric suffixes to resolve collisions.
Alias lookup uses the actual short record paired with a long name.
A file stored solely in an 8.3 record has no additional spelling.
Directory searches match either name and return one entry. The 512-unit
path limit applies after expanding directory and file aliases.

Case-insensitive comparisons use a single-unit Unicode uppercase mapping.
Surrogates and characters whose uppercase mapping expands stay unchanged.
This does not reproduce every Windows case table or OEM code page.

The complete native path including the mount prefix must fit in 512
UTF-16 units. Each directory chain, including
the root, can grow to 128 KiB (4,096 records of 32 bytes). Long names
use additional records. This limit includes unused space in allocated
clusters. A larger directory prevents both writable and read-only mounts.
The per-drive workspace holds one committed directory and one staged
edit. Their roles switch only after the directory flush succeeds.

Mount checks the dot and parent entries, validates
long and short names within each folder and checks allocation ownership
across all directories and files. New directories are initialized and
flushed before the parent entry is published. Only empty directories
can be removed. The writable FAT12, FAT16, exFAT and NTFS profiles still
require all files to be in the root.

FAT32 files and directories can move between parents on the same volume
when the destination name is free. Moving a directory preserves its
cluster chain and those of its descendants. Before writing, the driver
checks for cycles and verifies that the new paths fit, including every
descendant. It also checks the moved directory's dot entries.

The driver flushes the destination entry, then the moved directory's
`..` link, before removing the old name. The link encodes the volume
root as cluster zero. An interrupted move can leave two entries pointing
to one chain or a parent link inconsistent with the tree. The driver
stops mutations on I/O failure and rejects dirty volumes on remount.
There is no recovery journal.

A FAT32 rename can replace a closed, writable regular file on the same
volume. The driver checks the target identity and both allocation chains
before writing. An exact spelling match reuses the destination records,
even in a full directory. Changing the case can require more long-name
records. The source keeps its identity and data chain. The driver frees
the displaced chain only after flushing the new destination and removing
the old source name. Replacement with backup stays within one directory.

The exFAT profile
requires 512-byte sectors, a single-cluster root and bitmap, clusters at most
4 KiB, and contiguous regular files. The NTFS profile admits clean volumes
with 512-byte sectors, 4 KiB clusters, 1 KiB MFT records, a single root index
leaf, an erased journal and plain single-link, unnamed-stream files with
72-byte standard information, a supported $Secure security ID and no extra
owner, quota, versioning or journal state. The unnamed $DATA stream is
used for file length and allocation; cached filename sizes can lag external
updates and are refreshed on mutation. Files using older per-file security
descriptors (including some ntfs-3g-created files) are rejected. File creation
reuses a validated security descriptor; general ACL inheritance and
transaction replay are not implemented.
Uncertain device mutations poison the mount; FAT16/32, exFAT and NTFS mark
the volume dirty until the mutation and flush succeed. Stream-source
refusals before metadata changes restore the clean state and retain the
old allocation. These initial write profiles are for
disposable test disks, not general-purpose or crash-recovery-ready storage.
Eligible validated partitions mount read-only by default using the logical
volume slots described above. The [USB FAT32 option](#experimental-usb-fat32-writes)
can enable writes on selected partitions. Read-only FAT, exFAT and NTFS
also support the bounded directory hierarchies described above. Advanced
attributes remain outside the writable profile.

Use `scripts/filesystem_images.py` on a Linux host with dosfstools,
ntfs-3g and exfatprogs to author new, independent test volumes. The script
never overwrites an existing disk.

## Initial networking

The kernel matches the firmware-assigned RTL8139 C-mode I/O BAR from the
shared PCI inventory against its SYSTEM-hive service configuration. The
Rust miniport owns its 64 KiB receive ring and four DMA transmit slots
allocated through the common pinned DMA pool;
interrupts remain masked, and the scheduler polls a bounded number of frames.
An idle poll reads memory instead of the adapter's registers. The adapter
writes a header in front of each received packet, and the driver keeps the
rest of the ring zeroed, so a zero header means that nothing has arrived. The
registers still decide whether a packet is complete, and every 64th idle poll
reads them to find errors. After an overflow the driver delivers the packets
that are still in the ring, and the receiver continues without a reset.
Shutdown disables bus mastering before the device is stopped. The driver is
optional; machines without a supported adapter still boot.

The Intel 82574L (8086:10D3) and 82579LM (8086:1502) miniport
uses the same native network owner, an admitted BAR0 MMIO mapping and
pinned single-queue 16-byte legacy descriptors, 128 to receive and 64 to
transmit. PCH LAN
uses a firmware semaphore, coordinated MAC/PHY reset when safe (otherwise
MAC-only), factory address and
validated MDIO PHY identity and autonegotiation; no SPI flash or NVM
writes. Actual PCI identity flows through Device Manager and IP Helper.
The 82574L is supported in the selected QEMU profile. The 82579LM path
is preliminary: physical transmission and DHCP binding have not been
verified. The PCH path uses chipset-specific DMA and PHY power handling,
and coordinates PHY reset only when firmware permits it.
No firmware/flash writes are made; boards requesting software NVM replay
retain the firmware-initialized PHY. No new third-party dependencies or
general NDIS support.

On [EHCI USB](#ehci-usb), DeadOS also supports the high-speed CDC ECM
profile advertised by the ASIX AX88179A (`0b95:1790`, revision 2.00).
It selects configuration 3, data interface 1 alternate 1 on this device.
The driver checks the descriptors and reads the MAC from the device.
An older adapter with the same IDs and only vendor interfaces will not bind.
One ECM function per controller can occupy a free Ethernet slot. Connect
the adapter at boot or plug it in on the desktop. Run `ipconfig /all`
and look for **USB CDC Ethernet Adapter**. Use `netdiag` with its index
to check carrier, DHCP and the gateway.

The driver checks up to four configurations for a dedicated two-interface
ECM layout with a 1514-byte segment limit, a link notification endpoint
and 512-byte bulk endpoints. It waits for the adapter to report link-up.
Unplugging the adapter releases its slot. USB 3.x on xHCI, NCM aggregation
and vendor-specific ASIX protocols are outside this profile.
See the [USB Ethernet checks](audits/ehci.md#usb-ethernet).

The separately testable protocol owner implements Ethernet, ARP, IPv4,
UDP for DHCP and DNS, DHCP address acquisition/conflict probing/expiry/broadcast
rebinding at the default T2, and local ICMP echo. Link loss withdraws an
address and link recovery acquires a fresh lease. Up to four started
network adapters each have a separate protocol client and IPv4 lease.
In each pass the scheduler receives up to 16 frames per adapter. It then sends
up to 16 while the adapter has a free transmit slot. A link loss or
driver fault on one port preserves the others and their interface indices.
A pass runs at most once per millisecond, except that a connect, send, close,
DNS query or window update starts one at once. While a stream or DNS query is
open, an idle processor looks for frames after an eighth of the time since the
last one, but at least 1 ms and at most the timer period, which is 10 ms unless
a program requests less.
A one-time local gateway echo diagnostic records its actual result in
the serial log, and the adapter responds to rate-limited
unicast local-subnet echo requests.

A private development boot can use [deadctl](DEADCTL.md) over the
first wired adapter. On CPUs lacking RDRAND the development image
requires a trusted writable FAT32 volume D: through K: with a fresh LAB.SEED.
The kernel rotates and flushes this file before releasing random
output. Failed validation or storage errors leave the generator
unavailable. The TLS GCM path supports software AES as well as AES-NI.
The public boot profile has no seed import or diagnostic read service.

New outbound IPv4 streams and DNS queries prefer the first wired adapter
with a DHCP lease, then a leased Wi-Fi adapter. Each adapter can resolve
the next hop for up to eight concurrent
streams and one DNS query. Existing operations stay on their original
adapter when another gains a lease. Streams have separate source ports,
receive windows, retransmission state and process-local tokens. The transmit
path polls them in rotation. A detached stream occupies its slot while draining
the final data and FIN. ARP resolves the outbound hop. TCP replies addressed
to this interface can return through a different router. Off-subnet requests
use the DHCP gateway. The DNS stub checks the source, ports, question,
transaction ID and compressed names
and accepts one IPv4 answer in a datagram of at most 512 DNS bytes.
Each stream has a 64 KiB receive window and a 64 KiB send buffer. The kernel
reserves 4 MiB for the streams of all adapters. Active TCP opens advertise a
1460-byte MSS. Segments to the peer are as large as its MSS allows, up to 1460
bytes, or 536 bytes if it states none. Slow start, congestion avoidance and
fast retransmit follow RFC 5681, loss recovery RFC 6582 and the retransmission
timer RFC 6298. Up to eight separate ranges that arrive early are kept. While
the peer's window is closed, a probe is sent at least every 5 seconds. An ICMP
report that a packet needs fragmentation lowers the segment size. So do two
timeouts in a row, because some paths drop large packets without a report. A
stream fails after 15 seconds without progress, unless the peer answers with a
closed window.
Connection state belongs to the opening process. Link or lease loss
invalidates both transports. A closing stream can finish sending accepted
data and FIN after the caller releases it. This limited development
transport has no passive open, window scaling, SACK or full TIME-WAIT
handling. Without window scaling, one stream carries at most 64 KiB per round
trip. See the [TCP checks](audits/network.md). Packet forwarding,
IP fragment reassembly, IPv6, general UDP sockets and NDIS binary
compatibility are unavailable.
DHCP unicast renewal and server-specified renewal/rebinding timers are
not supported yet.

`IPHLPAPI.GetAdaptersInfo` provides the legacy IPv4 adapter record and
two-call size negotiation over a read-only, checked native snapshot;
`cmd.exe` presents it with `ipconfig` and `ipconfig /all`. Currently the
view includes the adapter, actual MAC, DHCP server, address, mask and gateway;
network namespace browsing and management remain unimplemented. DHCP is
attempted automatically; IPCONFIG /RENEW is not yet supported.

Use `NETDIAG 2` for the second interface listed by index in `IPCONFIG`.
Without an index, `NETDIAG` prefers the first interface with a lease,
then the first with carrier, then the first started interface.
The native command snapshots the shared network owner through
a separate sized, private DeadOS NTDLL export (not a Windows API). It
shows carrier, DHCP phase and matching offers/ACKs, gateway status and
driver counters. Intel adapters additionally expose negotiated speed,
duplex, hardware good-packet and CRC counts, completed descriptors,
ring head/tail indices, and MAC control/status. The size-versioned v2
snapshot also shows TX descriptor controls for both queues, arbitration,
TX ring length and base match (not its address), and delay registers. The
v3 extension adds packet-buffer partitions, DMA coherence control,
firmware reset policy, PHY K1 state and oldest pending descriptor fields.
Earlier sized native snapshots are still accepted. PCH PHY status/control
is read under the firmware semaphore when available. Hardware counts
are clear-on-read and accumulated by the owner, not reset when queried.
No DMA addresses or arbitrary register access are exposed.

### Wireless discovery and Intel 6300 diagnostics

#### Desktop Wi-Fi on the Intel 6300

The experimental desktop profile targets the EliteBook 8460p with
8086:4238 revision 3E, subsystem 8086:1111. After a release build, package
the pinned Intel firmware in a separate image from the repository root.

```sh
python3 scripts/image.py . --output target/DeadOS-IntelWiFi.iso \
    --iwl6300-wifi --wlan-firmware 8086:4238 /path/to/iwlwifi-6000-4.ucode
```

1. Boot the default entry, turn on the wireless switch and press Win+B.
   Choose **Find Wi-Fi networks** or press F5. Opening the panel alone
   does not scan. The list shows up to twelve visible names.
2. Click a name or use the arrow keys and Enter. Type the WPA2-Personal
   password (8 to 63 printable ASCII characters) and choose **Connect**.
   Escape cancels. To opt in, check **Save and reconnect automatically**
   before connecting. Only a successful WPA2 exchange updates the profile.
   Scanning and connecting can pause the desktop for several seconds.
3. Check for association, then an assigned IPv4 address. A DHCP lease
   enables application traffic. The taskbar does not test Internet access.
   Choose **Disconnect Wi-Fi** to release the radio. Exiting the owner
   process or losing the link also removes the interface.
4. **Saved networks** lists up to four exact SSIDs. Disconnect before
   connecting to a different one. **Forget** removes the saved entry
   without dropping an active connection. To change a password, select
   the network from a fresh scan and save again.

Explorer requests automatic association at startup and after wake.
If a saved connection drops or the access point is absent, DeadOS
retries after 5, 30, 60 and 120 seconds, then every five minutes.
One minute of stable association resets the delay on the next loss.
Automatic attempts wait for the physical wireless switch to be on and
the network panel to close. Scans are synchronous and can briefly
pause the desktop. With multiple profiles DeadOS prefers the last
connected saved network if visible, then the most recently saved
visible network. A rejected association, key timeout or adapter fault
ends the current retry sequence.

While an attempt is pending, **Saved networks** offers **Stop automatic
retries**. This preserves the saved profiles. Like manual disconnect or
a one-time connection, it suppresses automatic attempts across sleep
until you connect with a saved profile, save a new connection or reboot.
A manual connection attempt cancels any queued retry. Reassociation
starts a new DHCP client and does not restore existing sockets.

**Keep the Wi-Fi ISO and installed disk private.** Setup copies the
firmware and profile key from an Intel 6300 Wi-Fi image into the installed
boot package. Anyone with access to that package and the profile file can
recover credentials. The key on the same disk offers no protection against
someone reading the entire disk.
The default build creates a new key each time. To keep profiles across
rebuilds, supply the same private 16-byte random file with
`--wifi-profile-key FILE` from the first build. Do not check that file or
the image into source control. The profile also requires the same adapter
MAC. An unreadable or unauthenticated file is left intact. Move it aside
to start over.

The default location is `C:\Users\Default\AppData\Local\wifi.dat` on
the installed DOSFS partition or the separate authored DOSFS disk.
Without persistent C: storage the panel offers
reconnection after sleep for this session only. For an AHCI installation
with a separate writable data volume, select its stable letter at image
build time, for example `--wifi-profile-drive D` for `D:\DEADOS.WFI`.
D through G are explicit choices. Keep that volume mounted at the same
letter. A failed write is reported in the panel. Until a successful save
the previous file still governs the next boot.

Use one unambiguous SSID with WPA2-PSK and CCMP-128 on an active,
non-radar 2.4 GHz channel 1 through 11 permitted by the board. The
driver checks for a fresh beacon on join and caps requested power at
1 dBm. Test near the access point. Mixed PSK/SAE, required management
frame protection, group rekeying, roaming and HT aggregation
are unsupported. Use `NETDIAG /WLAN` for radio diagnostics.

On the HP 161C board without RDRAND, this profile requires the enabled
Infineon 15D1:000B TPM 1.2. The boot processor requests 48 random bytes
for the kernel generator at locality zero. It never issues a startup,
clear or provisioning command. If seeding fails, joining fails. See the
[TCG TIS register specification](https://trustedcomputinggroup.org/resource/pc-client-work-group-pc-client-specific-tpm-interface-specification-tis/)
and [TPM_GetRandom, section 13.6](https://medias.cdn.trustedcomputinggroup.org/production/main_P3_Commandsrev103_2a13c2959f.pdf#page=140).

#### Diagnostic profiles

Click the network icon beside the clock or press Win+B. Explorer shows
the started Ethernet adapters and one wireless adapter. It prefers a
completed startup scan, then board data, then a recognized device ID.
A wired connection means an assigned IPv4 address. Internet access is
not tested. With no wired address, a recognized
radio gets a disconnected wireless icon. The panel updates every second.
Use the refresh button or F5 to read status again. Tab or the arrow keys
select an action, Enter or Space invokes it and Escape or an outside
click dismisses the panel. **View connection details** shows gateways and
the radio's diagnostic state. Opening the panel and timed updates are
read-only. When the hardware RF switch delayed startup, F5 or the
refresh button can resume that diagnostic once after wireless is on.
A completed scan cannot be repeated from the panel.

Run `NETDIAG /WLAN` for PCI location, hardware IDs, revision and firmware
staging status. Up to eight PCI class 0280 endpoints are listed. Other
network controllers in this class may have no radio. Unknown IDs remain
unidentified. The [ID table](../kernel/src/drivers/wlan.rs) recognizes
Intel 6205, Intel 6300 and Broadcom BCM43224 and BCM4313 families.
Unsupported variants remain unbound with Code 28. USB WLAN is unavailable.
The standard image does not enable desktop association or data transfer.

The `iwl6300` diagnostic driver targets the EliteBook 8460p board with
PCI 8086:4238 revision 3E, subsystem 8086:1111 and NVM version 043A.
It uses the non-prefetchable 8 KiB BAR0, reads the relative OTP shadow
under the hardware semaphore and reports the permanent address, calibration
version, antenna configuration and counts of valid 20 MHz channel entries.
The driver decodes individual band and channel numbers, passive-only
flags and radar restrictions. The board table grants no transmit
permission. Each `NETDIAG /WLAN` query samples the hardware RF switch
again while the driver owns the controller. The diagnostic service never
creates an IP adapter. Existing callers can still request the original
136-byte inventory. The 264-byte extension adds one radio record per
slot. The 676-byte form also carries the first completed startup scan.
The 932-byte form adds firmware startup traces. The 1092-byte form
also reports the last scan band, control replies, pre-shutdown failure
and individual shutdown checks for each controller. The 1220-byte form
adds firmware error metadata. For a software error after a valid ALIVE,
the driver checks the data SRAM bounds and reads the error ID, source
line and last command header before reset if the table is valid. An
unavailable table leaves the interrupt flags visible.
The staged byte count describes the boot module only. If the 6300
fails to start, the report identifies the failed step and retains any
validated board data and the last startup trace after the driver
releases the controller. A failed start has no
live RF switch reading. The driver polls for idle ownership for up to
10 ms before touching the shadow or loading each firmware stage.
It skips command-based calibration if either factory trim word is
outside the shadow.

When RF is blocked before launch, the driver checks again late in boot
for up to 500 ms. A deferred launch needs three allowed samples over
20 ms. If still blocked, enable wireless and use the panel or run
`NETDIAG /WLAN /RETRY` for the first deferred controller. A request
while blocked keeps the pending startup. If RF interrupted an active
test, a manual retry is available only after clean teardown. A manual
launch consumes the retry, even if RF drops again. The original boot
option determines the test. A synchronous retry may pause the desktop
for several seconds. There is no software override for the switch.

The standard ISO includes no wireless firmware. For a private test image,
`scripts/image.py` accepts `--wlan-firmware VVVV:DDDD FILE` alongside
`--output` and the repository root. Supply only a file you may package.
A single immutable boot module contains the PCI IDs, byte count, SHA-256
of the header and payload, and 1 byte to 4 MiB of payload. A matching
digest checks for corruption. It establishes neither authenticity nor
chipset compatibility. Duplicate, malformed or mismatched modules are not
offered to a device.

For this board use `--wlan-firmware 8086:4238 /path/to/iwlwifi-6000-4.ucode`.
Only the unmodified Intel 9.221.4.1 build 25532 matching the driver's
pinned SHA-256 is accepted. With RF allowed at boot and the device
processor held in reset, the driver writes and reads back the selected
image in volatile SRAM. INIT and runtime share target addresses. All
tests start with INIT. For each stage the driver clears any stale
ALIVE indication, verifies it cleared, releases reset
and polls the interrupt status with interrupt delivery masked. The
ordinary firmware image keeps PCI bus mastering disabled. A fresh
ALIVE indication confirms the processor signaled initialization.

Add `--iwl6300-rx` to the image command to exercise the receive path
on the default verbose entry. The second entry still tests the interrupt
alone. The DMA tests program the MAC revision and factory radio identity
before releasing the processor for each stage, verify those fields and
restore their previous values on shutdown. The receive test posts sixteen 4 KiB buffers on a 32-entry ring.
Both INIT and runtime require single-frame mode so each closed buffer
holds one firmware message. The driver checks that the receiver accepted
this mode before advancing the ring tail or enabling PCI bus mastering.
Startup requires both the interrupt and a valid unsolicited INIT ALIVE
reply.

For the next diagnostic, use `--iwl6300-calibrate` in place of
`--iwl6300-rx`. This includes the receive test and requires board
calibration version 6. Only after ALIVE does it configure host command
queue 4 on FIFO 7. It checks the scheduler address against data SRAM
and verifies the queue context. For this non-WiMAX board, the driver
disables coexistence arbitration (5A), then sends PHY crystal trim (B0)
from the low bytes of the board's two calibration words at relative
offsets 0x128 and 0x129. It requires separate replies before requesting
INIT calibration (65). A matching command reply, at least one valid
result (66) and the completion event (67) are all required. The original
result buffers remain pinned.

Use `--iwl6300-runtime` instead to continue after INIT calibration.
The driver stops INIT, revalidates the saved records, loads runtime
firmware and requires a fresh interrupt and runtime ALIVE message.
It reads the new scheduler address, repeats coexistence and crystal
setup after the reset, then submits the records in receive order,
waiting for a matching acknowledgement after each command.
The test stops there. It does not scan, associate or send network frames.

For experimental passive discovery use `--iwl6300-scan` instead. This
adds antenna selection (98), unassociated receiver configuration
(RXON, 10) and a power limit (95) after runtime replay. The driver
selects the first valid non-radar 20 MHz channel. Passive reception
does not require a positive legacy transmit limit. For this receive-only
profile, command 95 uses a 16 dBm global ceiling, reduced by available
positive legacy and enhanced limits for the service channel. The 6300
enhanced table supplies signed half-dBm values. Only complete records
within the regulatory area can contribute. These settings cannot be
used to authorize transmission.

Each command needs its own matching reply. A local configuration
failure stops before antenna setup. A queued message that prevents
posting the next command is reported separately with its RX ID.
Discovery starts with the first allowed 2.4 GHz channel. A successful
completion allows the remaining 2.4 GHz channels and then the 5 GHz
channels in separate requests. Empty groups are skipped. The single
channel request uses 780 bytes including the command header. One
descriptor points to two adjacent ranges on the pinned page, the first
20 bytes and the remainder. Setup commands keep one transfer buffer.
The channel table requests passive listening for 120 TU per channel
(about 4.5 seconds of dwell time on this board). No transmit frame or
directed names are supplied. Only this test reuses completed runtime
receive pages. It advances the 32-entry ring eight slots at a time,
keeping at most 16 pages device-owned. INIT pages stay separate.

The driver requires a matching command reply, start, ordered channel
reports and a complete successful finish for each request. Any error or
failed shutdown discards the whole list. Physical scan operation remains
unverified. A successful scan shows up to 12 distinct non-hidden SSIDs
in Explorer and `NETDIAG /WLAN`. Repeated names share one row with the
observed bands. These are startup observations. They provide no
signal strength, security classification or connection action.

After each stage the driver stops the queues, drains outstanding requests,
revokes PCI bus mastering and resets the processor. At runtime it first
requests processor halt before disabling the command scheduler so
firmware cannot keep scheduling work during teardown. The driver
still attempts all remaining checks if a stop step fails. The boot DMA pool
pins 18 pages per receive ring and nine command pages for calibration.
Runtime uses a fresh receive ring and reuses the command pages only
after INIT shutdown. Outside lab mode each attempt pins up to 45 pages
through shutdown, including on failure. A retry uses fresh buffers,
so at most 90 pages per radio can be pinned across both attempts.
If the device cannot be stopped safely, driver startup fails. No path writes flash or OTP.

#### Intel 6300 local tests

Use `--iwl6300-lab` with the same firmware argument in place of the other
Intel test options. The default boot entry reserves the buffers and waits
for a command. Turn wireless on and run `NETDIAG /WLAN /TEST 6` directly
for passive discovery on the first eligible 6300. This test includes
receiver setup. The desktop can pause during the test. Use
`NETDIAG /WLAN` for the latest detailed trace and any completed results.

| Test | Setup and stopping point |
| --- | --- |
| 1 | Original setup without radio identity through the power command (95 hex). |
| 2 | Test 1 with the MAC and factory radio identity fields applied. |
| 3 | Test 2 with main power selected and early power-off reset disabled. |
| 4 | Test 3 with all bits set in the three one-shot calibration masks. |
| 5 | Stop after runtime calibration replay, before receiver setup. |
| 6 | Continue through receiver setup to passive discovery. |

For direct passive tuning run `NETDIAG /WLAN /LISTEN 2.4` or
`NETDIAG /WLAN /LISTEN 5`. These separate actions use profile 2 without
the firmware SCAN command. Each selects NVM-valid non-radar channels
from 1 through 13 or 36, 40, 44, 48, 149, 153, 157, 161 and 165. RXON
keeps the association bit clear. Each tune requires a fresh RXON and
power acknowledgment before listening for 160 ms. There is no probe
request, station table or traffic path. Expect a desktop pause while
the serialized test owns the controller.

Direct tuning replaces row 6 and marks its progress with
`WLAN_SCAN_LISTEN`. The current channel and completed listen intervals
are distinct from the count of adjacent matching PHY and MPDU messages.
The latter includes frames other than beacons. Only validated broadcast
beacons can supply names. Results become visible after successful teardown.
Read the inventory before another test replaces it. The original test 6
still exercises firmware SCAN and can retire the lab on a shutdown fault.

NETDIAG /WLAN /FIND 54657374 looks for the four bytes of "Test". It
uses the same passive tuning and shutdown checks. An infrastructure
beacon must have a nonzero interval and a unicast BSSID matching the
transmitter. DS and HT primary channels must agree with the tuned channel
when present. The receiver checks the full name before the inventory
limit and returns the first matching profile on the first successful
band. It flags different profiles and rejected candidates. RSN parsing
requires explicit version 1 cipher and authentication lists. The fields
describe what a beacon advertises. They do not authenticate the AP.

NETDIAG /WLAN /STATION 54657374 adds a receive-only station table test
for the same example name. The whole band is checked before any setup.
The test requires one consistent profile on that band, no rejected
matches, PSK, group and pairwise CCMP, and optional or absent management
frame protection. This is the current test policy. The name comes from
the caller and the BSSID comes only from validated beacons. The controller
retunes with the association filter clear, refreshes the power limit and
issues ADD_STA twice on Q4. The broadcast entry uses slot 15 and the AP
uses slot 0. No keys or traffic queues are configured. Each command must
complete before another is posted. The test stops the radio and discards
the table. An acknowledgment establishes only that firmware accepted the
entries for this run. Check row 6 for the last command and reply on error.

NETDIAG /WLAN /LINK 54657374 adds a test of both firmware retry tables
and the empty management queue. The client chooses the lowest compatible
basic rate from Supported Rates and Extended Supported Rates. Missing
basic rates, unknown mandatory selectors and mandatory CCK rates on
5 GHz prevent setup. This policy supports only the legacy initial rate.
It does not enable HT or aggregation.

After both station acknowledgments the driver requires two successful
LINK_QUALITY replies on Q4. It then maps a separate zeroed Q0 ring to
FIFO 3, keeping the write pointer at zero. No frame descriptor is posted.
The stop path disables both DMA channels and checks both queue states,
including after a partial enable. A successful test leaves the radio
stopped. It does not test transmission, association or authentication.

NETDIAG /WLAN /AUTH 54657374 explicitly requests one 2.4 GHz Open
System authentication transaction for the example network "Test".
Only use this on your own network where transmission is permitted.
The driver checks the same profile and rate constraints as /LINK,
requires a non-radar NVM active channel 1 through 11 and a positive
legacy power limit, and caps the requested power at 1 dBm. Applicable
20 MHz chain A records can lower or prohibit this limit. Malformed
enhanced table links block this operation. This policy does not infer a
regulatory domain or measure actual RF output.

The client checks for a matching beacon after retuning, drains earlier
receive completions, and checks RF state before publishing Q0 slot zero.
The kernel constructs the 30-byte request from the board MAC and the
selected AP. Callers cannot supply frame bytes, a MAC address or a key.
The host posts one descriptor. The firmware controls MAC retries.
The test requires both a matching single-frame TX result and an addressed
Open System response with transaction number two and status zero. The
order may vary. A refusal, missing completion or timeout has a distinct
result. Shutdown failure overrides all results. This does not associate,
verify a password, install keys or carry data.

NETDIAG /WLAN /ASSOC 54657374 adds one association request after
successful Open System authentication in the same runtime. It inherits
the /AUTH restrictions. The client drains pending RX again, checks the
Q0 read pointer, and uses slot one with separate command and scratch
storage. A final RF check precedes the second doorbell. The 56 to 100
byte request selects PSK and CCMP-128, the requested SSID, legacy rates
from the selected AP, and a one-beacon listen interval. It does not
advertise HT, QoS or protected management frames.

The client checks the response subtype, addresses, PHY, integrity,
capabilities, element lengths, supported and mandatory rates, and the
encoded association ID (1 through 2007). It requires a separate successful
slot-one TX completion. It reports refusals separately from a missing
valid reply. Success describes the AP response only. The driver stops
the radio without entering associated RXON, exchanging keys or creating
a network interface. The AP may retain transient state until timeout.

NETDIAG /WLAN /EAPOL 54657374 also requires timing from the fresh
beacon before sending either management request. The beacon interval
must fit the 250 ms listening window. One TIM with a nonzero DTIM
period and a smaller count is required. After AP acceptance and the
slot-one TX completion, the driver programs the next beacon boundary,
then a same-channel associated RXON with the assigned AID, legacy ACK
rates and hardware decryption disabled. It restores the bounded TX
power setting. All three commands require separate firmware replies.

The first EAPOL-Key message can arrive after the AP accepts association,
even before the TX completion or during firmware setup. The driver
waits up to 500 ms more if needed. A matching 2.4 GHz PHY must immediately
precede a good legacy From DS frame with matching station, AP and source
addresses, an EAPOL LLC/SNAP header and a supported message-one descriptor.
Only a presence result and the AID are reported. This message is
unauthenticated. The test sends no EAPOL response and closes the radio.
A timeout cannot establish whether the AP sent anything. Associated
RXON and firmware filtering remain unverified on hardware.

The separate [offline WPA2 check](DEADCTL.md#offline-wpa2-client-check)
exercises the user-mode four-way exchange with fixed synthetic packets.
The initial profile accepts a single PSK AKM and CCMP-128 pairwise and
group ciphers, EAPOL versions 1 or 2 and RSN descriptor version 2. A
22-byte AP RSN element with capabilities is required. The protected key
data must contain the same RSN element followed by one GTK and optional
padding. Mixed AKM lists, required PMF, SAE and group rekeying are outside
this profile. Duplicate third messages can obtain a repeat reply, but
only one key bundle can be released after confirmation of the current
fourth message. The offline check accepts no passphrase, key or captured
traffic as input.

The explicit [paired WPA2 test](DEADCTL.md#one-wpa2-exchange) uses
the same client in the kernel with portable AES. It requires the
development boot and Intel lab. A fresh matching beacon must confirm
the supported RSN element before any management TX. The diagnostic
keeps the radio until the exchange succeeds, fails or reaches its
two-second handshake deadline after associated receiver setup.

Q0 slots 2 through 5 each hold one non-QoS message two or four,
including responses to peer retries. Every retry table entry uses
chain A for this operation. Only one ticket is outstanding. A completion
already queued before submission cannot confirm a transmission. The
client can hold one early third message until firmware acknowledges
the second. It checks the MIC, replay counter, wrapped key data and
the AP's exact RSN element before sending the fourth message.
A successful diagnostic requires the matching fourth-message TX
completion and clean radio shutdown. This does not confirm that
the AP authorized its data port.

The software client takes one outstanding EAPOL reply at a time.
Only a matching successful completion of the fourth message enables
the data path. Repeated messages do not reset packet numbers. The
software CCMP-128 path accepts three-address unfragmented non-QoS
frames with RFC 1042 encapsulation for IPv4, IPv6 and ARP. It supports
an Ethernet payload of 1 to 1500 bytes. The AP receives even broadcast
uplink traffic under the pairwise key. Downlink unicast and group keys
have separate replay counters, with the group counter initialized from
the key exchange. The receive path checks integrity before publishing
plaintext or advancing a counter. A transmit packet number stays spent
after an aborted submission. A new key is required at the 48-bit limit.
The data path is exercised with synthetic DVM notifications. The
diagnostic discards the station and keys at the end of the exchange.
The separate [connect operation](DEADCTL.md#keep-the-wireless-receiver-active)
keeps the associated receiver, DMA rings and installed keys in the
kernel under the calling process. Each network service turn handles
up to 16 notifications. Matching beacons and authenticated data refresh
a three-second timer. Statistics notifications do not refresh it.
Five consecutive missed beacons reported by firmware, a matching
disassociation or deauthentication, timeout, RF block or device fault
stop the receiver. Explicit disconnect and process exit also release
the link. A failed shutdown retires the device.

The receiver counts accepted and rejected CCMP frames and clears the
temporary Ethernet buffer. In lab mode the [wireless DHCP test](DEADCTL.md#test-wireless-dhcp)
delivers authenticated Ethernet packets to a private IPv4 client. It
uses the shared DHCP, conflict detection and gateway checks. Disconnect
or loss of the link discards the client. The desktop interface table and
application routes remain unchanged in lab mode. The desktop Wi-Fi
profile instead publishes the same client to IP Helper, Winsock and DNS
after a successful four-way handshake.

The first protected Q0 data descriptor follows the last EAPOL reply.
The descriptor index wraps modulo 256. One 2048-byte command buffer
occupies the upper half of the existing command page. A 1500-byte
Ethernet payload produces a 1548-byte encrypted MPDU. Firmware must
return a matching non-aggregate TX completion before buffer reuse.
A negative acknowledgement counts as failed and consumes the packet
number. A stale completion or one second without completion stops the
link. Only the kernel client supplies packets. The lab accepts no
user-provided frame bytes.

Tests 5 and 6 use profile 2 even when run first. The optional
`NETDIAG /WLAN /ALL` clears the table and runs 2, 6, 5, 1, 3 and 4
in that order, skipping 6 if 2 failed. This puts discovery ahead of the
experimental power profiles. A pass refers only to the listed stopping
point. These tests cannot connect to a network.

For test 6 and the scan boot entry the driver sets the adapter's
L0s timing workarounds, maximum flow-handler wait threshold, HAP wake
and L0s disable controls before requesting the runtime clock. The PCIe
root port is untouched. After the DMA clock request, it disables
L1-Active before publishing the runtime receive ring. It enables the
flow handler's scheduler retry accounting and turns off chain extension
while the command scheduler is idle. Only the command TX queue is enabled.

Shutdown verifies the queue and scheduler before restoring their
settings. L1-Active restoration requires a confirmed engine stop.
PCI DMA revocation and processor reset are attempted even on failure.
The driver restores the saved link control fields in reverse order.

The test 6 table shows the current request's phase, channel count,
command size and number of channels completed in earlier requests.
`Q4` shows the command queue read pointer and `RX` the closed receive
index around that scan. Both can advance without a valid scan reply.
While waiting for scan replies the driver checks the interrupt and RF
state and services the receive ring. It leaves the queue pointer and
flow-handler status registers alone. After completion or the reply
deadline a final sample checks GP, the firmware mailbox, transmit
status and errors, and Q4. A stop failure also shows the queue and
scheduler readbacks. An unavailable peripheral sample is shown as `FFFFFFFF`. No frame bytes or SSIDs enter this table.

On a DMA hardware interrupt during a posted scan, the driver snapshots
the flow-handler interrupt register before processor halt. If the MAC
is accessible it also reads TX error, TX status, FIFO 7 credit and
buffer status in order, stopping at the first unreadable register.
These values describe the time of fault handling. An interrupt may end
the wait before a final queue sample. No DMA register read can establish
a firmware ACK.

The driver rejects both `A5A5A5A1` and the observed `A5A5A5A2` before
testing register bits. On a final read failure the table shows the time
of the failed observation and the Q4 pointer before posting. The time
does not establish when the peripheral became inaccessible.
The driver retries failed access checks up to three times with a
50 microsecond delay. It never resubmits the scan during recovery.
If access returns only after processor hold, the scan still fails.
Further lab runs require confirmed shutdown and register restoration.

Use `NETDIAG /WLAN /REPORT` to redisplay the table until reboot.
`P` identifies the setup profile. `Cal` shows the accepted record count
and operation mask. `NETDIAG /WLAN /TEST 3` repeats just test 3 and
replaces its row. `NETDIAG /WLAN /RESET` checks and resets the stopped
radio processor, clears the current trace and keeps the table. The
ordinary `/RETRY` path is separate from these commands.

Lab mode pins 45 pages per prepared controller plus nine pages for the
optional management ring and command, up to 54 pages per controller for the boot.
The receiver tests remain available if the optional allocation fails.
Each run checks PCI ownership, disabled bus mastering, idle state,
interrupt masking and processor reset before clearing the allocations. The driver restores the changed register fields at teardown.
An RF block stops the batch. Turn wireless on before retrying. An
unconfirmed stop, reset or restoration retires the controller for the
boot. The retained report remains readable even then.

`NETDIAG /WLAN` reports the last startup test outcome, including INIT
timeouts, invalid replies, missing command acknowledgement, no results,
incomplete results, exhausted receive slots and runtime replay errors.
The INIT record count remains visible if a later runtime command fails.
The INIT or Runtime RX line lists hexadecimal message IDs in arrival
order. A following line identifies the most recent startup command and
matching reply header. The INIT operation mask can include partial
results. Runtime retains the mask of the validated INIT records
provided for replay. It does not imply successful replay. These lines
exclude scan traffic.
An unsolicited temperature notification (62) may arrive between commands.
It does not satisfy a command wait. The separate scan lines show the last
band attempted, queue index, validated progress, and the last control
event (80 request reply, 82 start, 83 channel result, 84 completion).
A status word is meaningful only for a well-sized event. The driver
reports shutdown failures separately from earlier command errors.
Partial results and failed teardown never publish network names.
The displayed factory calibration version is independent of test success.
No result indicates a wireless connection. Board and switch diagnostics
remain available with missing, rejected or RF-blocked firmware.

See the [wireless and multi-adapter checks](audits/wlan.md).
