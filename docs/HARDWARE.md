# Hardware and storage support

Current supported hardware, filesystem and networking profiles. This reference
describes implementation limits, not a hardware compatibility certification.

## Boot and input

The BIOS image offers verbose, normal and diagnostic checkpoint boot options.
Verbose boot reports CPU, memory and device checkpoints once the BGRX
framebuffer is validated; earlier failures may only be visible in GRUB or
on COM1 (115200 baud). PS/2 keyboard and mouse are admitted independently;
the desktop can start without either. USB HID, advanced touchpad modes,
general PCI INTx routing and modern USB are outside this profile.
Analog playback is limited to the HD Audio profiles below.

## Desktop display

The AMD64 BIOS profile requires a Multiboot2 linear RGB framebuffer with
32-bit pixels, 8-bit components at offsets 16, 8 and 0, and a nonzero,
four-byte-aligned base. Width and height must each be 1 through 8192.
Pitch must be four-byte aligned and cover the visible row. The entire
pitch times height must fit below 4 GiB. Boot MMIO checks the rounded
mapping against retained memory, RAM and other claims. Early serial and
framebuffer diagnostics remain separate from WIN32K. Boot retires the
diagnostic display writer before desktop scanout starts.

**BasicDisplay** keeps the firmware mode, including any row padding.
The kernel command line option `basic-display` skips the runtime VGA probe.
The fixed path also handles an unmatched adapter, inconsistent mode
registers or a refused larger mapping. If PnP rejects the Bochs service
configuration before startup, the firmware service can still bind. A
missing or unsafe boot framebuffer cannot provide a graphical desktop.

**QEMU Standard VGA** requires PCI 1234:1111, class 0300, memory decode,
a matching 32-bit memory BAR0 and an active linear DISPI ID4 or ID5
mode with 32-bit tightly packed rows and zero offsets. The miniport
owns the index and data ports at 0x1ce and 0x1cf. ID5 reports video
memory in 64 KiB units. ID4 uses the number of complete virtual rows at
the boot pitch. The mapping stops at the largest admitted plane. Device
Manager reports the PCI adapter when the miniport starts.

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

## Intel HD Audio playback

The AMD64 boot driver supports a single polled analog output at 48 kHz,
16-bit stereo. It serves Beep, MessageBeep and a single
[WASAPI render client](../user/CONTRACTS.md#wasapi-rendering).
Capture, HDMI and mixing are unsupported.

| Controller and PCI subsystem | Codec profile |
| --- | --- |
| HP EliteBook 8460p, 8086:1c20 and 103c:161c | Experimental IDT 92HD81B1X5, codec 111d:7605 at address 0 with subsystem 103c:3587 |
| QEMU intel-hda or ich9-intel-hda, 1af4:1100 | Direct analog stereo output, short connection list |

The HP profile uses the observed speaker connection from DAC 0x13 to
pin 0x0d. If the headphone jack reports presence at initialization,
it selects DAC 0x14 and pin 0x0b instead. The driver validates the
connection, format and pin controls and enables the external amplifier
where advertised. Jack changes after initialization are unsupported.
The physical wiring was inspected under Linux. DeadOS playback on
the actual laptop remains unverified.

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

The separate user probe `user/tests/modules/audio_services.rs` defaults to
silent packets. Pass `p` for native 48 kHz stereo PCM or `r` for 44.1 kHz
PCM with conversion. Both swap channels after one second. Pass `s` for
silent 44.1 kHz packets. Check a 48 kHz stereo QEMU capture with
`python scripts/verify_hda.py --render capture.wav`.

See the [Intel High Definition Audio specification, revision 1.0a](https://www.intel.fr/content/dam/www/public/us/en/documents/product-specifications/high-definition-audio-specification.pdf),
sections 3, 4 and 7 for controller registers, stream descriptors and codec verbs.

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

## AMD64 address translation and 32-bit execution

The kernel image, physical-memory window and high MMIO aperture share
supervisor slots in the upper half of the address space. The boot CPU
retires its low identity map after loading its permanent GDT. Secondary
CPUs use a startup root that identity-maps only the selected SIPI pages
and switch to the kernel root after installing their descriptors. The
physical-memory window and RAM allocator currently cover addresses below
4 GiB.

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
device. Device Manager groups by class, displays the actual identifiers
and status, supports properties and refresh, and hides absent devices
unless explicitly requested. Device installation, disabling, removal,
hotplug and connection/resource views remain unsupported.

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

The existing FAT16/FAT32/NTFS/exFAT and paging implementations use a common
block owner (VirtIO or AHCI). Legacy ATA still supplies the authored DOSFS
C: store. Existing VirtIO slots keep their drive assignments; other
admitted SATA disks fill remaining slots in BDF/port order, up to D:-G:
and the reserved fifth paging slot. Recognized whole-device filesystem
images may be mounted writable; unrecognized formats are not formatted
or mounted for writing. The paging slot still requires the authored
paging header. Up to two AHCI controllers are admitted, within the shared
MMIO, DMA and disk capacity limits. Only already-active direct SATA links
and 512-byte logical sectors are admitted; no link reset/spin-up recovery,
NCQ, port multiplier, ATAPI I/O, hotplug, IRQ-driven completion, NVMe,
or AHCI DOSFS boot-store selection are implemented yet.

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
read-only as described below. Existing whole-device mounts keep their
original slot letters.
Unpartitioned legacy ATA must have authored DOSFS geometry and a root
signature before it can become the writable C: data store; other media
remain unmounted so the desktop can boot from its immutable files.
Shutdown retires partition nodes before their transport and does not
flush or write discovered-only disks. Ambiguous MBR-looking boot code is
conservatively withheld even if a VBR might otherwise be recognized.
No automatic table repair, partition creation, format, partition write
access, hotplug, or 4Kn support is implemented.

## Read-only partition volumes

The boot volume manager now retains each partitioned disk under one
physical owner. A logical filesystem holds a bounded read-only view of the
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
assigned letter. Roots and imported file entries retain a private read-only
media restriction, separate from individual file attributes. Public volume
queries report FILE_READ_ONLY_VOLUME. Reads, enumeration and read-only
file-backed mappings use the existing persistent I/O path; create,
overwrite, write, truncate, rename, delete, directory creation, metadata
mutation and writable mappings are refused. The block view independently
refuses writes. Whole-disk writable filesystems and the authored paging
store remain unchanged. There is no dynamic mount assignment, general
Windows mount-manager IOCTL interface or partition write support yet.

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
directories have distinct identities. ASCII VFAT long names are admitted,
and read-only, hidden, system, directory and archive attributes are
retained (no attributes maps to FILE_ATTRIBUTE_NORMAL).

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
Native paths are bounded to 512 UTF-16 units (ASCII subset for FAT/exFAT), directory
depth to 64 levels and each directory to 32 KiB of records; regular files
to 8 MiB. Read-only FAT32 no longer uses the writable profile's limit of
262144 allocation clusters. The BPB, actual partition length, reserved
cluster values and FAT capacity constrain larger geometry; sector size
remains 512 bytes and clusters are at most 32 KiB. At admission a
temporary ownership bitmap covers the actual cluster count, reused from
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
aliases are validated for collisions but alternate short-name lookup
and general Unicode case mapping are not implemented. Directory creation
and mutation on partitioned disks and general laptop filesystem support
remain future work.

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
512-unit native paths, 64 directory levels, 128 KiB per directory and
8 MiB regular files.
Read-only exFAT requires revision 1.00, clean single-FAT media, 512-byte
sectors and clusters no larger than 128 KiB. The FAT-linked bitmap is
streamed, and directory identities accommodate high cluster numbers using
a geometry-dependent parent descriptor layout. Admission bounds the payload
encoding and temporary ownership storage at 64 MiB. The read-only owner withholds unknown allocation state rather than
mounting a partial tree. The whole-device writable implementation
continues to require clusters of at most 4 KiB, a single-cluster allocation
bitmap and root, contiguous root regular files and fully initialized data.
Unicode and partition writes remain unsupported.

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
remain. FAT, exFAT and writable NTFS names retain their ASCII profiles.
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
and retain the same file ID across alternate casing. Other volume
owners and writable names keep their previous ASCII admission policy.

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

The shared NT directory provider matches ASCII expressions against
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

A fresh DOSFS volume uses five of its sixteen records for the Default user
directory tree, including Local and Roaming under AppData. A full older
volume without a roaming directory stays mounted without that directory.

FAT12/16/32, exFAT and NTFS are first-party Rust implementations based on
published on-disk format documentation and independently formatted test
disks. No third-party Cargo dependencies, native libraries or FFI are used.
The current writable foreign-volume profile accepts whole-device filesystems,
ordinary ASCII root filenames, at most eight regular files per disk (including
temporary replacement/backup files), and regular files up to 8 MiB
(subject to free space for the complete replacement allocation). FAT supports
512-byte sectors, mirrored tables, at most 262144 data clusters, 32 KiB root
directories, VFAT long names and non-contiguous file chains. FAT32 root
directories can grow within that limit. The exFAT profile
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
The same filesystem profiles admit eligible validated partitions read-only,
using the logical volume slots described above. Read-only FAT, exFAT and
NTFS also support the bounded directory hierarchies described above. Writable foreign
subdirectories, advanced attributes and Unicode
names outside the admitted profile are not yet implemented.

Use `scripts/filesystem_images.py` on a Linux host with dosfstools,
ntfs-3g and exfatprogs to author new, independent test volumes. The script
never overwrites an existing disk.

## Initial networking

The kernel matches the firmware-assigned RTL8139 C-mode I/O BAR from the
shared PCI inventory against its SYSTEM-hive service configuration. The
Rust miniport owns its 32 KiB receive ring and four DMA transmit slots
allocated through the common pinned DMA pool;
interrupts remain masked, and the scheduler polls a bounded number of frames.
Shutdown disables bus mastering before the device is stopped. The driver is
optional; machines without a supported adapter still boot.

The Intel 82574L (8086:10D3) and 82579LM (8086:1502) miniport
uses the same native network owner, an admitted BAR0 MMIO mapping and
pinned single-queue 16-byte legacy transmit/receive descriptors. PCH LAN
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

The separately testable protocol owner implements Ethernet, ARP, IPv4,
UDP for DHCP, DHCP address acquisition/conflict probing/expiry/broadcast
rebinding at the default T2, and local ICMP echo. Link loss withdraws an
address; link recovery acquires a fresh lease. Only one adapter and one
IPv4 lease are supported. A one-time local gateway echo diagnostic records
its actual result in the serial log, and the adapter responds to rate-limited
unicast local-subnet echo requests. No routing, packet forwarding, IP
fragment reassembly, IPv6, DNS resolution, TCP, general UDP sockets, NDIS
binary compatibility, or Winsock are implemented. DHCP unicast renewal and
server-specified renewal/rebinding timers are not supported yet.

`IPHLPAPI.GetAdaptersInfo` provides the legacy IPv4 adapter record and
two-call size negotiation over a read-only, checked native snapshot;
`cmd.exe` presents it with `ipconfig` and `ipconfig /all`. Currently the
view includes the adapter, actual MAC, DHCP server, address, mask and gateway;
network namespace browsing and management remain unimplemented. DHCP is
attempted automatically; IPCONFIG /RENEW is not yet supported.

The native `NETDIAG` command snapshots the shared network owner through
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
