# USB mass storage verification

The [hardware profile](../HARDWARE.md#usb-mass-storage) describes the
admission rules and current limits.

## Standard EHCI and xHCI write checks

The standard BIOS image before this change booted with
`command=usb-fat32-write` but mounted an eligible 64 MiB EHCI disk
read-only. The updated image passed the following QEMU/KVM checks with
disposable images. Run each command again without `--ehci` for xHCI.
Use a Linux host with usb-redir, dosfstools, mtools, sfdisk and the
build's `target/user/winver.exe`.

```sh
python3 scripts/verify_usb_write.py path/to/boot.iso --kvm --ehci --faults --work-dir /var/tmp
python3 scripts/verify_usb_write.py path/to/boot.iso --kvm --ehci --partitions --work-dir /var/tmp
```

* Default boots preserved the disk images. With **W**, Notepad saved
  changes on the original and replacement disks. Offline checks confirmed
  file contents and unrelated files. The protected disk and the volume
  with 2,049 entries retained their hashes. All whole-disk images and
  extracted target partitions passed `fsck.fat -n`.
* MBR and GPT saves preserved every byte outside the selected partition.
  Active MBR, read-only GPT and mismatched hidden-sector siblings mounted
  read-only. Running a program from a sibling blocked eject until the
  process exited. Successful eject removed all views until reconnection.
* Refusing the initial cache synchronization left the disk mounted
  read-only with no writes. Invalid status tags after a write or full
  batch (16 KiB EHCI, 32 KiB xHCI) and a failed flush after a write
  each withdrew the disk without replay. A rejected eject flush returned
  error 1117 and withdrew the disk without reporting successful ejection.

The Windows x64 workspace library suite passed 826 tests with 15 ignored.
The guest checks used ISO SHA-256
`6925CAFA2F12560EAE7237369815A23043C2F3D96823A92FC665BED753C54E42`.
Physical devices and abrupt power loss remain untested.

## USB taskbar indicator

Run `python3 scripts/verify_usb_write.py path/to/boot.iso --kvm --tray`
for xHCI and repeat with `--ehci` for EHCI. The preceding image failed the
startup icon check with a mounted EHCI disk. Both controllers passed on
the updated BIOS image. Clicking the icon selected the drive in My Computer
and Eject succeeded without a separate selection. The icon disappeared
after eject, returned on hotplug, stayed visible with two drives and
after removal of one, then disappeared after the final unplug. Attaching
an unformatted disk left it hidden.

A separate EHCI run with **W** and two writable FAT32 disks showed both
USB drives selected and the system disk unselected. The network panel
and audio menu opened independently and closed with Escape. Selecting
one drive with the keyboard and clicking Eject left the second drive
and the icon visible.

## Reproduce

The original checks below cover the first P2 implementation on top of
the uncommitted [USB input work](usb-input.md) at `9fef138`.

Run `cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc`
on the build host. There were 463 passes, 15 ignored tests and no failures.
The transport tests exercise full-, high- and SuperSpeed endpoint geometry,
descriptor truncation, duplicate directions, invalid companions, command
lengths, byte order, status tags, residue, phase errors and sector geometry.

Build the release kernel and desktop. On Linux, run
`python3 scripts/verify_xhci.py --kvm --receiver` with QEMU and usb-redir.
The script creates fresh images and attaches storage read-only. There is
no host disk passthrough. The BIOS test ISO used rebuilt kernel and desktop
binaries, unchanged cached resource objects and verified x64 and x86 PE
contracts. Its SHA-256 was
`8B48153F79C30BD9442639EBB891C3244A8434BA40CD8E705A748059EA010332`.

## Observations

* Before the driver change, QEMU reported interface 08/06/50 and stopped
  cleanly. The guest produced no storage checksum and the new check failed.
* The SuperSpeed fixture has 16,384 sectors and one MBR partition at
  LBA 2,048. Forty individual reads and one four-sector read ending at
  the final LBA matched the host FNV-1a digest `72ea8268`. The guest
  rejected unaligned, out-of-range and write requests. The backing
  image retained its original SHA-256.
* With PS/2 disabled, the desktop mounted the partition as read-only D:.
  Run started `D:\USBTEST.EXE`, a renamed copy of the built Winver binary
  present only on the test disk under that name. Notepad opened
  `D:\README.TXT` and the wheel moved the numbered text three rows and
  back. My Computer listed the files and a double-click on the executable
  opened About DeadOS. Enter closed it and the process retired its mappings.
* After disk removal, the slot was released and Win+R still worked.
  A separate desktop boot mounted the unpartitioned FAT16 fixture with
  the keyboard and mouse connected through a hub.
* Two additional shutdown checks used the Start menu with the disk
  still mounted. For both the whole disk and the MBR fixture the USB
  disk and xHCI controller reached Stopped. The partitioned guest also
  retired its single mounted partition and stopped its child device.

## Desktop insertion, removal and replacement

The original boot-only implementation enumerated an 08/06/50 device
inserted after the desktop appeared, but the new test timed out waiting
for a D: mount. The updated test uses a USB keyboard and mouse with PS/2
disabled and starts with no disk on the controller.

* Open My Computer, insert a read-only MBR FAT16 disk on port 4 and wait
  for D: to appear without refreshing. Open the drive and read
  `D:\README.TXT` in Notepad.
* Start `D:\USBTEST.EXE` and unplug the first disk with the application
  still visible. The drive disappears from My Computer while Winver keeps
  running. The controller releases the USB slot, Winver exits with status
  zero and retires its mappings, then the kernel releases the letter.
* Insert a second disk on the same port. Both use the same capacity,
  FAT serial, filenames, file IDs and lengths. D: returns automatically.
  Notepad shows "Data from replacement disk." in place of "Read from USB
  mass storage." The automated check compares the text regions. Both
  backing images retain their original SHA-256 after removal.

A separate run moved the second insertion ahead of Winver's exit and
waited 1.1 seconds with the old program open. The old letter remained
reserved. Closing Winver allowed the replacement to mount on D: without
another insertion. The full 11-boot xHCI suite also passed, including
the composite receiver and hub input checks. Shutdown was repeated with
a whole disk and with a partitioned disk still mounted.

The updated workspace library run passed 466 tests with 15 ignored.
New checks cover rejection of a stale PnP ID, delayed letter reuse
through open directory, image and section references, and delivery to
each top-level window.

The BIOS ISO for the replacement test used the rebuilt release binaries
and unchanged cached resource objects. Its SHA-256 was
`C80AE0EEED6F0D61F053EA31EE88EEC9AD2D2BA740D245D9C890A02A56A44EB2`.

## Bulk-Only Transport recovery

Run the same guest suite with `--kvm --receiver`. The high-speed disk in
`scripts/usb_bot.py` serves the read-only fixture from memory using the
usb-redir protocol. It checks the control requests, endpoint addresses,
command contents and tag change on replay. Before recovery was implemented,
a single status stall on the LBA 1 read produced xHCI completion code 6,
residual 13 and a failed partition probe.

* The verification guest encountered 11 injected faults. These covered
  command, data and status stalls, two consecutive status stalls, short
  data and status packets, a mismatched tag, a phase error and a nonzero
  residue on success. A trace recorded nine class resets, thirteen IN
  halt clears and nine OUT halt clears. The peer substituted zero bytes
  for selected failed reads. The final 44-sector digest matched
  `72ea8268` and the controller stopped DMA.
* Three USB-keyboard desktop boots withheld the mount after an error on
  LBA 1. A persistent phase error stopped after two attempts. A stalled
  class reset and a valid failed command each stopped after one. The
  driver retired the disk in all three cases and Win+R opened Run.
* A separate desktop check used the recovery ISO and enabled faults after
  the first compositor present. The peer stalled the first data transfer
  for LBA 2193 and returned a phase error, then mismatched the tag on
  LBA 2198. Notepad displayed the numbered text in `D:\README.TXT`,
  and `D:\USBTEST.EXE` opened About DeadOS. Both exited with status zero,
  retired their mappings and left D: mounted.
* All 15 QEMU/KVM boots passed, including the existing hotplug, hub and
  composite HID cases. The workspace library run passed 468 tests with
  15 ignored. The new tests distinguish a failed command with legal residue from a transport
  error and check reset and halt requests for nondefault endpoints.

The BIOS recovery test ISO used rebuilt release binaries and unchanged
cached resource objects. Its SHA-256 was
`6D928AD5DBB3DA85836B9AD46AF9C4CADE0E77D5AE6625F20A19A28DD1466A8E`.

## Experimental FAT32 write verification

Use a normal release BIOS ISO with the experimental menu entry. Run
`python3 scripts/verify_usb_write.py <iso> --kvm --faults` on Linux
with QEMU, usb-redir, dosfstools and mtools. The test creates new
64 MiB unpartitioned FAT32 images. It never uses host block devices.
The old kernel mounted both the writable and protected test disks
read-only and failed the writable D: assertion.

The host library suite passed 471 tests with 15 ignored. New checks
cover write direction, transfer bounds, protection and synchronization
commands, plus removal while a writable section and file are open.
All 15 existing xHCI verification, hotplug, recovery and HID guest boots
also passed on the updated kernel.

* A normal boot kept both drives read-only. In the experimental boot,
  Notepad changed `D:\NOTE.TXT` and saved it with Ctrl+S. The guest
  removed the first device after the editor exited, assigned D: to the
  replacement and saved a second edit. E: stayed read-only on a protected
  disk and again after replacing it with a writable disk with nine root
  files. Start menu shutdown stopped both disks and the controller.
* After guest exit, `mtype` confirmed the saved contents. All eight
  images in the two runs passed `fsck.fat -n`. The protected disk,
  the nine-file disk and all default-boot images kept their initial hashes.
* The opt-in rerun on the same ISO changed the replacement file to 150
  numbered lines. Notepad inserted a five-byte prefix at the beginning.
  The final 5,555 bytes matched byte for byte after shutdown, crossing a
  page boundary and the four-sector command limit. All four disks passed
  the filesystem check again.
* Two additional desktops used separate in-memory copies of freshly
  formatted disks. One peer accepted write data and replied with the wrong
  tag. The other rejected the first cache synchronization after data was
  written. Both reported failure and withdrew the disk. The peer rejected
  any further bulk request to catch unintended retries.

The FAT32 test ISO used rebuilt release binaries and unchanged cached
resource objects. Its SHA-256 was
`94A4C197EDC61DAAF7B6C7C26C78E1F1B2A7DAF81EDE442EEE5EA9D6E604DA31`.

These runs cover QEMU xHCI under KVM. Physical devices, removal during
an active write and controller timeout recovery remain unverified.

## Partition writes and logical ejection

The USB eject test ISO used rebuilt release binaries with unchanged
cached resource objects. SHA-256 was
`540177BEF80A38FED6774F5744C8315774959BAC2FCCDC080C2F6C3DF00809CE`.

All 15 guest boots in the xHCI regression suite also passed, including
USB-only input, storage hotplug, hub and transport recovery checks.
The x86-64 Windows host library run passed 472 tests with 15 ignored.
The additional range test covers the final sector, a transfer crossing
the end, misalignment, arithmetic overflow and excluded partition types.
The volume tests check busy roots, images and sections without hiding
names or revoking write permission on a failed preflight.

On Linux with QEMU/KVM, dosfstools, mtools and sfdisk, run
`python3 scripts/verify_usb_write.py <iso> --kvm --partitions`.
Each boot creates a private disk with 64 MiB FAT32 partitions separated
by gaps. The test copies the built Winver executable from
`target/user/winver.exe` to the second volume.

* With the experimental boot option, Notepad saved five bytes on D:
  on both MBR and GPT. The active MBR sibling and the GPT sibling with
  the read-only attribute stayed read-only. A third GPT volume with
  a mismatched BPB hidden sector count also mounted read-only while
  D: remained writable. The normal MBR boot kept both volumes read-only
  and refused ejection of C: with error 50.
* Ejecting D: with Winver running from E: returned error 32. The busy
  dialog left all drive letters in My Computer. After closing Winver,
  retrying the toolbar command removed all letters together and showed
  Safe to Remove Hardware. A replacement on the same port acquired D:.
* After QEMU exited, mtype checked NOTE.TXT and fsck.fat -n checked the
  edited volume. Hashes of all bytes outside the first partition matched,
  including the other volumes, gaps and partition tables. On the normal
  boot the first partition also matched its original image.
* The whole-device and fault suite above now includes a fifth boot. An
  in-memory peer accepted the probe barrier and failed the eject barrier.
  The drive disappeared, Explorer displayed a warning and the request
  returned error 1117. There was no safe-removal confirmation, retry or
  subsequent bulk traffic.

These tests cover logical removal on emulated xHCI. They do not measure
physical device cache behavior, unplug during a write or port power control.

## Writable FAT32 subdirectories

The FAT32 directory and VFAT record layout follows the
[Microsoft FAT specification 1.03, pages 24-30](https://www.pcjs.org/documents/papers/microsoft/MS_FAT_OVERVIEW_103-2000-12-06.pdf#page=24).
Run `python3 scripts/verify_usb_write.py <iso> --tree --kvm` with QEMU,
dosfstools and mtools. The previous eject ISO mounted the fixture read-only
and failed the initial writable drive assertion. The release tree test ISO
used unchanged cached resource objects. Its SHA-256 was
`D01D8A2D5782AC6FC2635D1160FCAB42670A22C3B0B35E74E39951800DF58291`.

* Two QEMU/KVM desktops mounted the same disposable 64 MiB image
  sequentially with the experimental boot option. On the first boot
  Notepad changed `D:\Project Notes\long document name.txt` from
  `before` to `saved`. CMD created `Project Notes\new folder`.
* The second boot rediscovered the tree. Notepad inserted `again`
  at the beginning of the file. CMD created `after reboot` inside the
  folder created during the first boot. Both sessions ejected the drive
  successfully through My Computer.
* After each VM exited, `fsck.fat -n` passed, `mdir` found the new folder
  and `mtype` confirmed the expected nested contents and unchanged root
  file. The five whole-volume and fault scenarios and three partition
  scenarios also passed with the rebuilt binaries.
* The Windows x86-64 host suite passed 475 tests with 15 ignored.
  Checks include duplicate leaf names in separate folders, short alias
  collisions, same-directory replacement and rename, directory removal,
  a 255-character name that forces parent growth, rejection of a wrong
  parent pointer and namespace rollback and withdrawal.

This does not verify physical devices, power loss during directory edits
or full Windows filename behavior.

## Writable FAT32 catalog capacity

The catalog test ISO used rebuilt release binaries with unchanged cached
resource objects. Its SHA-256 was
`4DA4DA4626B23390D332F07E9FAFAF627F9EB6BC9E971FBA52173325728C403F`.
The previous tree ISO mounted the 254-entry test disk read-only and
failed the writable D: assertion.

The Windows x86-64 host suite passed 477 tests with 15 ignored. A sparse
FAT32 test filled 256 catalog slots, including 255 long names competing
for the same short prefix. It checked the three-digit alias, rejected an
extra create without changing any sector, edited and renamed a file at
capacity, deleted and reused a slot with a fresh ID, and remounted with
both insufficient and sufficient budgets. A separate check exercised
the shared budget while preserving each volume's eight reserved slots.

Ten QEMU/KVM guest boots passed with the updated binaries.

* `scripts/verify_usb_write.py <iso> --tree --kvm` added 251 short root
  files to the nested fixture. Two boots grew D: from 254 to 256 entries.
  After each ejection and guest exit the host checked all 251 files,
  the root note, nested edits, created folders and the sibling disk hash.
  Both filesystem checks passed. The file count printed by fsck.fat
  includes the volume label, which does not consume a catalog slot.
* With 254 entries on D:, a 16-entry E: mounted writable. With 255 on
  D:, an 18-entry E: exceeded the remaining budget and mounted read-only.
  The screenshot after ejection showed E: still present.
* `--faults --kvm` passed the two whole-device boots and three injected
  failures. The oversized fixture now contains 257 files. Its read-only
  fallback preserved the disk hash. `--partitions --kvm` passed all three
  MBR and GPT cases, including byte checks outside the target partition.

No physical USB device or power-loss case was tested.

## FAT32 files up to 32 MiB

The previous catalog ISO created `D:\LARGE.BIN` but failed the first
8,400,953-byte WriteFile call (probe check 4). The initial fix passed
the same x64 probe, including mapped changes at offsets 8 MiB minus one,
8 MiB and the last byte, followed by a read-only reboot.

The Windows x86-64 library suite passed 478 tests with 15 ignored.
The sparse FAT32 test used 512-byte clusters and a full 65,536-cluster
file. It rejected a replacement with insufficient space and a file one
byte over the limit, then checked the old contents at three boundaries
after remount. Shrinking the file and deleting it survived further
remounts.

Build the extended x64 probe on the Windows host from the repository root.

```powershell
rustc --edition 2024 --target x86_64-pc-windows-msvc --crate-name deados_bindings --crate-type rlib -C panic=abort -O user/bindings/src/lib.rs -o target/libdeados_bindings.rlib
rustc --edition 2024 --target x86_64-pc-windows-msvc --extern deados_bindings=target/libdeados_bindings.rlib -C panic=abort -C link-arg=/entry:start -C link-arg=/subsystem:windows -O scripts/fixtures/usb_large.rs -o target/large.exe
```

Pass the probe to the existing Linux QEMU/KVM harness with
`python3 scripts/verify_usb_write.py <iso> --large <large.exe> --kvm`.
The harness places the executable on a disposable 96 MiB FAT32 disk.
It launches the probe through Run, waits for a successful process exit,
then selects the drive and uses Eject in My Computer. Each boot ends
before the host inspects the image or starts the next VM.

The large-file test ISO used rebuilt release binaries with unchanged
cached resource objects. Its SHA-256 was
`93C7F71DBD0D2C0BC479E7B598D01D1DA820CA70B968734643EC0EE96095699D`.

* The first guest wrote 8,400,953 bytes, truncated to 4,097 bytes and
  wrote 33,554,432 bytes in one call. A one-byte append failed. The
  probe changed three bytes through a writable mapping, flushed it and
  verified the entire file. The serial log recorded 16,773,120 bytes
  read from disk during mapped publication with the 16 MiB cache.
* A second opt-in boot imported the existing large file. A third boot
  mounted the same disk read-only. Each read the last byte through a
  read-only mapping and checked all 32 MiB through ReadFile. Both exited
  with status zero and retired their mappings.
* After each boot, `fsck.fat -n` passed and `mtype` matched the full
  expected pattern and the unchanged NOTE.TXT. The read-only boot also
  preserved the SHA-256 of the entire disk.
* Ten more boots using the same release binaries passed the `--tree`,
  `--partitions` and `--faults` suites. The remount screenshot showed
  `againsaved` in Notepad. The partition tests included busy ejection
  and reinsertion. Injected write, flush and eject failures withdrew the
  affected drives.

These tests cover QEMU xHCI and USB mass storage with KVM and 1 GiB
of guest RAM. Physical USB devices and power loss remain untested.

## Writable FAT32 volume capacity

The previous large-file ISO fell back to a read-only D: with writes
enabled on a 32 GiB disk. Its FAT32 filesystem had 1,048,318 data
clusters. The writable bitmap previously covered 262,144.

The capacity test ISO used rebuilt release binaries with unchanged
cached resource objects. Its SHA-256 was
`84CE2AF1BDDA71F65266B0AD6F6C77E95F9F6CD9F3B3572498FE1EE36D151B1D`.

The Windows x86-64 library suite passed 479 tests with 15 ignored.
The new sparse FAT32 test placed a root and a fragmented file above the
old cluster limit. It checked the read across the fragment boundary,
replacement, release of both high clusters and remount using a recycled
map. A short bitmap, orphaned high cluster and mismatched mirror all
prevented admission.

Run `python3 scripts/verify_usb_write.py <iso> --capacity 32 --kvm`
with each size below. QEMU used disposable sparse whole disks with
512-byte sectors and 32 KiB clusters. The harness checked both the raw
device capacity and the FAT volume length reported in its boot sector.

| Disk size | FAT32 data clusters | Retained map bytes | 4 KiB pages released at eject |
| --- | ---: | ---: | ---: |
| 16 GiB | 524,158 | 65,520 | 16 |
| 32 GiB | 1,048,318 | 131,040 | 32 |
| 64 GiB | 2,096,638 | 262,080 | 64 |
| 128 GiB | 4,193,278 | 524,160 | 128 |

All four guests mounted D: writable. Notepad replaced NOTE.TXT and My
Computer ejected the drive. The 128 GiB screenshots showed the saved
text and the Safe to Remove Hardware dialog with D: gone. After each VM
exited, `mtype` confirmed the five saved bytes and `fsck.fat -n` passed.

Fourteen additional guest boots used the same release binaries.

* The five whole-drive and fault boots included surprise removal of a
  writable disk, a 257-file fallback to read-only and a shutdown with
  another writable disk attached. The 256 MiB fixtures used 512-byte
  clusters. The logs showed the corresponding 16-page maps returned on
  removal, failed writable admission and shutdown.
* Three partition boots covered MBR and GPT. An additional GPT run
  enlarged the writable partition to 160 MiB. A busy eject returned 32
  and retained its ten-page map until Winver exited and eject succeeded.
  Bytes outside the target partition remained unchanged.
* The two nested catalog boots and three 32 MiB transfer boots passed,
  including the writable and read-only remounts.

These checks used QEMU xHCI and USB mass storage with KVM and 1 GiB RAM.
They do not cover physical drives, power loss or a nearly full large
volume. Directory, file-size and catalog limits still apply.

## USB transfer size and copy time

The baseline was the capacity ISO above. The updated ISO used rebuilt
release binaries with unchanged cached resource objects. Its SHA-256 was
`271F53690329CEA97EE4EB748ECF9F11CE7B2E52684A049CFA6AF0805D481C23`.

Build the x64 benchmark on the Windows host, using the same bindings
rlib as the large-file test.

```powershell
rustc --edition 2024 --target x86_64-pc-windows-msvc --extern deados_bindings=target/libdeados_bindings.rlib -C panic=abort -C link-arg=/entry:start -C link-arg=/subsystem:windows -O scripts/fixtures/usb_throughput.rs -o target/bench.exe
```

Run `python3 scripts/verify_usb_write.py <iso> --throughput <bench.exe> --kvm`
for each build. Both used the same Proxmox host with QEMU xHCI, one
virtual CPU, 1 GiB RAM and an emulated USB mass storage device. The
benchmark ran separately from the other guest tests. Each sample used
a fresh VM and 64 MiB FAT32 fixture with an 8,389,120-byte input.
The extra 512 bytes exercise the short final command.

QueryPerformanceCounter measured from before VirtualAlloc through
VirtualFree. The read included open, a single ReadFile and close.
The write included creation, WriteFile, FlushFileBuffers and close.
The measurement excluded boot, volume validation, recording the
timings and ejection. The source was new to the guest file cache.
Mount validation had already read the media and host caching was
enabled. After each ejection and VM exit, fsck.fat passed and both
files matched the generated bytes in full.

| Maximum command | Copy time in ms, three runs | Median ms | Median read MiB/s | Median write MiB/s |
| --- | --- | ---: | ---: | ---: |
| 2 KiB | 2,563.154 / 2,774.643 / 2,599.906 | 2,599.906 | 6.568 | 5.860 |
| 32 KiB | 712.798 / 754.248 / 782.520 | 754.248 | 23.672 | 19.555 |

The median copy took 71% less time. These measurements cover the
combined transport and write grouping changes in QEMU/KVM. Physical
USB throughput and sustained operation under input load remain untested.
The controller pins 15 additional 4 KiB pages for payload and alignment.
The replacement path has a bounded 32 KiB staging array, up from 4 KiB.

The Windows x86-64 library suite passed 482 tests with 15 ignored.
New checks covered all page offsets within a 64 KiB boundary, full
READ(10) and WRITE(10) command encoding, final LBA overflow, fragmented
destination runs, zero padding and source failure before and after the
first batch.

Fifteen further boots with the updated binaries passed the storage
regressions in `scripts/verify_usb_write.py`.

* `--faults` covered the two whole-disk cases and four injected failures.
  The new case supplied a wrong status tag after accepting a full 32 KiB
  data-out transfer. The disk was withdrawn without replay or submission
  of the remaining short write. The original single-write, flush and
  eject failures were also contained.
* `--partitions` covered three MBR/GPT boots with busy ejection,
  reinsertion and host checks outside the selected extent.
* `--large` covered the 32 MiB transfer, mapped edits and both writable
  and read-only remounts in three boots. The two `--tree` boots and
  `--capacity 128` also passed.

The 15 boots in `scripts/verify_xhci.py --kvm --receiver` passed. The
read-only fixture checked 40 individual sectors followed by 65 sectors
ending at the last LBA. The latter request split into a 32 KiB command
and a 512-byte tail. The synthetic peer injected 12 faults, including a
short reply to that full command. The recovered digest was `6a22decc`
and controller DMA stopped. Desktop tests exercised hot removal and
drive-letter reuse, direct and hub input, composite receivers, scrolling,
Run and Start menu interaction. The screenshot of USBTEST.EXE showed
About DeadOS over the open D: window.

This gives 33 successful guest boots with the updated binaries,
including the three timed copies. The three baseline boots are separate.

## Writable FAT32 trees with 2,048 entries

The previous throughput ISO mounted the 2,046-entry D: fixture read-only.
The serial log reported `FAT lazy D entries=2046` and the writable-mount
assertion failed. The new test ISO used rebuilt release binaries with
unchanged cached resource objects. Its SHA-256 was
`CDD2F2242184FEB486EDA38659AE392BCA1FF1136740E8D12DA450C9ED2C9405`.

The Windows x86-64 library suite passed 485 tests with 15 ignored.
The new tests checked four-digit alias generation, failed allocation at
256 entries, stable IDs on growth, reuse of a partially populated block
after rejected import and a full 2,048-entry tree. At capacity, a failed
create left all sectors unchanged. A save to the last file survived
remount, and deleting it allowed another creation without a new loan.

QEMU/KVM verification used disposable disks and the release binaries.

* Four `scripts/verify_usb_write.py <iso> --tree --kvm` boots grew one
  volume from 256 to 258 entries and another from 2,046 to 2,048. Notepad
  saved a nested long-name file on each boot. The second boot opened the
  previous text and saved the combined text. CMD created one folder per
  boot. Ejection released one and seven catalog blocks respectively.
  After each guest exited, the host checked the folders, edited file,
  root note, all 253 or 2,040 filler files, sibling hash and `fsck.fat -n`.
  The filesystem checker includes the volume label in its count.
* With 2,046 entries on D:, the 16-entry E: mounted writable. With
  2,047 on D:, the 18-entry E: exceeded the shared budget and mounted
  read-only. My Computer still showed E: after safe ejection of D:.
  The smaller D: allowed both sibling sizes to mount writable.
* Three `--partitions` boots exercised MBR, GPT, busy ejection, replug
  and checks outside the selected partition. Three `--large` boots
  covered shrinking, 32 MiB writes, mapped edits and both writable and
  read-only remounts. The `--capacity 128` boot saved and ejected a
  sparse 128 GiB volume.
* The six `--faults` boots exercised opt-in and default mounts, a
  2,049-entry read-only fallback, write and batch failures, failed flush
  and failed ejection. The rejected mount released all seven extra
  catalog blocks and its ownership map. The original disk hash matched
  after the guest shut down.
  A second six-boot run used 257 entries on both writable D: images.
  The serial log confirmed the release of one block after surprise
  removal and one at shutdown. The host verified the 256 unrelated
  files on each image and checked the saved notes.

These 23 guest boots used the final binaries. The previous ISO and
development runs are excluded. Physical USB devices and power loss
were not tested.

## FAT32 directories up to 128 KiB

The previous catalog ISO rejected D: with `Unsupported` when its root
and a nested directory both exceeded 32 KiB. E: mounted normally. The
new test ISO used rebuilt release binaries with unchanged cached resource
objects. Its SHA-256 was
`AA0218A40409A27EFA97AEE9AAAAE4F898D05F576DC61176468BDC29AAC332D2`.

The Windows x86-64 library suite passed 487 tests with 15 ignored.
A sparse FAT32 volume grew a fragmented directory to 4,096 occupied
slots using names up to 255 characters. A create and a rename that
needed more space failed without changing any sector. Saving the last
file after the failed rename preserved its name and data. A read-only
remount enumerated and read that file using the last slot. A writable
remount reused the slot after deletion. Both profiles rejected a damaged
long-name checksum in the last sector and a directory chain one sector
over the limit. Geometry checks still accepted 32 KiB clusters and
rejected 64 KiB clusters.

Each drive's fixed workspace now includes two 128 KiB directory buffers
and their chain tables. This adds about 1.76 MiB across eight drive slots.
A successful edit swaps the two references after flushing. Grouped reads
use the same contiguous-run logic as file data.

Seventeen QEMU/KVM boots with the updated binaries passed using private
test images and `scripts/verify_usb_write.py`.

* Four `--tree` boots covered catalog growth and the 2,048-entry limit.
  The large fixture placed 1,022 short files in the root and 1,021 in
  Project Notes. The edited file's long-name records crossed the old
  32 KiB boundary. Notepad saved the document on both boots, and CMD
  created nested folders. After each eject and exit, the host checked
  the new folders, saved content, root note, every filler file, the
  sibling image hash and the result of `fsck.fat -n`.
* Six `--faults` boots covered default protection, opt-in writes,
  removal, shutdown and four failures. The 2,049-entry fallback image
  included 2,047 files in one directory. The writable import returned
  its loans, the read-only mount succeeded and the disk hash matched.
* Three `--partitions` boots covered MBR, GPT and busy removal. Three
  `--large` boots checked 32 MiB data, mapped edits and both remount
  modes. The `--capacity 128` boot saved and ejected a 128 GiB volume.

The baseline boot is separate. Physical USB media and power loss were
not tested.

## Cross-directory FAT32 file moves

The previous directory ISO passed the name collision check but failed at
probe check 11, the first move from D: into Inbox. The new test ISO used
rebuilt release binaries and unchanged cached resource objects. SHA-256
was `7B2B7BCF61B968C3C2B543D7CFBD5ACA662A25AB972C139464540E303620243C`.

The Windows x86-64 library suite passed 490 tests with 15 ignored.
The new tests moved a 255-character name spanning three sectors in a
fragmented directory. They checked file identity, metadata, data chain,
source slot reuse, missing parents, long and short name collisions and
directory rejection. A full destination left every sector unchanged.
A retry succeeded after freeing space. An injected write failure after
destination publication left the original data chain allocated. The
mount refused further changes and the dirty disk failed readmission.

The guest-only probe builds from the repository root on Windows.

```powershell
rustc --edition 2024 --target x86_64-pc-windows-msvc --crate-name deados_bindings --crate-type rlib -C panic=abort -O user/bindings/src/lib.rs -o target/libdeados_bindings.rlib
rustc --edition 2024 --target x86_64-pc-windows-msvc --extern deados_bindings=target/libdeados_bindings.rlib -C panic=abort -C link-arg=/entry:start -C link-arg=/subsystem:windows -O scripts/fixtures/usb_move.rs -o target/move.exe
```

Run `python3 scripts/verify_usb_write.py <iso> --move <move.exe> --kvm`
with QEMU, dosfstools and mtools. Only use the probe on the disposable
fixture. The first boot moved NOTE.TXT through Inbox to a nested Archive
folder. An open handle read the original bytes after each move. The next
boot moved the file back to the root under a new name. The third boot
rejected a move on the default read-only mount. After each ejection and
guest exit, the host checked the original allocation with `mshowfat`,
all 65,541 data bytes, unrelated files, stale names and `fsck.fat -n`.
The read-only image hash was unchanged.

The three-boot move test passed twice. The second run used the same ISO
with an extended probe that also checked rejection of an explicit
overwrite. Four more `--tree` boots and six `--faults` boots passed,
giving 16 successful QEMU/KVM boots with the updated binaries. The
baseline boot is separate. Neither physical media nor power loss was
tested. These checks do not establish crash recovery.

## Cross-directory FAT32 folder moves

The previous file-move ISO failed check 65 of the extended
`scripts/fixtures/usb_move.rs` probe. It refused a valid move of
Archive into Inbox after the open descendant had been closed. The
updated test ISO used rebuilt release binaries with unchanged cached
resource objects. Its SHA-256 was
`B42F692A802C2682F36511CBAE2CD829165C71252994975A17BD8E9B1C4D9042`.

The Windows x86-64 library suite passed 492 tests with 15 ignored.
The tests placed a grandchild at the 512-unit native path limit and
rejected a move that would add one more unit. Moving into the folder
itself or a deeper descendant left the disk unchanged. The accepted
move preserved IDs and first clusters during the mount. The moved
folder's first sector changed only in the parent link, which returned
to zero on moving back to the root. The child's first sector stayed
unchanged. A fresh mount read the nested data and created another file.

A mismatched parent link failed validation before any write. Separate
faults while writing the parent link and retiring the old name left
the original parent entry on disk. Both faults stopped further mutations
and the driver rejected each dirty image on remount.

The updated `--move` probe uses the build and run commands above. On
the first boot it rejected both cycles and a move with an open descendant,
then moved Archive to `Inbox\Stored reports`. The second boot moved it
to `Restored` at the root and moved the nested report back to the root
as a separate file. The default read-only boot rejected both file and
folder moves. After each ejection and guest exit the host checked stale
paths, the folder contents, the report's allocation and bytes, unrelated
files and `fsck.fat -n`. The read-only disk hash matched.

Four more `--tree` boots and six `--faults` boots passed. The 13
successful QEMU/KVM boots exclude the baseline. Physical devices and
power loss were not tested.

## FAT32 replacement by rename

The previous folder ISO failed check 91 in the updated `--move` probe.
It correctly rejected an open destination but refused to replace it
after the handle closed. The rebuilt ISO used unchanged cached resource
objects. Its SHA-256 was
`494D13837E2F9CC4139953E025855DC23719D46B2CD0995C90614AD39E2D21E4`.

The test follows Microsoft's [MoveFileExW flag definitions](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw)
and [standard rename rules](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information).
It covers the same-volume FAT32 implementation in DeadOS. No native
Windows comparison or POSIX replacement semantics were exercised.

The Windows x86-64 library suite passed 495 tests with 15 ignored.
New checks covered an empty source replacing a fragmented target in a
full directory, source identity, slot reuse and target cluster release, a change
of case across directories, mismatched names and identities, directory
rejection and two chains sharing a tail. Separate failures at destination
publication, source removal and allocation release left the source data
allocated. The driver stopped further mutations and rejected the dirty
images on remount.

The updated `scripts/fixtures/usb_move.rs` probe uses the same build and
run commands as the file-move test. The first boot rejected a collision
without replacement, a directory target and an open target. It then
replaced a 1,048,577-byte file in the same directory and a 4,097-byte
file in a different directory. Each target had already been read.
The open source handle and fresh destination opens returned the new
data. The next boot moved the containing folder and file back to the
root. The read-only boot rejected replacement and left the image hash
unchanged. After each ejection and guest exit the host checked all
65,541 bytes, the original source allocation, stale paths, unrelated
files and `fsck.fat -n`.

Three `--large` boots, three `--partitions` boots and six `--faults`
boots also passed. Together with the three `--move` boots this gives
15 successful QEMU/KVM boots with the updated binaries. The baseline
boot is separate. Neither physical USB devices nor power loss were tested.

## FAT32 Unicode long names

The disk format follows the [Microsoft FAT specification 1.03](https://www.cs.fsu.edu/~cop4610t/assignments/project3/spec/fatspec.pdf)
on long-name entry order, 13 UTF-16 units per entry, terminators and
padding. [Microsoft's file naming guidance](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file)
distinguishes Unicode long names from short aliases. DeadOS still
requires an ASCII 8.3 alias and uses single-unit uppercase comparisons.
There was no native Windows case-table comparison.

The previous replacement-by-rename ISO rejected a FAT32 disk containing
an mtools-authored Japanese filename at mount with `Unsupported`.
The Windows x86-64 library suite passed 498 tests with 15 ignored.
New checks covered exact 13- and 26-unit names, a surrogate pair spanning
two records, a 255-unit name, malformed input, collisions on disk and
unchanged sectors after rejected creates. A separate cache regression
initially matched ASCII S to a cached long s (U+017F) without asking the
read-only provider. It passed after restricting the lazy cache to ASCII
case equivalence and exact matches for other units.

Build `scripts/fixtures/usb_unicode.rs` with the file-move probe commands,
substituting `usb_unicode.rs` and `unicode.exe`. Run with QEMU/KVM,
dosfstools, mtools and a UTF-8 locale on the disposable fixture only.

```sh
python3 scripts/verify_usb_write.py <iso> --unicode <unicode.exe> --kvm
```

The release build reused unchanged resource objects. The Unicode test
ISO SHA-256 was
`92929EB8E62E505E96B006D096BC6FFD6B826258E67314920590D6DD800917F7`.

The first boot opened the imported file, created a folder containing
accented Latin and Japanese characters, wrote a file and renamed it to
a name with an emoji spanning two records. On that boot, a writable
remount and a default read-only remount, the probe opened the file with
different casing, rejected a duplicate create and verified the original
spelling and size through a Greek wildcard search. After each ejection
and guest exit, the host read the payload through both short aliases
and ran `fsck.fat -n`. The read-only disk hash stayed unchanged.

The final binaries passed 15 QEMU/KVM boots across `--unicode` (3),
`--move` (3), `--partitions` (3) and `--faults` (6). Four `--tree` boots
passed before the cache correction and are excluded from this total.
These tests did not cover physical USB hardware, power loss or glyph
rendering in the shell.

## FAT32 short-name lookup

Microsoft documents matching both names in [FindFirstFileW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirstfilew),
the alternate field in [WIN32_FIND_DATAW](https://learn.microsoft.com/en-us/windows/win32/api/minwinbase/ns-minwinbase-win32_find_dataw)
and sharing conflicts in [CreateFileW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew).
These checks exercise DeadOS. They do not compare Windows alias generation
or OEM code-page behavior.

The extended `usb_unicode.rs` probe uses the same build and `--unicode`
commands as above. The previous Unicode ISO failed check 21 when creating
a file through the short folder name. The rebuilt release reused unchanged
resource objects. Its Unicode and alias test ISO SHA-256 was
`3E9EACA962A4288ED1D1822C93026EDF97BF7FAC3DBF5EBF2D13323609C58474`.

On the first boot the probe created a file through a folder alias,
opened it using both spellings and renamed it through its file alias.
That alias stopped resolving. On that boot and on writable and read-only
remounts the new alias returned the saved bytes. An exclusive long-name
open blocked another open through the alias with ERROR_SHARING_VIOLATION.
A long-name wildcard, a short-name wildcard and the exact short name
each returned one result with the original Unicode spelling and the
12-character alias. Each search then reported ERROR_NO_MORE_FILES.
All three offline filesystem and payload checks passed, and the
read-only image hash stayed unchanged.

The Windows x86-64 library suite passed 500 tests with 15 ignored.
New coverage includes two aliases with a common prefix, deletion of
one sibling, bounded expansion, case-sensitive lookup, a new leaf under
an aliased directory, read-only identity and a hand-edited alias without
a numeric suffix. The driver honored the on-disk spelling and rejected
the guessed alias. The QEMU/KVM verification covered 13 successful boots
across `--unicode` (3), `--move` (3), `--tree` (4) and `--partitions` (3),
excluding the failing baseline. Physical devices were not tested.

## FAT32 path conversion and full-length searches

The conversion tests use the documented size and in-place buffer contracts
for [GetShortPathNameW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getshortpathnamew),
[GetLongPathNameW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getlongpathnamew)
and [GetLongPathNameA](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getlongpathnamea).
The 255-unit search bound is a DeadOS implementation limit. No native
Windows behavior comparison was used for this pass.

Before adding the new ANSI import to the probe, the alias ISO passed the
nested Unicode conversions and created a 255-unit FAT32 file. It failed
check 80, the GetShortPathNameW size query for that file. Exact directory
queries and search expressions previously stopped at 128 units.

The rebuilt release reused unchanged resource objects. Both the x86
and x64 KERNEL32 and runtime export tables contain all four path
conversion names. The x64 probe test ISO SHA-256 was
`CE81BE8DEC1F685B560754BF5932B8A669ABBA04342B3FC200C32DDCB28DEC66`.

The Windows x86-64 library suite passed 502 tests with 15 ignored.
Tests covered a 255-unit component ending in a surrogate pair, a
truncated pair, an overlength mask, a short translation buffer, literal
and wildcard matches, the last bytes of the returned directory record
and cursor exhaustion.

Build the current `scripts/fixtures/usb_unicode.rs` with the commands
above. For the 32-bit probe use `i686-pc-windows-msvc` in both rustc
commands and distinct output names for the bindings and executable.
Run `--unicode` once per executable with a new disposable image each time.
Both probes passed a writable boot, a writable remount and a read-only
remount. They round-tripped a nested Unicode path and a 255-unit component
through wide aliases, matched that component literally and with a wildcard,
and exercised Windows-1252 conversion with accented letters. Checks
included size queries, insufficient and exact in-place capacities, a
standalone short name, a stale alias, a missing file and a null input.
The host ran `fsck.fat -n` and read each generated file through its alias
after every boot. Both read-only image hashes stayed unchanged.

Three file-move boots and four nested-directory and catalog-growth boots
also passed. The 13 successful QEMU/KVM boots exclude the baseline.
Physical USB devices were not tested.

## Classic My Computer and file commands

The release used cached, unchanged resource objects. Test an ordinary
desktop ISO with disposable QEMU/KVM disks:

```sh
python3 scripts/verify_usb_write.py boot.iso --kvm --explorer
python3 scripts/verify_usb_write.py boot.iso --kvm --explorer-scroll
```

The writable run opened My Computer from the desktop, selected both
volumes and opened D: from its context menu. The toolbar switched to
Details and back, restoring the original icon pane. The screenshots
showed separate drive, folder, executable, text, image and audio icons,
and a long filename wrapped onto two lines. The command sequence copied
NOTE.TXT into Archive, rejected a second paste with error 80, renamed the
copy, created a subfolder and moved the renamed file into it. Enter on
the delete confirmation kept that file. A separate confirmed deletion
removed the long filename. After safe eject, `fsck.fat -n` passed and
mtools verified both copies and the absence of the old names.

On a read-only FAT32 image with 48 files in one directory, the test
compared the visible grid after Back, Forward, End and Home. Delete,
F2 and Ctrl+Shift+N left the selection intact and the disk hash matched
after ejection. The partition and x64 Unicode probe runs also passed
using the updated drive selection and Eject coordinates.

The initial hotplug run left the USB program behind My Computer when
the drive vanished. The device-change handler now publishes the new
listing without focusing the browser. The storage hotplug exercise in
`verify_xhci.py` then closed the program by keyboard, retired the drive
and verified different contents on a replacement at D:. The USB-only
root-port desktop run also opened the drive and launched USBTEST.EXE
by double-clicking the two icons. Both disks retained their hashes.
These checks cover emulated devices only.

## Explorer multi-selection and folder copy

The first multi-selection guest could not create My Computer. The shared
report control still rejected a window without LVS_SINGLESEL. Removing
that creation check allowed the existing icon, Details and read-only
navigation exercises to open the browser again.

The public contracts used were [list-view styles](https://learn.microsoft.com/en-us/windows/win32/controls/list-view-window-styles),
[LVM_SETITEMSTATE](https://learn.microsoft.com/en-us/windows/win32/controls/lvm-setitemstate),
[LVM_GETNEXTITEM](https://learn.microsoft.com/en-us/windows/win32/controls/lvm-getnextitem)
and [LVN_ITEMCHANGED](https://learn.microsoft.com/en-us/windows/win32/controls/lvn-itemchanged).
Build `scripts/fixtures/list_selection.rs` with the x64 file-move probe
commands above, substituting `list_selection.rs` and `selection.exe`.
Run the executable directly on Windows, then use the identical binary
in the following checks on the host running QEMU/KVM.

```sh
python3 scripts/verify_usb_write.py boot.iso --kvm --list-selection selection.exe
python3 scripts/verify_usb_write.py boot.iso --kvm --explorer-batch
```

The x64 selection probe (SHA-256
`7E277F29A087DF24DCACF1DAFAAB7121BABDCE56E205B4CC8628581B95D3101C`)
exited 0 on Windows 11 24H2 build 26100.8457, non-elevated, and on DeadOS.
Rows are zero-based. Each assertion ran on both systems.

| Operation | Windows | DeadOS |
| --- | --- | --- |
| Select and focus rows 1 then 3 | Selected 1 and 3, focus 3 | Selected 1 and 3, focus 3 |
| Repeat with LVS_SINGLESEL | Selected 3, focus 3 | Selected 3, focus 3 |
| Remove row 0 in either control | Row 2 selected and focused | Row 2 selected and focused |
| Set selection on every row in the multi-select list | 3 selected | 3 selected |
| Clear selection in either control | 0 selected, focus 2 | 0 selected, focus 2 |

The batch exercise used Shift+Left and Ctrl-click to select two files
and a folder, switched to Details and copied all three. The first
destination contained a conflicting second name. Its original contents
survived and no first folder appeared. Pasting into an empty descendant
also failed. A fresh destination received both files, the empty folder,
a nested long filename and the top-level file. Shift+Up selected the
pair for a same-volume move. Two spare files were deleted after one
confirmation. A separate Ctrl+A delete was declined, and a non-empty
folder blocked another request. The checks compared the original and
destination bytes, names and empty directory after ejection.

A second image started with 2,047 of 2,048 catalog entries in use.
Explorer reported one of two operations completed and error 112. Both
originals and the first copy retained their bytes. The second destination
was absent. Both FAT32 images passed `fsck.fat -n`. The existing Explorer,
read-only navigation and USB hotplug checks passed. The host library
suite passed 502 tests with 15 ignored. The release reused unchanged
resource objects. Physical USB devices and partial move retries were
not tested. ISO SHA-256 was
`C22BD62BC58FC6F8B33708AD2072F98B05B55C1F68D593A37DB2B347E3DB529B`.

## Explorer transfer progress and cancellation

The public API references are [CopyFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-copyfileexw)
and [LPPROGRESS_ROUTINE](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nc-winbase-lpprogress_routine).
Previously, the provider returned error 50 for every non-null callback.

Build `scripts/fixtures/copy_progress.rs` with the x64 file-move probe
commands above, substituting `copy_progress.rs` and `copyprogress.exe`.
For the Windows reference, put the probe in a fresh directory containing
only a two-MiB SOURCE.BIN (byte values 0 through 255 repeated 8,192
times). Run it in that directory. The guest checks use disposable disks.

```sh
python3 scripts/verify_usb_write.py boot.iso --kvm --copy-progress copyprogress.exe
python3 scripts/verify_usb_write.py boot.iso --kvm --explorer-progress
```

The same x64 binary (SHA-256
`DB1BEED56AF0578E1899412962554B8D97452E64F0E25B8C24CBE59810E0532E`)
ran on Windows 11 24H2 build 26100.8457 without elevation and in DeadOS.
The probe checked the default stream number, switch before data, monotonic
chunk counts, matching stream and file byte counts, handles and context.
Copies requested COPY_FILE_FAIL_IF_EXISTS.

| Case | Windows | DeadOS |
| --- | --- | --- |
| Continue | Complete byte match | Complete byte match |
| Quiet at stream start | One callback, complete match | One callback, complete match |
| Cancel after data | Error 1235, file absent | Error 1235, file absent |
| Pre-set cancel flag | Error 1235, file absent | Error 1235, file absent |
| Stop after data | Error 1235, file absent | Error 1235, first 64 KiB retained |

The final Stop disposition assertion returned exit code 32 on Windows.
A separate run checking the same condition immediately after Stop also
returned 32. DeadOS returned 0 and follows the documented distinction
between Stop and Cancel. The Windows result is specific to the tested
build and flags. Explorer uses Cancel. Neither overwrite cancellation
nor restartable copy was part of this comparison.

Explorer copied NOTE.TXT, TEST.BIN and ZETA.TXT to a new folder. Separate
8 MiB middle-file runs cancelled with Escape, the mouse on Cancel and
Alt+F4 after at least 1 MiB was written. The first file remained complete,
the interrupted and pending files were absent, and all sources matched
their original bytes. A fourth run completed all three copies with a
4 MiB middle file. The modal window closed and the browser allowed safe
eject. Each disk passed `fsck.fat -n` after exit.

During visual inspection the child bar could advance before the label.
The dialog now samples progress once and updates both windows on the
same timer tick. The single-file, folder, batch, full-catalog and USB
replacement regressions passed during this pass. The host library suite
passed 502 tests with 15 ignored. The release reused unchanged resource
objects. Tests used QEMU/KVM xHCI. They did not cover physical devices
or cancellation during a multi-item move. The final transfer ISO SHA-256 was
`E7316A17C9AE0AAE7445D01DDE5E9C562B02F085621E0B16632577FA5DC83AD7`.

## Explorer Recycle Bin

`scripts/verify_usb_write.py --recycle` exercised three QEMU/KVM xHCI
boots with disposable FAT32 images. The first boot cancelled Delete,
then recycled two folder trees and two files together. Opening the desktop
bin and clicking Restore recovered Archive/Nested/NOTE.TXT with its original
bytes. Three records and their payloads remained after safe eject.

On the default read-only boot the bin listed those three items. Restore,
Delete and Empty were disabled. The disk digest was unchanged. With
writes enabled again and a second disk occupying D:, Details showed the
recycled items on E:. Restoring NOTE.TXT left the newer file untouched,
displayed the conflict and retained the selection. The long filename
restored with its original bytes. Cancelling and then confirming Empty
removed the remaining folder tree and recycled file. An unrelated file
and an invalid relative-path record with its payload survived. The D:
disk, including its unrelated DEADOS.BIN directory, was byte-identical.
Both writable runs passed `fsck.fat -n` after eject and VM exit.

The single-item, batch, full-catalog, read-only scrolling and USB
replacement regressions passed. The host library suite passed 502 tests
with 15 ignored. The release build reused unchanged resource objects.
This checks Explorer's private store on virtual disks. It does not cover
physical removal during mutation, power failure or Windows bin interop.
The tested ISO SHA-256 was
`C31C8619753A06B0B3A3E4F2413CD1C42BA597093102AF80066928EE926292C0`.

## Explorer selection properties

Before implementation, `scripts/verify_usb_write.py --properties` failed
on Alt+Enter with no drive dialog. The initial check also accepted a
narrower error message when the USB space query failed. The revised test
checks the dialog edge. The boot drive showed used, free and total bytes.
The FAT32 drive showed its filesystem and read-only state with unavailable
capacity.

On QEMU/KVM xHCI, Alt+Enter in Large Icons and Details and the right-click
menu produced matching metadata pixels. Visual inspection confirmed
12,345 bytes, QUARTE~1.TXT, the 2024-02-29 13:14:16 modification time,
a date-only access field and read-only, hidden and archive flags.
The Samples folder held 97 files and one subfolder totaling 2,806 bytes.
Selecting all three root entries showed 99 files, two folders and
15,156 bytes. Escape, Enter, Alt+F4, an early dismissal and clicking OK
returned to Explorer. Safe eject succeeded and the USB image digest was
unchanged. The recycle test showed the original location on E: after a
letter change. The nested folder count, restore, conflict and empty checks
passed, as did the single-item and batch file operation regressions.

Metadata interpretation follows the published
[WIN32_FIND_DATAW](https://learn.microsoft.com/en-us/windows/win32/api/minwinbase/ns-minwinbase-win32_find_dataw)
and [file attribute constants](https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants).
The host library suite passed 502 tests with 15 ignored. The release
build reused unchanged resource objects. Physical media and removal
mid-scan were not tested. The tested ISO SHA-256 was
`2EB1468352075119E8C9C6AE3BE4CD7BFF0B4D3622BB64A0A41B677DCA351A41`.

## Volume space and Explorer file attributes

The preceding Properties run showed unavailable capacity on D:. With
the shared space query, the default read-only FAT32 guest now showed
66,059,264 bytes total and 65,990,144 bytes free. The writable test used
two 512-byte sectors per cluster. Drive Properties and an independent
offline FAT scan agreed on 133,160,960 total and 133,157,888 free bytes.
After creating a folder and copying a 1,537-byte file, both showed
133,154,816 free bytes.

Run `scripts/verify_usb_write.py <iso> --attributes --kvm` with QEMU,
dosfstools and mtools. On the first boot the mouse selected Read-only
and Hidden, cleared Archive and clicked Apply. Cancel discarded a later
change. The directory byte changed from 0x20 to 0x03. The second boot
reopened the flags, cleared both with OK and left a zero directory byte.
Every other byte of the file entry and the original data matched after
both boots. Both ejections and offline filesystem checks passed.

Build `scripts/fixtures/usb_space.rs` with the x64 file-move probe commands
above, substituting `usb_space.rs` and `space.exe`. Run
`scripts/verify_usb_write.py <iso> --space <space.exe> --kvm` on its
disposable guest disk. GetDiskFreeSpaceW, GetDiskFreeSpaceExW and native
volume classes 3 and 7 agreed through directory creation and removal.
A read-only file refused a new write handle, and an absent drive left
the byte-count sentinel unchanged. References include Microsoft's
[cluster query](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdiskfreespacew),
[byte query](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw)
and [attribute setter](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setfileattributesw).

The Properties, single-item, batch, Recycle Bin and USB replacement
regressions passed. The host library suite passed 504 tests with 15
ignored. Passing checks covered FAT32 metadata failure, free counts after
remount, exFAT allocation changes and NTFS bitmap tail padding.
The release reused unchanged resource objects.
Guest space measurements cover QEMU/KVM xHCI FAT32, with no physical
media, exFAT or NTFS guest comparison. The attribute test ISO SHA-256 was
`BE0452E84A4E5F20EE54F26DAF0126A1BAB85A5C72E35DF62D548CB861A1B807`.

## Explorer sorting and hidden items

Run `scripts/verify_usb_write.py <iso> --sort --kvm` with QEMU,
dosfstools and mtools. On the preceding build the hidden file was
visible on entry and Ctrl+H left the list unchanged. On the updated
build the test compared name cells before and after toggling the filter,
dragging the Name divider and sorting by modification time and numeric
size. The divider stayed in place across both sorts. Clicking Size again
reversed the files and left the folder first. F5 kept the selection.
The View menu changed the order by type in Large Icons and showed hidden
items in Details. Ctrl+H restored the previous view.

After eject, the copied 12,345-byte bitmap matched the selected file.
Select All omitted the hidden file at the top level and the folder
copy included its hidden child. The FAT32 image passed `fsck.fat -n`.
The attributes test also compared the icon region immediately after
Apply and Cancel with the filtered and unfiltered views after refresh.

Properties, single and batch operations, partial copy at the catalog
limit, scrolling, Recycle Bin and USB replacement checks passed.
The host library suite passed 504 tests with 15 ignored. The release
reused unchanged resource objects. Guest checks used QEMU/KVM xHCI
with disposable images. Physical devices were not tested. The sorting
test ISO SHA-256 was
`70D76C842A5C842970C2EC96D08BB0AC41379FBFDEE27B7B319270A6D4182DFD`.

## Explorer file drag and drop

Run `scripts/verify_usb_write.py <iso> --drag --kvm` with QEMU,
dosfstools and mtools. An initial build discarded the grid press and
the status region stayed unchanged over Inbox. With the press reaching
the normal selection handler, the guest showed the target and changed
the action from Move to Copy and back while the pointer stayed still.
Esc removed the feedback before release. Ctrl-drag copied NOTE.TXT to
Archive, a second drop raised a conflict and a previously copied
Third.txt still pasted into Archive.

In Details, dragging from a Type cell moved the two selected files into
Inbox. Dropping Second.txt on Up moved it back to the root. Backspace
selected Inbox and Enter reopened it. A drop in empty space left the
remaining file in place. After eject and guest shutdown, `fsck.fat -n`
passed and mtools confirmed expected contents at five paths and absence
at three others.

The `--list-selection` probe above also checked cell and miss results,
preservation of the group sentinel and independent drop highlighting in
single- and multiple-selection reports. The ABI uses Windows SDK
10.0.26100.0 CommCtrl.h and the documented
[subitem hit test](https://learn.microsoft.com/en-us/windows/win32/controls/lvm-subitemhittest)
and [hit-test record](https://learn.microsoft.com/en-us/windows/win32/api/commctrl/ns-commctrl-lvhittestinfo).
The guest checks do not establish native Windows parity for hit flags.

Single-item, batch, sorting, scrolling, read-only and replacement
regressions passed. The host library suite passed 504 tests with 15
ignored. The release reused unchanged resource objects. Coverage was
limited to QEMU/KVM xHCI and disposable disks. No physical device or
removal during a drag was tested. The drag test ISO SHA-256 was
`694E206B3EC39F4D8656BB63DB987C67211496EA9FFDACC766EC47FD3FA9A9AD`.

## Large files on read-only volumes, 2026-12-19

Read-only FAT and exFAT volumes now admit regular files beyond the
writable limits. Two new kernel tests read across run boundaries and up
to the end of a fragmented 32 MiB + 1000-byte FAT32 file and a FAT-linked
9 MiB exFAT stream; all 687 kernel library tests passed.

QEMU (KVM, VirtIO block) attached a 2.5 GiB whole-device FAT32 image
holding Warcraft III and ioquake3. Before the change the log showed
`disk D: format=Fat32 ... mounted=false`; afterwards the writable mount
refused the large files and the volume mounted read-only
(`mounted=true writable=false`). From D:, Warcraft III loaded its 14.8 MB
`game.dll` through large-image staging and reached the main menu, and
ioquake3 entered q3dm1, after several minutes of small reads. Warcraft III
reported "Unable to initialize base sound services" twice from this
image but not from the boot volume with the same build; the cause is
unknown.

A 1.6 GB MBR image with one type 07 exFAT partition, made on Linux with
exfat-utils 1.4.0 and 128 KiB clusters, mounted as a read-only partition
D:. Warcraft III reached its main menu from it without the sound
message. DeadSync v0.6.1743 (54.4 MB executable) loaded from the FAT32
image once the disk executable limit was raised to 64 MiB, created its
windows and exited with status 0 without showing them; that was not
investigated further.

On the EliteBook's 60 GiB exFAT partition (also 128 KiB clusters) D:
first did not appear: the boot sector's VolumeFlags still had
VolumeDirty set from a Linux FUSE mount that was not unmounted, and
admission refuses a dirty volume. A clean Linux mount and unmount cleared
the flag. D: then mounted, but every folder open failed with Windows
error 8, and ioquake3 reported missing paks. exFAT records a directory's
stream length (one cluster here), and the namespace refused a lazy
directory node with a nonzero length and no allocation as
STATUS_INSUFFICIENT_RESOURCES. Direct file paths still worked, which is
why the earlier Warcraft III run passed. Lazy directories now enter the
namespace with length zero. In QEMU with a byte-identical copy of that
partition, the previous build showed the same ioquake3 failure and
`Could not open d:\War3. (Windows error 8)`; with the fix, `dir d:\War3`
and `dir d:\ioquake3\baseq3` list their contents, and ioquake3 starts
from D: and plays its intro. The Run box still cannot open a folder on
any drive (error 1155), because the shipped registry has no
`Folder\shell\open\command` association.

A single read request was still limited to one 32 MiB snapshot and
failed with STATUS_INSUFFICIENT_RESOURCES above that. Larger reads now
move in successive snapshots of at most 32 MiB. A scratch probe on a
96 MiB whole-device FAT32 image (read-only through the fallback) read
3 bytes, then 41,943,140 bytes in one `ReadFile` from a 48 MiB patterned
file, and compared every byte. The previous build failed that read with
Windows error 8; the new build returned the full count with no mismatch.

On the EliteBook, ioquake3 from D: then barely started and Warcraft III
reported an unhandled 0xC0000005. In QEMU (KVM, VirGL, the partition copy
on an emulated ICH9 AHCI port) the same ioquake3 build made 16,582 `read`
calls in its first 50 s from D: against 864 from the boot volume. The
owned msvcrt kept its 8 KiB read window across `fseek` only for files with
the read-only attribute, and exFAT files have none, so every pk3 seek
re-read the window. The kernel page cache absorbed the repeats (2,537 disk
commands either way), but each call, cache fill and executable page read
from disk also wrote a serial line: 874,018 bytes in those 50 s. The
EliteBook has a real COM1 at 115200 baud, about 11 KiB/s, so that output
alone costs over a minute of CPU spinning. msvcrt now also keeps the window
for files on a volume that reports FILE_READ_ONLY_VOLUME, and those three
trace lines are gone (failed reads other than end of file are still logged).
With the msvcrt change alone the game made 1,540 calls in that interval;
the final build wrote 17,887 serial bytes and plays the intro from D:.

Warcraft III failed only with the full install: every earlier run used a
copy without `redist\miles`. A temporary unhandled-exception trace put
the fault in Mss32.dll at RVA 0x1c04, a write to address 0 by
`AIL_release_timer_handle(0)` before any timer existed. Opening the first
digital driver calls `SetTimer(NULL, 0, 50, proc)`, and DeadOS refused every
TIMERPROC with ERROR_NOT_SUPPORTED; the failure path then crashes inside
Miles. On the way there Miles also needed `DirectSoundCreate` and
`DirectSoundEnumerateA` (it unloads DSOUND.DLL if either is missing), a
DSBUFFERDESC1 primary buffer and pan control. With thread timers, TIMERPROC
dispatch and those DirectSound pieces, QEMU with a copy of the laptop
partition (Movies renamed as on the laptop) reaches the Frozen Throne menu
from `d:\War3\war3.exe -window` (1,564 Direct3D 9 submits, no demotions)
and exits with status 0 after Alt+F4; the previous build showed the same
0xC0000005 dialog as the laptop. Miles' 3D primary buffer request
(DSBCAPS_CTRL3D) is still refused, and playing the primary buffer still
returns E_NOTIMPL, both without effect on startup. Neither game has been
rerun on the EliteBook yet.

## Writable exFAT partitions, 2026-12-19

exFAT partitions on internal AHCI and VirtIO disks now mount read-write.
Six kernel tests cover creation, writes, FAT-linked replacement, renames,
moves, deletion, directory growth with stable identities, refusal without
change, the VolumeDirty burst and read-only mounting of a dirty volume.
One test records the device's writes and flushes: with the flush before
the entry update removed it fails with "no flush before the entry"
(the FAT links of a fragmented stream were not yet flushed), and it passes
with the flush. All 696 kernel library tests and the workspace library
tests passed.

QEMU (KVM under WSL2, ICH9 AHCI) attached a 64 MiB MBR image with one
type 07 exFAT partition (4 KiB clusters) made by exfatprogs 1.2.9. A
scratch Win32 probe on the boot volume passed all 19 checks against D:.
The checks were:

- no FILE_READ_ONLY_VOLUME;
- CreateDirectory, and error 183 for a duplicate;
- two appends and readback;
- a 100 KB overwrite in 4 KiB writes;
- SetEndOfFile truncation;
- rename to a long name, with error 2 for the old name;
- MoveFileEx refusal (183) and REPLACE_EXISTING;
- a move to the parent;
- 60 files in a new directory, listed by FindFirstFile/FindNextFile;
- RemoveDirectory of a non-empty directory (145);
- deleting the 60 files and the directory;
- DeleteFile refused (5) while the read-only attribute is set;
- a 3 MB file;
- reduced free space.

After the VM was killed, `fsck.exfat -n` reported the image clean with 2
directories and 2 files. A second boot read back both remaining files.

The first ioquake3 run from a writable copy of the laptop partition (QEMU
`snapshot=on`) started its intro about 30 s after the read-only HEAD
build. Two causes were found:

- Every change set VolumeDirty, flushed, and then cleared and flushed it
  again. VolumeDirty is now written once per burst of changes and cleared
  after a quiet second, on FlushFileBuffers and at shutdown. The 60-file
  step went from 1,913 ms to 851 ms.
- The owned msvcrt gave a stream a buffer only on its first read.
  ioquake3 writes `q3config.cfg` with one fwrite per line, so each line
  became its own WriteFile and durable transaction (about 280 at
  startup). msvcrt now allocates the buffer on first write too, as
  msvcrt's `_getbuf` does. 300 short fwrites plus a 100 KB fwrite then
  took 34 ms with correct contents, and a stream left open at ExitProcess
  was written by DLL detach.

The final build issued 109 write commands and 18 flushes during ioquake3
startup and showed the intro at the same point as the read-only build.

Removing the per-transaction flush made no measurable difference, so
every change still ends with a flush. On this nested-virtualization host
each system call costs 20–40 µs, including VirtualQuery. Random
seek-and-read loops were 1.5–1.8 times slower on the writable mount in
three runs, but host variance between boots was similar in size. Files on
a writable volume do not keep msvcrt read windows across seeks, which
matches Windows. No hardware run has been made yet.

Saving `D:\DeadSync\deadsync.ini` in Notepad then failed with error 3.
Notepad writes a sibling temporary file and calls ReplaceFileW, which the
exFAT tree did not support. It now renames the replaced file to the backup
name, or removes it, and gives the replacement the old name and creation
time. That alone did not fix the save. After DeadSync had scanned its
folders, all 16 on-demand namespace nodes were in use. Eviction took the
lowest idle slot, which was usually the directory the same call had just
made resident, so the parent lookup failed with "path not found". Eviction
now retires the least recently used idle node. A unit test fails with
lowest-slot eviction and passes with the fix. A probe that repeats
Notepad's save sequence after running DeadSync passed with and without a
backup, and Notepad saved the file in QEMU.
