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
highlighted row. **W** immediately starts the last entry from any row.

| Selection | Standard kernel command line | Expected behavior |
| --- | --- | --- |
| Start DeadOS (verbose) | `verbose-boot` | Show startup diagnostics and open the desktop. |
| Start DeadOS | Empty | Open the desktop with normal logging. |
| Stop at boot checkpoint | `verbose-boot verify-boot` | Stop before starting the desktop. |
| Basic display | `verbose-boot basic-display` | Keep the firmware mode and skip runtime VGA probing. |
| Experimental USB writes on test disks | `usb-fat32-write` | Allow writes on all eligible USB volumes for this session. |

**Use disposable disks only for the write option.** It also applies to
eligible devices plugged in later. A normal reboot restores read-only USB
access. See [eligibility and limits](../HARDWARE.md#experimental-usb-fat32-writes).

The [image builder](../../scripts/image.py) can supply a different default
command for verification. A `--fixture-tree` image sets the timeout to zero
and skips the menu. Use the standard image for the interactive checks below.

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

The [runner](../../scripts/verify_deadboot.py) starts five guests per firmware
type, first BIOS and then UEFI. It uses Q35, two CPUs, 1 GiB RAM, standard
VGA, a USB keyboard and mouse on xHCI, and no i8042, network or data disks.
Each UEFI run uses a private copy of the variable template.

| Case | Medium | Input and expected result |
| --- | --- | --- |
| `cd` | CD-ROM | Let the timer expire. Verify verbose startup. |
| `usb` | Read-only raw USB disk | Select normal startup and check for an empty command line. |
| `checkpoint` | CD-ROM | Select the checkpoint. Expect QEMU debug-exit status 33 and no compositor. |
| `basic` | CD-ROM | Select basic display. Check for `display runtime modes=false`. |
| `writes` | CD-ROM | Press W. Check the command line with no writable media attached. |

Each case checks the menu highlight, firmware, module presence and command
line. Every desktop case opens Run with Windows+R, clicks Cancel and checks
that the process exits and its mappings are retired. Success means ten
`Passed` lines and a zero exit status from the runner. The write case tests
selection only. It performs no USB write test.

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
| No compatible BGRX or VBE mode | Check the [framebuffer requirements](../HARDWARE.md#desktop-display). Basic display still needs a working firmware framebuffer. |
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
optional ACPI root pointer, modules and memory map, followed by an end tag.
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
