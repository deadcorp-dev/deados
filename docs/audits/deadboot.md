# DeadBoot on AMD64

[Build the ISO](../../README.md#build) · [Hardware requirements](../HARDWARE.md#boot-and-input) · [Run the checks](#verification) · [Image format](#image-layout)

DeadBoot loads the AMD64 kernel and its modules from a single boot package.
Use the same ISO for BIOS and UEFI. Attach it as a CD-ROM or present the
whole image as a disk with 512-byte logical sectors. Preserve the image
byte for byte. Extracting files loses the boot layout, and moving the package
within FAT32 can invalidate the sector addresses used by BIOS.

Use a trusted image. DeadBoot checks structure and bounds but does not
authenticate the kernel or modules. Secure Boot signing is unsupported.
[ARM64](../HARDWARE.md#experimental-arm64-boot) has a separate boot path.

## Boot menu

On the standard ISO, the first row starts after five seconds. **Up** or
**Down** cancels the timer and wraps at either end. **Enter** starts the
highlighted row. The loader chooses the firmware mode automatically.
Change the desktop resolution in [Display Properties](../HARDWARE.md#desktop-display).
**W** starts the last entry immediately from any menu row.
[EHCI USB](../HARDWARE.md#ehci-usb) is enabled by default on supported
controllers. **N** selects `verbose-boot no-ehci-usb` to skip EHCI.
**E** still selects `verbose-boot ehci-usb`. Both shortcuts leave
experimental USB writes disabled.

| Selection | Standard kernel command line | Expected behavior |
| --- | --- | --- |
| Start DeadOS (verbose) | `verbose-boot` | Show startup diagnostics and open the desktop. |
| Start DeadOS | Empty | Open the desktop with normal logging. |
| Stop at boot checkpoint | `verbose-boot verify-boot` | Stop before starting the desktop. |
| Basic display | `verbose-boot basic-display` | Keep the physical firmware mode and allow desktop scaling. |
| Experimental USB writes on test disks | `usb-fat32-write` | Allow writes on all eligible USB volumes for this session. |

**Use disposable disks only for the write option.** It also applies to
eligible devices plugged in later. A normal reboot restores read-only USB
access. See [eligibility and limits](../HARDWARE.md#experimental-usb-fat32-writes).

The [image builder](../../scripts/image.py) can supply a different default
command for verification. With `--fixture-tree` alone, DeadBoot skips the
menu and starts immediately in the first working graphics mode. Adding
`--dev-lab` keeps the five-second menu. On that image, **W** also enables
development mode, loader tracing and EHCI. Use the standard image for the
interactive checks below.

## Verification

Run commands from the repository root. Follow the [build instructions](../../README.md#build)
to produce `target/deados.iso`. Check the build succeeded before using an
existing file at that path. Stop any VM using the output before rebuilding.

### Windows host

```powershell
cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc
Get-FileHash -Algorithm SHA256 .\target\deados.iso
```

The [loader tests](../../boot/deadboot/src/tests.rs) exercise ELF placement,
zero filling, page tables, reserved memory holes, truncated records, module
bounds, both firmware tags and replacement of a stale memory map. Use the
hash to compare the same artifact before and after transfer. A fresh build
can produce a different hash.

### Linux or WSL guest tests

Use Python 3, QEMU for x86-64 and a matching OVMF code and variable template
pair. On Debian, install `ovmf` in addition to the build prerequisites.
Adjust the two firmware paths to match the installation. Add `--kvm` when
KVM is available to the current user.

```sh
python3 scripts/verify_deadboot.py target/deados.iso \
  --code /usr/share/OVMF/OVMF_CODE_4M.fd \
  --vars /usr/share/OVMF/OVMF_VARS_4M.fd
```

By default the [runner](../../scripts/verify_deadboot.py) starts five guests
per firmware type, first BIOS and then UEFI. The standard cases request a
1024 × 768 panel for repeatable pointer coordinates. Each guest uses Q35, two
CPUs, 1 GiB RAM, standard VGA, a USB keyboard and mouse on xHCI, and no
i8042, network or data disks.
Each UEFI run uses a private copy of the variable template.

| Case | Medium | Input and expected result |
| --- | --- | --- |
| `cd` | CD-ROM | Let the timer expire. Verify verbose startup. |
| `usb` | Read-only raw USB disk | Select normal startup and check for an empty command line. |
| `checkpoint` | CD-ROM | Check the 1024 × 768 desktop at 1:1, USB keyboard and mouse detection, debug-exit status 33 and no compositor. |
| `basic` | CD-ROM | Select basic display. Check for `display runtime modes=false`. |
| `writes` | CD-ROM | Press W. Check the command line with no writable media attached. |

Each case checks the menu highlight, firmware, module presence and command
line. Every desktop case opens Run with Windows+R, clicks Cancel and checks
that the process exits and its mappings are retired. Success means ten
`Passed` lines and a zero exit status from the runner. The write case tests
selection only. It performs no USB write test.

Use [the EHCI checks](ehci.md) to exercise USB 2.0 input with a single
controller, two controllers and the boot checkpoint on both firmware paths.

### Widescreen checks

Run the command again with `--wide`. This selects a separate four-case
suite, with both rows below run once under BIOS and once under UEFI.
All four guests boot from CD-ROM into Basic display.

| Case | Requested panel | Initial desktop | Temporary desktop |
| --- | --- | --- | --- |
| `wide` | 1366 × 768 | Automatic firmware mode | 1024 × 576 |
| `scaled` | 1024 × 768 | 1024 × 768 | 1366 × 768 |

The `wide` case checks that Up and Down wrap and that Left, Right, L
and D leave the paused menu unchanged. Both cases check the screenshot
against the physical output. The initial desktop must match that output
except when OVMF advertises 1366 by 768 and DISPI rounds the output
to 1360 by 768 at 5440 bytes per row.

Both cases open Advanced in Display Properties, compare the center of the
screen before and after the report appears and press Enter to dismiss it.
The settings view must return unchanged. They then change the desktop
size, check that output dimensions stay fixed and wait for the desktop
to revert after the 15-second confirmation timeout. Expect four
`Passed` lines and exit status zero. See [desktop scaling](../HARDWARE.md#desktop-display) for the
difference between the requested desktop and physical output.

### Optional BIOS comparison

To build the separate Multiboot2 image after a normal build, install
`grub-common` and `grub-pc-bin` from the same Debian source version. Choose
an unused output path. Run in Debian from the repository root.

```sh
python3 scripts/image.py . --legacy-grub --output target/legacy.iso
```

This image uses the [GRUB menu](../../boot/grub.cfg) and cannot exercise
the native DeadBoot checks. Its GRUB source package is listed inside the
image at `licenses/grub/SOURCE.txt`.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No menu, or a GRUB menu | Confirm the selected file and boot order. Check for a fixture image, a legacy comparison build or an older ISO. |
| `cannot open DEADOS.BIN` or `BIOS package read failed` | Verify the image hash after transfer. UEFI opens the package on the boot volume. BIOS reads the sectors recorded at build time. |
| No compatible graphics mode | Check the [framebuffer requirements](../HARDWARE.md#desktop-display). Basic display still needs a working firmware framebuffer. |
| Insufficient contiguous RAM | Increase guest memory or reduce the fixture tree. The package, loaded kernel and handoff each need contiguous space below 4 GiB. |
| The runner cannot detect a highlighted row | Use standard VGA and the standard image. The screenshot check samples a specific pixel at 1024 × 768. |
| Boot stops before the desktop | Check the selected command. A checkpoint stop is intentional. Look for kernel progress on COM1 at 115200 baud. |

Before the kernel starts, look for messages on the firmware console.
The kernel reports `boot handoff=DeadBoot`, the physical slide and
`firmware=Bios` or `firmware=Uefi` on serial output. The following
`boot regions=` line records the module count and selected command.

## Image layout

[build_deadboot.py](../../scripts/build_deadboot.py) builds the x64 EFI
application, a 512-byte MBR and the BIOS image (2 KiB startup code plus
a 60 KiB stage). [deadboot.py](../../scripts/deadboot.py) packages the
kernel and modules and writes two no-emulation El Torito entries.

- **UEFI** starts `\EFI\BOOT\BOOTX64.EFI` from the embedded FAT32 system
  partition. The loader opens `\DEADOS.BIN` on the same volume. The disk
  MBR exposes this partition as type `0xEF`. The tested ISO has an EFI
  sector count of zero in the boot catalog, as described in
  [UEFI 2.11 §13.3.2.1](https://uefi.org/specs/UEFI/2.11/13_Protocols_Media_Access.html).
- **BIOS** starts the same BIOS image from the optical catalog or via the
  disk MBR. The builder checks that the package is contiguous, aligns it
  to a 2048-byte sector and patches the sector addresses in a temporary
  ISO. Disk reads use four 512-byte sectors per optical sector.

### Package format

All offsets below are relative to the start of `DEADOS.BIN`. Integers are
little-endian. The [writer](../../scripts/deadboot.py) and
[reader](../../boot/deadboot/src/lib.rs) use 4096-byte pages.

| Offset | Field | Meaning |
| --- | --- | --- |
| 0 | 8 bytes | ASCII magic `DBPK0001`. |
| 8 | u32 | Total package bytes, including padding. |
| 12 | u32 | Kernel ELF bytes, excluding padding. |
| 16 | u32 | Module count, 1–8192. |
| 20 | u32 | Timeout in seconds, 0–60. |
| 24 | NUL-terminated string | Default command, up to 512 bytes. The writer emits ASCII and the loader accepts UTF-8. |
| 4096 | ELF | Kernel file, zero-padded to the next page boundary. |

Each module starts with a descriptor page. Two u32 fields give the payload
length and label length in bytes. A UTF-8 label of 1–4088 bytes follows,
without embedded NULs. The nonempty payload begins on the next page.
Its length excludes zero padding to the next page boundary. The last
padded payload must end exactly at the package length.

### Desktop installation media

The standard and Intel 6300 Wi-Fi live images include `install-media`.
Fixture images and installed systems omit it. The module starts with a
512-byte header containing `DBINST01` and five little-endian u32 byte
lengths. The corresponding sector-aligned payloads follow in order.

1. Standalone `DBPK0001` package with a zero-second menu timeout and
   a `dosfs=0000000000000000` placeholder in the default boot command.
2. FAT32 disk prefix, ending immediately before the package.
3. FAT32 suffix through the last allocated cluster.
4. FAT16 disk prefix.
5. FAT16 suffix.

Both prefixes include the MBR, BIOS stage at LBA 4 and volume starting
at LBA 2048. The volume includes the EFI loader and license notices.
The [installer](../../kernel/src/io/install.rs) copies the chosen prefix
from sector one, the shared package and the corresponding suffix.
On a target with space for both volumes, it substitutes a nonzero
16-digit hexadecimal timestamp-counter tag in the package header.
This tag selects a disk and provides no authentication. Setup writes an
empty DOSFS root at LBA 133120 and clears the alternate root after it. The
second MBR entry uses type `0xDA` as a private convention. It spans exactly
20976896, 1313536 or 123136 sectors, the largest
[DOSFS layout](../../boot/storage.md) that fits. The kernel checks the
table, both extents, the stage locator and the package tag before opening
a bounded partition view.
The DOSFS driver then validates roots and file checksums before
publishing any names.

Setup flushes and compares the written sectors before writing, flushing and
checking the MBR. A failure during this last step can leave an uncertain
boot record. There is no rollback or secure erase. See the
[eligible disks and installation limits](../HARDWARE.md#desktop-installer).

### Kernel entry and handoff

The AMD64 ELF uses ordered, non-overlapping load segments. At the 1 MiB
link address, the first executable segment begins with `DEADK001` and three
64-bit link-time physical addresses for the entry point, page-table root
and MMIO table. The loader clears the destination, copies the segments
and prepares identity, direct physical and high kernel mappings plus the
MMIO table link. The physical slide is a multiple of 2 MiB.

Both frontends jump to the [native entry](../../kernel/src/arch/x86_64/entry.S)
with the physical handoff address in RDI, the new page-table root in RSI
and the slide in R8. The entry stub supplies the `DEAD` magic to the kernel.
The [handoff block](../../crates/bootinfo/src/lib.rs) starts with two u32
fields for total bytes and version 1. Tags are aligned to eight bytes.
They describe the command, firmware (`DBFW`, BIOS 1 or UEFI 2), framebuffer,
optional ACPI root pointer, desktop size, modules and memory map, followed
by an end tag. The optional native `DBDS` payload is two little-endian u32
values for desktop width (640–8192) and height (480–8192). The decoder
rejects duplicate or out-of-range requests. The tag requests a source size
only. The kernel uses the independently checked physical framebuffer for
all mappings.
The 256 KiB handoff buffer must fit all tags, even when the module count
is within the package limit.

[BIOS](../../boot/deadboot/src/bios.rs) selects RAM from E820 and skips
overlapping reservations. [UEFI](../../boot/deadboot/src/main.rs) refreshes
the map and rebuilds the handoff tail if the key goes stale. It makes up to
five exit attempts, with no console or file calls after the first attempt.
See [UEFI 2.11 §§7.2.3 and 7.4.6](https://uefi.org/specs/UEFI/2.11/07_Services_Boot_Services.html)
and the [firmware references](../../DESIGN-REFERENCES.txt). The kernel
retains the loaded image, handoff and module payloads. The loader, package
metadata and original ELF can be reclaimed.

## Recorded verification for 0.1.468

The 2026-12-15 run used the Windows Rust toolchain, NASM, cached unchanged
Windows resource objects and Linux image mastering. The host workspace
reported 509 passed, 15 ignored and zero failed. All ten QEMU/KVM cases
above passed under SeaBIOS and OVMF.

| Tested artifact | Value |
| --- | --- |
| ISO size | 69,756,928 bytes |
| ISO SHA-256 | `957c3aaab281f98b9aa6e929165307467984ca549db0d5be18434595539fe0d0` |
| Package size | 39,612,416 bytes |
| Boot modules | 131 |

A separate SeaBIOS PC run reached Explorer at 256 MiB. The optional GRUB
comparison also reached Explorer through Multiboot2.

A standalone AMD64 PE returned the result of `GetFirmwareType` as its exit
status. It returned 2 on Windows 10.0.26100 x64 without administrator
privileges and under OVMF on DeadOS, and 1 under SeaBIOS on DeadOS.
See Microsoft's [FIRMWARE_TYPE declaration](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ne-winnt-firmware_type).

The recorded checks exclude physical hardware, Ventoy, Secure Boot, network
boot, other firmware implementations and non-BGRX framebuffers.

## Earlier widescreen checks on 2026-12-15

The host workspace passed 513 library tests with 15 ignored. The added
checks cover preferred timing validation, firmware mode choice, padded
1366 by 768 scanout, black borders, RGBX conversion and high addresses.
The ten original boot cases passed with the virtual panel set to 1024 by
768 to keep the original USB pointer and compositor coordinates.

On QEMU 11.0.0 with a 1366 by 768 display request, SeaBIOS offered a
1280 by 720 widescreen fallback. Selecting another mode in DeadBoot also
started a 1152 by 864 desktop. OVMF advertised 1366 by 768 with pitch 5464.
The first screenshot was skewed. DISPI reported both visible and virtual
width as 1360. After correcting that mismatch on the identified Standard
VGA adapter, fixed and programmable scanout used 5440 bytes per row and
the screenshot showed aligned icons, text and taskbar. A separate fixed
display run applied and kept a 1280 by 720 desktop through Display Properties.
The diskless session reported that it could not persist its settings.

The earlier runner tested one `--wide` case per firmware. Both runs
changed the desktop to 1024 by 576, kept the output
geometry fixed and reverted after the confirmation timeout. The restored
sizes were 1280 by 720 under SeaBIOS and 1360 by 768 under OVMF.

The release test ISO used cached Windows resource objects and Linux
mastering. Physical laptop panels, RGBX hardware, high framebuffer hardware
and Ventoy remain unverified.

References include [UEFI graphics output and EDID Active](https://uefi.org/specs/UEFI/2.11/12_Protocols_Console_Support.html),
[VESA E-EDID section 3.10](https://glenwing.github.io/docs/VESA-EEDID-A2.pdf),
[VBE/DDC EDID read](https://fd.lod.bz/rbil/interrup/video/104f15bl01.html)
and [QEMU Standard VGA](https://www.qemu.org/docs/master/specs/standard-vga.html).

## Laptop desktop and boot diagnostics on 2026-12-15

The host workspace passed 517 library tests with 15 ignored. Selecting a
1366 by 768 source on a 1024 by 768 target failed before the change.
The new checks cover desktop tag validation, the laptop shortcut, bounds
on padded and tightly packed output, and incremental filtered updates
against a full redraw.

All ten standard SeaBIOS and OVMF cases passed on the release test ISO.
The checkpoint reports USB keyboard and mouse availability. A separate
SeaBIOS run without debug exit left the summary visible, including the
1366 by 768 desktop on a 1280 by 720 output. The display details page
kept the selected size and ignored W.

All four `--wide` cases passed. Both firmware paths switched from 1024 by
768 to 1366 by 768 and reverted after the deadline on a fixed 1024 by 768
output. With L selected they switched from 1366 by 768 to 1024 by 576
and back on fixed outputs of 1280 by 720 (SeaBIOS) and 1360 by 768 (OVMF).

The 1024 by 768 guest showed the full list of eight desktop sizes in
Display Properties. A separate Keep changes run exposed a duplicate
version label in the retained area after widening the desktop. Discarding
the previous shell surface contents on resize left one label in the lower
right corner after the dialog closed.

The image used Windows SDK RC and CVTRES for the updated Explorer resource,
cached objects for unchanged resources and Linux mastering. Its SHA-256
is `8ba72ec0049f370fa8d9e10fe58f77462e2799bbd6d69e6968577e90a9699d99`.
These runs do not establish native panel timing or Ventoy behavior on
a physical laptop.

## Automatic firmware mode selection on 2026-12-15

The previous Intel GGTT image failed the updated BIOS interaction check
when Left changed the paused menu. On the automatic display image the
BIOS and UEFI screenshots showed the five boot entries, navigation,
countdown and EHCI shortcut. Both paths wrapped through the entries
and ignored Left, Right, L and D with the timer paused. Two extra runs
sent those keys during the countdown and reached the default desktop.

The Windows x64 workspace suite passed 545 tests with 15 ignored.
The loader test includes failure of the preferred mode and failure to
restore the working mode. All ten standard boot cases and six EHCI cases
passed under QEMU/KVM. The widescreen guests switched to 1024 by 576
and reverted to 1280 by 720 under SeaBIOS and 1366 by 768 under OVMF.
The OVMF output remained at 1360 by 768 with a 5440-byte stride.
Both fixed 1024 by 768 guests also switched to a 1366 by 768 desktop
and reverted after the timeout. These tests used standard VGA.

SHA-256 of `DeadOS-0.1.471-Auto-display-test.iso`

```text
a3981e830ba39591780d7a36b845c3ea6f1aae57127be64138bde1da968b42d9
```

## Desktop installer verification on 2026-12-17

The standard ISO built from the working tree identified itself as
0.1.471. Its SHA-256 was
`56fd5c7d9484ea90351e1cf84292cefc05bc17874dd7e0918a7213b10a7086cc`.

A QEMU PC guest with standard VGA, a USB keyboard and mouse and three
new raw disks booted the ISO. Double-clicking **Install** opened the disk
and file system selectors. Install was disabled before selection.
Escape cancelled the SATA confirmation with all three SHA-256 disk hashes
unchanged. Each confirmed installation completed the copy and readback
check. Closing setup and reopening it excluded each completed target.

| Target | File system | Standalone boot |
| --- | --- | --- |
| 96 MiB primary ATA | FAT16 | SeaBIOS |
| 128 MiB VirtIO | FAT32 | OVMF, Secure Boot disabled |
| 160 MiB AHCI | FAT32 | SeaBIOS |

After shutting down the live guest, each extracted system partition
passed `fsck.fat -n`. The loader, package and DeadOS notice were readable
through mtools. Each disk then booted by itself to the desktop under
QEMU/KVM without the ISO. The three resulting desktop captures matched.
The installations used QEMU software emulation. Legacy ATA transfers were
slow under nested KVM. No physical hardware was tested.

The Windows x86_64 workspace library suite passed 717 tests with 15 ignored.
Installer tests cover stale disk metadata, minimum capacity, malformed
payloads, failed writes, readback mismatch and boot record ordering.

## AMD64 high RAM

On 2026-12-17, QEMU TCG with Q35, two processors, 32 GiB of RAM and
`max-ram-below-4g=2G` reproduced a low-only memory total on OVMF.
Opening DxDiag from Run gave these results in MiB on the same VM.

| Build | Usable | Available |
| --- | ---: | ---: |
| Before the high window | 2,041 | 1,869 |
| With the high window | 32,761 | 32,587 |

Adding `--high-ram --wuxga` to the DeadBoot verifier checked the same
layout at 1920 by 1200. Both SeaBIOS and OVMF allocated the first page
at `0x100000000` and the desktop page-table root at `0x100001000`.
SeaBIOS reported 32,767 MiB managed and OVMF reported 32,761 MiB.
Both passed full compositor publication, Gears motion, pause, controls
and teardown. The ordinary `--gears` profile also passed on both firmware
paths with 1 GiB. No data disks were attached.

The kernel library suite passed 604 tests with 15 ignored. Coverage
includes low and high shared frames with matching low address bits,
32-bit DMA exhaustion, high contiguous runs, reservations, failed
mapping and release. This does not test the physical XPS or write every
page in the guest. The address limit applies to physical addresses,
including any holes in the firmware map.

The live and installation packages both contained the tested kernel.
ISO SHA-256
`4416fd5e8d4607ff86b4a791e2b4fd4d9a1adaccaffc23ffcab1ffe81ecb7c1b`.

## Repartitioning in desktop Setup on 2026-12-17

The previous 0.1.597 image showed **No eligible disk** in QEMU TCG with
three populated disks. The updated ISO (SHA-256
`e01d36ddc66328548025f3eda69e1c71c88531a7f9e7faca73996ed27b851afe`)
listed the 96 MiB ATA and 160 MiB SATA disks with MBR partitions and
the 128 MiB VirtIO disk with two GPT partitions. All four FAT16 volumes
had files. The picker started empty and Install was disabled.

The confirmation identified the selected disk, bus, capacity and FAT
format. Escape and Enter each returned to Setup with all three SHA-256
hashes unchanged. Clicking **Erase and install** on the VirtIO disk
changed only its hash. The completed target disappeared on reopening
Setup. Repeating the operation on SATA left the ATA disk unchanged.

Both targets had one 64 MiB FAT32 partition at LBA 2048. Neither GPT
header signature remained. `fsck.fat -n` passed and mtools read the EFI
loader, system package and license notice. The VirtIO disk booted alone
under OVMF and the SATA disk booted alone under SeaBIOS. Both reached
the same desktop without the live installer.

In a second guest Setup omitted a 64 MiB SATA disk. Running Calculator
from the 128 MiB whole-disk FAT32 volume blocked installation on that
disk after confirmation. All hashes matched the original images. After
closing Calculator, Setup successfully installed and verified FAT32.
A 96 MiB ATA disk with an invalid GPT header rejected by the partition
parser was selectable and completed FAT16 installation. Both volumes
passed `fsck.fat -n` and the same mtools read checks. The undersized disk
was unchanged.

The Windows x86-64 workspace library suite passed 721 tests with 15
ignored, including installer tests for metadata changes, backup header
write failure and MBR publication order. Only disposable virtual disks
were used. Physical storage controllers were not tested.

## Installed user storage verification on 2026-12-21

The x86-64 Windows workspace library suite passed 870 tests with 15
ignored. The new checks cover the capacity boundary, tag parsing, stale
alternate metadata, bounded writes, remounting and withheld publication
after a failed root write or mismatched readback.

The guest build used an isolated tree to exclude concurrent graphics
work. The SSD production sources matched the working tree. Both images
passed the PE contract check. QEMU/KVM used SeaBIOS, an emulated ICH9
AHCI controller, USB input and disposable raw disks.

* On the private Intel 6300 image, `python3 scripts/verify_ssd.py IMAGE --kvm`
  selected a 160 MiB SATA disk in Setup, confirmed FAT32 and completed
  verification. After booting the disk alone, Notepad saved `persist` to
  `C:\ssd.txt`. After shutdown and another cold boot, Notepad reopened
  the document and prepended `again`. Offline checks found `againpersist`
  in the active bank. The system area and trailing unallocated bytes
  retained their hashes across both boots.
* Booting the live image again, attaching a second copy of the installation,
  introducing an orphan with recomputed root checksums, and clearing
  both roots each left disk hashes unchanged. All four guests reached
  the desktop and shut down.
* A separate 96 MiB SATA guest used the standard image. Setup displayed
  the system-only warning. The installed disk booted without a second
  partition and retained its full hash through shutdown.

Both extracted FAT32 volumes passed `fsck.fat -n`. Inspection of the
installed packages found the Wi-Fi command, firmware and key only on
the Wi-Fi installation. Neither contained the live installer. These
runs did not test radio association, UEFI, FAT16, physical power loss
or a physical SSD.

## Recorded verification for larger C: volumes

The [disk format](../../boot/storage.md) gained a layout of 640 records with
8 MiB per file. Setup now creates the largest layout that fits instead of
always using 30 records. Existing images and installations keep their layout.

The x86-64 Windows workspace library suite passed 1,121 tests with 18
ignored. New checks cover layout selection from the device length, a quick
format of every layout, a file of exactly the size limit in the last extent,
recovery of the older root, repeated names and IDs, appends that write only
changed pages, and recognition of each installed partition at boot.

`python3 scripts/verify_ssd.py IMAGE --kvm --files N` passed with 30, 320 and
640 records on the standard image. It used QEMU/KVM with SeaBIOS, an emulated
ICH9 AHCI controller and disposable raw disks. The dialog showed the chosen
entries and limit per file.

The [limit probe](../../user/tests/modules/boot_volume_limits.rs) fills C:
with one file of the maximum size, a writable mapping of half that size and
empty files until no record is left. It checks that a write, a new end of
file and a mapping past the limit fail. After a restart with the same disk it
compares every byte, deletes the files and checks the free space. Build the
kernel and both provider sets, then create the probe, a data disk and an
image from the repository root:

```powershell
$dir = "target/boot-volume-$(New-Guid)"
$null = New-Item -ItemType Directory "$dir/tree"
python -B -c "import sys; sys.path.insert(0,'scripts'); from pathlib import Path; from verify_gl import compile_fixture; compile_fixture(Path(sys.argv[1]),'user/tests/modules/boot_volume_limits.rs','limits.exe')" "$dir/tree"
python -B scripts/storage_image.py --files 640 "$dir/data.raw"
wsl -d Debian -- python3 -B scripts/image.py . --fixture-tree "$dir/tree" --output "$dir/limits.iso"
```

Boot the image with `data.raw` as the primary IDE disk and start
`C:\limits.exe` through Run. The kernel log reports its exit status. Shut
the guest down and repeat with the same disk. For an installed disk, supply
the probe on a separate FAT32 disk.

| Kernel and C: disk | First run | After restart |
| --- | --- | --- |
| Before, 640-record image on legacy ATA | 40005: no C: volume | not run |
| After, 30- and 640-record images on legacy ATA | 0 | 0 |
| After, installed 30, 320 and 640 records on AHCI | 0 | 0 |
| After, installed 640 records on VirtIO | 0 | 0 |

Under QEMU/KVM, legacy ATA writes stayed slow. The driver used programmed
I/O, and one MiB took 6 to 12 seconds, before and after the change. Reads
improved from 731 to 17 milliseconds per MiB with multiple-sector commands
and pauses between status reads. The [next section](#recorded-verification-for-legacy-ide-dma)
covers faster writes. These runs did not test physical disks or physical
power loss.

## Recorded verification for legacy IDE DMA

KVM leaves the guest once per 16-bit word of a programmed write. The driver
now uses [bus-master DMA](../HARDWARE.md#native-ahci-storage)
on QEMU's PIIX3 IDE function. The x86-64 Windows workspace library suite
passed 1,126 tests with 18 ignored. New checks cover the descriptors at
64 KiB boundaries, every controller status, the drive's transfer modes and
the accepted controller.

The guests used QEMU 11.0.3 with KVM, one CPU and disposable raw disks. A
private probe wrote a 1 MiB file on C: three times, changing every page,
and compared what it read back. A host script then compared the file in the
raw disk image.

| Kernel, idle host | Milliseconds per 1 MiB write |
| --- | --- |
| Before, programmed I/O | 6,635, 6,479, 6,463 |
| After, DMA | 57, 50, 49 |

* The [limit probe](../../user/tests/modules/boot_volume_limits.rs) returned 0
  before and after a restart on 30- and 640-record images.
* The write probe also passed under OVMF, on two boots with one disk.
* `scripts/verify_ssd.py` passed in a private copy that attached the target
  disk to the primary IDE channel. Setup, two Notepad boots and the refusal
  checks completed.
* QEMU traces of an installed disk and of a whole-disk C: image showed bus
  mastering enabled once at startup and disabled at shutdown.
* QEMU's `blkdebug` driver injected single write errors into file data and
  into a root. Each time the driver reset the drive, repeated the request
  with programmed I/O and stored the correct file. Read errors during the
  startup comparison left DMA off. A lasting write error reached the probe
  as a failed `WriteFile`.

These runs did not test a transfer that never completes, other IDE
controllers or a physical disk.

## Recorded verification for a C: volume that cannot be mounted

A whole-disk C: image that could not be mounted stopped the boot with a
panic. An installed C: partition already let the desktop start without it.
[Both now do](../../boot/storage.md).

The guests used QEMU 11.0.3 with KVM and 30-record images on the primary IDE
channel. The kernel before the change panicked in every failing case.

| C: image | Error | Result after the change |
| --- | --- | --- |
| Both roots fail their checksum | Corrupt | Desktop, image unchanged |
| Valid roots with an orphaned folder, after a file was imported | Corrupt | Desktop, image unchanged |
| Lasting read error in a stored file | Device | Desktop, image unchanged |
| Lasting write error while the first mount creates the profile folders | Device | Desktop; mounted again without the error |
| Healthy, three boots | None | Mounted, file written and read back |

In each failing case, creating a file on C: failed and the guest shut down
cleanly. Notepad reported error 5 and kept its document. The live ISO also
started beside a damaged image, and Setup did not offer that disk.

`scripts/verify_ssd.py` now starts the live ISO with a damaged whole-disk
image. That phase failed before the change. All phases passed afterward, as
did the 1,126 library tests, with 18 ignored. No physical disk was tested.

## Recorded verification for a C: disk that fails while the system runs

Shutdown panicked if the last flush of C: failed, before it had flushed the
other volumes or stopped the remaining devices. It also panicked if a program
held a file for deletion on close and had C: files mapped without a cached copy
of every page. The deletion failed, and the pages could then no longer be
compared with the disk.

The guests used QEMU 11.0.3 with KVM, a 320-record image on the primary IDE
channel and a second disk on AHCI. The probe mapped twenty files of 1 MiB. QEMU
either dropped the C: disk or started to fail its writes once the desktop ran.

| C: disk | Before the change | After the change |
| --- | --- | --- |
| Dropped, then shutdown | Panic | Clean shutdown, image unchanged |
| Dropped, then a failed save in Notepad | Panic | Clean shutdown, image unchanged |
| Writes fail, then a failed save in Notepad | Panic | Clean shutdown, image unchanged |
| Writes fail, probe holds and maps files | Panic | Clean shutdown |
| Writes fail, probe changed a mapped page | Shutdown refused | Shutdown refused |
| Healthy, probe holds and maps files | Clean shutdown | Clean shutdown, file deleted |

A clean shutdown stopped all eleven devices, including the AHCI controller.
After the failed deletion, the same image mounted again without the fault. The
probe read the same first byte of every mapped page, and the file was deleted.

`scripts/verify_ssd.py` now also drops the installed SATA disk while the
desktop runs and shuts down. That phase failed before the change. All phases
passed afterward, as did the 1,126 library tests, with 18 ignored. No physical
disk was tested.

### Continuing without the unsaved changes

A program with changes in a mapped C: file still blocked every shutdown after
the disk failed. Explorer and Task Manager now ask whether to continue without
those changes.

The probe changed one byte in a mapped file on C: and one on a USB FAT32
volume. QEMU then failed every write to C:.

| Request | Answer | Result |
| --- | --- | --- |
| Shut down from the Start menu | Enter on the default, Cancel | Session kept, Run dialog opened |
| Shut down from the Start menu | Escape | Session kept |
| Shut down from the Start menu | Shut down anyway, by keyboard and by mouse | Clean power-off |
| Restart from the Start menu | Restart anyway | Clean restart request |
| Turn Off in Task Manager | Cancel, then Shut down anyway | Session kept, then clean power-off |
| Shut down with a working C: | Not asked | Clean power-off, both changes saved |

The USB change was on its disk after the first refusal. The file on C: kept its
previous contents in full. Without SeShutdownPrivilege the private request had
no effect. NtShutdownSystem rejected action values 0x102 and 0x80000002 with
STATUS_INVALID_PARAMETER.

The other cases in the table above ended as before. All phases of
`scripts/verify_ssd.py`, `scripts/verify_sleep.py` and the 1,126 library tests
passed, with 18 ignored. No physical disk was tested.
