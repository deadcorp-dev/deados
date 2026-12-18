# OpenGL Gears and Intel Gen6 copy preparation

## What runs

Start **Programs > Gears** or run `glxgears.exe`. The PE program ports
the default mono scene from Mesa demos 9.0.0. It uses WGL in place of
X11 and GLX. See [the source attribution](../../NOTICE.md#mesa-demos).
The three display lists have 20, 10 and 10 teeth. The initial view is
20 degrees about X and 30 about Y. The drive gear turns at 70 degrees
per second. Arrows rotate by five degrees. Space pauses, R resets and
Escape exits. T cycles a repeating 32 by 32 checker texture through
nearest filtering, linear filtering and off. M switches to a separate
256 by 256 texture with nine tinted levels and trilinear filtering.
Press M again to return to the previous texture setting. The title samples completed
swaps over five seconds.
This measures the entire timed application, including the 16 ms timer.
The GLX command line, stereo and swap interval options are outside this port.

The [Win32 provider](../../user/win32/src/graphics_api/wgl.rs) binds a
rendering context to a window. The [renderer](../../user/softgl)
can submit opaque display lists to [VirGL](graphics.md#virgl-display-lists)
or draw them in software. Gears uses GDI32 to select the pixel format and swap
buffers, and OPENGL32 for WGL and rendering calls.

## Reproducing the checks

On an AMD64 Windows host, from the repository root, build the test
outside the DeadOS DLL directory. Use the same scene source for the
reference and the guest build. The hidden client reads the Windows back
buffer with glReadPixels before swapping.

```powershell
cargo test --manifest-path user/Cargo.toml -p deados-softgl --lib --locked --offline --target x86_64-pc-windows-msvc
rustc --edition 2024 --crate-name win32 --crate-type rlib user/bindings/src/lib.rs -o target/libglwin32.rlib
rustc --edition 2024 --extern win32=target/libglwin32.rlib scripts/gears_reference.rs -o target/gl_reference.exe
./target/gl_reference.exe
```

With the [DeadBoot prerequisites](deadboot.md#verification), pass
`--gears --gears-reference target/gl-reference.ppm` to
`scripts/verify_deadboot.py`. The guest check moves the mouse away,
opens Run and starts Gears. It checks the provider load, motion, pause,
rotation, reset, resume and process teardown. It compares all 300 by 300
client pixels at reset and allows up to 90 pixels outside a one-level
tolerance in any RGB channel. Without the reference it still checks the
three colors and interaction.

For `--virgl` or `--virtio-gpu`, add `--texture-references target`
to check the paused scene against `gl-nearest.ppm`, `gl-linear.ppm` and
`gl-mipmap.ppm` from the same Windows run. The verifier also requires
that switching back restores the linear frame and disabling textures
restores the original reset frame byte for byte. The new mipmapped
scene allows two channel levels for the software renderer. Its one-level
comparison is also reported. See [the results](graphics.md#mipmaps-and-texture-residency).

## Evidence

Four renderer tests passed for clipping, flat strip colors, depth,
projection, matrix operations, display list replay and deletion, failed
resize and GL errors. Both AMD64 and I386 providers built. The application
and guest tests used AMD64 only.

Windows NT 10.0 build 26100 x64, standard non-elevated token, NVIDIA
GeForce GTX 1650 SUPER. An additional host check compiled the original
Mesa C gear, initialization, reshape and draw routines with a WGL host
and the Windows SDK. The C and Rust reset frames agreed in all 90,000
RGB pixels on the same driver. The guest runs reused the Windows capture.

| DeadOS 0.1.471, Q35 KVM, VGA | Exact RGB | Within one level including exact | Controls and exit |
| --- | ---: | ---: | --- |
| BIOS CD | 89,863 | 89,998 | Pass |
| UEFI CD | 89,863 | 89,998 | Pass |

Both boots retired the process mappings. This is a fixed-frame comparison
of one scene. It covers neither general OpenGL conformance nor Intel 3D
execution.

## Next steps for Intel rendering

1. Keep the software provider as a reference. Add independent WGL tests
   for multiple threads, DC changes, resizing and context teardown.
2. On Sandy Bridge, verify a fenced copy between two private, pinned
   buffers before enabling any desktop copies. Compare bytes and padding
   with the CPU result. Exercise timeout, reset and unmapping first.
3. Add a separate 3D submission path. Start with a depth-tested triangle
   in an offscreen target. Verify readback, then route transformed geometry
   through the driver and compare several deterministic Gears frames.
4. Expose hardware rendering only after successful device initialization
   and verified completion. Keep software fallback and separate the
   renderer identity from the adapter name in Display Properties.

## Graphics kernel

The CPU blitter and [Gen6 encoder](../../kernel/src/graphics/intel_blt.rs)
share the same clipped offsets, row size and row count for same-format
copies without scaling. CPU copies with a full pitch on both sides use
one contiguous transfer. The host checks compare clipped and padded rows
against explicit expected bytes and check the six command words for the
same operation. They reject overlapping, short, unaligned and wrapped
ranges, invalid pitch, scaling, other raster operations and an oversized
BR14 byte count.

The [Intel Sandy Bridge blitter manual](https://cdrdv2-public.intel.com/690975/snb-ihd-os-vol1-part5.pdf)
defines SRC_COPY_BLT on pages 32 and 33. The implementation uses the
13-bit limits in BR14 and keeps both signed byte pitches positive.
The encoder is isolated from hardware. Before submitting commands the
miniport needs to own the engine and ring, pin distinct graphics mappings,
apply the BCS ring initialization and tail workarounds, and verify
completion, recovery and teardown. No GPU rendering capability is advertised.

## Gen6 copy check

The [offline probe](../../kernel/src/graphics/intel_blt/scratch.rs) builds a
single copy for six distinct 4 KiB pages. It rejects duplicate, zero,
unaligned and out-of-range bus addresses. The encoder follows
[SNB PRM volume 1 part 2](https://cdrdv2-public.intel.com/690968/snb-ihd-os-vol1-part2.pdf),
sections 2.2.2 and 4.6, for 40-bit address encoding and the GGTT alias.
The original graphics address window at 64 to 65 MiB and zero guard
entries were local probe choices. The display driver reads a candidate twice and
leaves both the firmware mappings and the display ownership decision
unchanged. A dummy page mapped across the whole window rules it out.

The RAM image contains a ring, terminating batch, hardware status page,
separate completion page, source and destination. The staged stream
includes the BCS batch start, a clipped SRC_COPY_BLT, a QWord post-sync
write, the bypass-fence flush sequence and a tagged no-op. The first
32 dwords are padding. They precede the batch start and are not a
decision about the initial hardware head or the first tail update.
No ring registers are accessed. The sequence still needs device testing.

**Stop at boot checkpoint** exercises the kernel frame allocator and
constructs a private set of page table entries. Without an Intel inspection
it uses an empty synthetic address window. If the HP inspection found
neither a candidate nor a stable invalid span, the check reports a skip. The CPU resolves the staged offsets
and copies 27 by 22 pixels using BasicRender. It checks every source and
destination byte, including pitch and page padding, verifies that the
completion page stayed clear, and returns all six frames. The serial
marker is `Gen6 copy check passed (shadow GGTT, CPU only)`.

The Windows x64 workspace suite passed 539 tests with 15 ignored.
The host checks include a simulated command decode, a half-written
completion value, stale or damaged data, a mapping across 4 GiB,
changed guard entries and a panel with no scratch space. Only the host
fixture writes a simulated completion. No GPU submission is implied.

Before publishing any mapping, the driver still needs exclusive engine
ownership, a fresh reservation, DMA and cache handling, fenced TLB
invalidation and a recovery path. On a timeout it must keep all pages
pinned until the engine is quiescent and translations have been retired.

### Guest evidence for the copy check

The 0.1.471 Intel copy image passed the ten standard DeadBoot cases,
four widescreen and rollback cases, and two Gears comparisons under
QEMU/KVM. The temporary host wrapper raised an argument error after the
standard runner returned success. The serial checks and all ten pass
records were intact. Both BIOS and UEFI checkpoint runs required the
CPU-only marker. The Gears pixel counts on both boots were unchanged
from the table above. These guests used standard VGA, so the real HP
GGTT search and its text in Display Information remain unverified.

SHA-256 of `DeadOS-0.1.471-Intel-copy-test.iso`

```text
63e2765da3e66aef1bbec5d2bf5ac0f35e976902050ab29efcf6f2422e49af11
```

### Expanded GGTT search and copy lifetime

After the [EliteBook report](intel-display.md#elitebook-8460p-report-2026-12-15),
the search now covers graphics addresses from 32 MiB up to 512 MiB.
This skips the board's preallocated region and stays within the global
range in SNB PRM volume 1 part 2, section 4.6. At most 122,880 dword
reads and eight confirmation reads go through the GTT register alias.
The driver never accesses these addresses through the CPU aperture.
An all-ones read is treated conservatively as unavailable. Nonzero
entries are never candidates, regardless of the valid bit.

The checkpoint installs six entries in a RAM table, refreshes a separate
translation cache, verifies the copy and removes the entries in reverse
order. It checks that both table and cache match their initial values
before reporting success. The asynchronous test model requires the matching 64-bit
completion value and final ring head in either order. The CPU path uses
its own synchronous completion and leaves the fence untouched.

The Windows x64 workspace suite passed 545 tests with 15 ignored.
Tests covered a gap above 144 MiB, changes to each of the eight entries,
a fully mapped table, repeated mappings, scattered zeros and invalid
entries. Fault injection covered partial installation, a failed start,
stale completion, timeout, invalid head and damaged data. An unconfirmed
stop, lost clear, foreign entry or failed final invalidation retains the
owner. No physical GPU submission or translation update was exercised.

The previous image printed the copy result before clearing the screen.
It failed the new BIOS serial ordering check. The new image passed that
check under BIOS and UEFI. Screenshots of both stopped guests showed the
CPU-only line immediately below the desktop dimensions.

QEMU/KVM with standard VGA passed all ten boot cases, four widescreen
and rollback cases, and two Gears runs with motion, pause, controls
and teardown. Each Gears comparison had 89,863 exact pixels and two
outside the one-unit tolerance out of 90,000. The subsequent [EliteBook report](intel-display.md#elitebook-8460p-report-2026-12-15)
records the result of the expanded search.

SHA-256 of `DeadOS-0.1.471-Intel-GGTT-test.iso`

```text
8473d1039f68245bb8b3aba6e25e31ecbaddf3466b1169bc9b37a23d40e34746
```

## Physical Gen6 copy engine, 2026-12-15

The EliteBook ran Gentoo 7.2.5 with i915 and libdrm 2.4.134. The render
node identified Intel 8086:0126 revision 09, Sandy Bridge GT2. The
[Linux test](../../scripts/verify_gen6.rs) builds the same Rust surface,
BasicRender and Intel packet modules as the kernel. It ran as nobody
using only the render node. Reproduce on this profile with libdrm_intel
development files present and a writable private build directory.

```sh
rustc --edition 2024 -O scripts/verify_gen6.rs -o ./verify-gen6
./verify-gen6
```

The test builds a bounded series of SRC_COPY_BLT packets, terminates
the batch with MI_BATCH_BUFFER_END and pads it to a QWord. Only the two
operand addresses per command are relocated by libdrm. The test requests
I915_EXEC_BLT and waits for completion before reading the private source
and destination objects back. The layout test uses panel dimensions and
pitch without touching the actual display. Expected pixels come from
the CPU renderer. Both whole buffers, including padding and an extra
page on each, must agree.

| Case | Copies | Pixels copied | Bytes compared |
| --- | ---: | ---: | ---: |
| Clipped checkpoint, 144 and 160 byte strides | 1 | 594 | 16,384 |
| 1366 by 768, 5464 and 5504 byte strides | 1 | 1,049,088 | 8,433,664 |
| Dirty rectangles and single corner pixel | 4 | 412,421 | 8,462,336 |
| One command page, ordered overlapping destinations | 170 | 2,465,417 | 8,486,912 |

All 25,399,296 bytes agreed. BCS was idle with matching head and tail
afterwards. The reported engine and global reset counts stayed zero.
These results cover the command encoding and pixel output. Linux owned
the GPU mappings, power, submission queue, synchronization and recovery.
No DeadOS ring, hardware status page, post-sync sequence or GGTT update
was submitted. The OpenGL pipeline remains software rendered.

### Non-present GGTT entries

For the earlier `GGTT nonzero invalid entries` result, DeadOS now saves
one aligned run of eight invalid entries if one exists, continues looking
for a zero-filled run, and rereads all eight words before using a sample.
Only the opaque RAM-check path can use a nonzero sample. The hardware
reservation candidate API still requires all zeros. The shadow transaction
compares both original guards, rolls back only its own installed entries
and verifies the exact original table and cached translations. Tests cover
changed metadata, a later zero-filled run, partial installation and failed
start. The EliteBook remained in Linux, so its firmware handoff has not
been retested with this change.

### Combined image

The Windows x64 workspace suite passed 550 library tests with 15 ignored.
QEMU/KVM passed ten standard boots, two dual-adapter network checks and
two Gears runs under BIOS and UEFI. Both Gears images had 89,863 exact
pixels and two outside the one-unit tolerance out of 90,000. These runs
used standard VGA and the software renderer.

SHA-256 of `DeadOS-0.1.471-Gen6-batch.iso`

```text
fe4c4b26d2d555136e02a20b0cff6defe5240049e73bbdb44aaa8919c017ff11
```

## Boot-exclusive Gen6 copy path, 2026-12-16

The supplied HP package sp64730.exe contains Graphics/kit57911.inf.
Its driver version is 9.17.10.3347 dated 2013-10-31. The installation
table includes PCI\VEN_8086&DEV_0126&SUBSYS_161C103C. Only package
metadata and the INF were inspected. No Windows driver code was run,
disassembled or included in the image.

The standalone Windows x64 graphics harness passed 23 tests. The
workspace library suite passed 631 with 15 ignored. A simulated
register bank decoded the ring into private arrays. The probe checked
an offscreen copy before the first desktop transfer. The model then
compared the full 1366 by 768 image and a partial update with a 5504-byte
destination stride. All 40 padding bytes per row remained unchanged.
Sparse damage used the fallback. Other cases included a busy engine,
unavailable FIFO, missing wake acknowledgement, occupied table, failed
PTE installation, a foreign entry during rollback, stale completion,
wrong pixels, bad head, translation fault, failed stop and a changed
front mapping. Repeated presents after retirement issued no writes.

The private release image was built with both `--intel-blt` and
`--iwl6300-lab`. The image builder rejected the graphics flag without
`--dev-lab`. SHA-256 of `DeadOS-0.1.471-DevLink-Gen6-BLT.iso`

```text
1718d281f2e225f20dbafb8afb3c58c9212cbaeda22925f4e7e6ec6c60dd2bf0
```

BIOS QEMU booted with standard VGA and logged `Gen6 BLT skipped (no Intel panel owner)`.
The guest opened Run and launched the paired screen agent. Its 1280 by
800 capture agreed with every QEMU RGB channel. The Ethernet, WLAN
missing-device, process exit, persistent seed and read-only FAT checks
passed using a disposable AHCI volume.

The physical laptop remained on the preceding boot. The model cannot
verify native wake, GGTT ownership, cache coherence, ring execution,
scanout or latency. The earlier Gentoo test covered only i915-managed
copies. On a future [private graphics boot](../HARDWARE.md#experimental-gen6-desktop-copies)
check the startup message, first desktop fence, repeated large repaints,
the right edge of the panel and resolution rollback. Compare the same
workload with the second boot entry before drawing performance conclusions.

### EliteBook handoff and bounded strip copies, 2026-12-16

The next EliteBook boot had both development flags. The paired agent
reported a 1024 by 768 firmware framebuffer, a successful Intel panel
start and `Gen6 BLT BCS no private GGTT span`. The desktop subsequently
switched to 1366 by 768, also the dimensions of the remote capture.
The engine reached the reservation search but found no aligned run of
1033 non-present entries in the upper 256 MiB. It stopped before
installing any entries or submitting commands. The log did not record
the largest gap. Desktop copies continued on the CPU.

The register model reproduced the rejection with exactly eight slots.
The revised driver passed the same offscreen test with six mapped pages
and two guards. It then used the verified pair of pixel pages to stage
one wide row at a time. For a 1366 by 768 desktop the model checked
the 16-row submission limit, the untouched remainder and padding,
and retirement on a missing second completion. A separate case selected
a later, larger gap and verified a shorter final strip. The cap bounds
the number of synchronous submissions per update. It does not imply
a performance benefit.

The focused Windows graphics harness passed 26 tests. The Windows x64
workspace library run passed 634 with 15 ignored.
The Linux verification source compiled to metadata under Debian.
The combined private release image `DeadOS-0.1.471-DevLink-Gen6-Strips.iso`
had SHA-256

```text
d7c2ba42fc2d66782e9def728723c0dd1cc639417ef9f66f20a6f0125dbdf6d2
```

BIOS QEMU with standard VGA skipped the engine because there was no
Intel panel owner. The 1280 by 800 DevLink capture agreed with every
RGB channel of the emulator screenshot. DHCP, file round trips,
rejection of a corrupt transfer, missing WLAN hardware diagnostics,
agent exit, seed rotation and a read-only FAT check passed on a
disposable AHCI disk. This guest exercised the software path. The
smaller reservation, offscreen copy and desktop fences still need
verification on the EliteBook.

### First native desktop fence, 2026-12-16

On the next EliteBook 8460p boot the Intel panel driver started on
8086:0126. With both development options enabled the blitter scanned
65,536 upper GGTT entries, found 32,919 non-present and reported a
longest aligned span of 11 including guards. The offscreen comparison
passed. The first 1024 by 768 desktop transfer completed with 64 rows
reported. The log does not give the width of that update. This was the
single-region implementation, which allows the CPU to finish the frame.

The operator then switched to 1366 by 768 and reported a clean physical
display after the window movement check. The kernel recorded the mode
change with no subsequent engine retirement in the observed log. DevLink
captures changed from 1024 by 768 to 1366 by 768. These captures read
the retained desktop before scanout. The build logged only the first
desktop completion, so this run does not establish a native-resolution
fence, whole-frame coverage, or any speedup.

### Multiple upload regions

A synthetic table with an 11-slot main gap and 64 independent eight-slot
gaps reproduced the old limit of 32 full-width rows at 1366 by 768. The
number of extra gaps is a test input. The first hardware log reported
only the largest span.

With one command per region the same model completed the frame in three
submissions. It translated each source page through the modeled GGTT
and compared every pixel and all 40 padding bytes per row. Tests also
checked untouched guards, rollback on a rejected secondary mapping,
retirement on loss of the last region, a shorter final group and the
single-region fallback. A two-gap test placed upload regions near opposite
ends of the search range and verified reuse of both probe pages alongside
a separate six-page mapping. The focused Windows graphics suite passed
28 tests. Windows x64 workspace library tests passed 636 with 15 ignored.
The Debian verification source compiled to metadata.

The private combined release image `DeadOS-0.1.471-DevLink-Gen6-MultiStrip.iso`
had SHA-256

```text
e7cebb2ab8d9ab8b4b00fe96448eacaadd055ec946ea53fa2c4186ab0f0fa096
```

BIOS QEMU with standard VGA skipped the Intel path. The DevLink and
emulator captures agreed on every RGB channel at 1280 by 800. DHCP,
transfer integrity, missing WLAN hardware diagnostics, agent teardown,
seed rotation and a read-only FAT check passed on a disposable AHCI disk.

### Full native desktop copy on the EliteBook, 2026-12-16

The MultiStrip boot on the EliteBook 8460p (8086:0126) scanned 65,536
upper GGTT slots. Of these, 32,844 were non-present and the longest
aligned run contained 11 slots. The driver mapped nine primary pages
and 15 additional six-page regions. The offscreen pixel comparison
passed. The first 1024 by 768 update reported 435 copied rows.

After the mode change the driver logged
`Gen6 BLT full desktop fenced 1366x768`. This requires full-width damage
on all 768 rows and confirmed completion of every strip. The operator
reported clean, responsive output during repeated maximization and
restoration of a large window, including the right edge. No engine
retirement appeared in the subsequent log. The 1366 by 768 DevLink
capture confirms the retained desktop dimensions only.

The regression model uses the observed region capacities with synthetic
addresses and a chosen 1024-pixel width for the initial 435-row update.
After switching modes it compared two different full desktop patterns
and verified unchanged row padding. Each native repaint took 13 modeled
submissions. The hardware log does not count individual submissions.
The focused graphics tests passed 29 cases. The Windows x64 workspace
library suite passed 637 with 15 ignored.

This verifies the final 2D copy path on this laptop. Timings against the
CPU path, sustained throughput and hardware 3D rendering remain untested.

### Paired scanout timing, 2026-12-16

The [display copy comparison](../DEADCTL.md#intel-desktop-copy-comparison)
runs the existing CPU row writer and Intel presenter on the same retained
frame. The timer follows the RDTSC ordering guidance in the
[Intel SDM, volume 2](https://cdrdv2-public.intel.com/774492/325383-sdm-vol-2abcd.pdf#page=1285).
It includes CPU store draining and waits for each GPU completion. It
excludes readback, composition and network round trips. Nine sampled
pixels after each path check consistency. Replaying identical content
cannot independently prove a successful write.

The 15-region model completed the centered 640 by 400 copy in three
submissions and the full desktop in 13. With only two reused probe pages,
the model completed 48 of the 400 window rows in 16 submissions. The
test checked all pixels outside the region and row padding. A local
Windows harness with a simulated display exercised both orders, CPU
remainder, busy and scaled modes, invalid choices, failure retirement,
restoration and a readback mismatch. Host checks covered warm-up
exclusion, alternating order, medians, mixed coverage, report storage,
inconsistent samples and cancellation. The focused graphics harness
passed 30 tests and the Windows x64 workspace library suite passed 638
with 15 ignored.

SHA-256 of `DeadOS-0.1.471-DevLink-Gen6-CopyBench.iso`

```text
322190cbfbe1b50acca39f981235e27cd6750eb671d2533d4c888672a77398dd
```

Two standard VGA QEMU guests booted the release image from BIOS
with separate disposable AHCI volumes. With screen access enabled,
malformed comparison selectors failed and all four supported selectors
reported unavailable Intel hardware. The 1280 by 800 capture matched
every emulator RGB channel. With screen access off, both comparisons
and capture were denied. Both sessions verified DHCP, transfer integrity,
process teardown, seed rotation and read-only FAT checks. Neither guest
provides a hardware timing measurement.

### Split Gen6 setup pages, 2026-12-16

The next EliteBook boot reached 1366 by 768 on the benchmark kernel.
The upper GGTT scan reported 32,797 non-present slots out of 65,536
and a longest aligned run of seven. The eight-slot setup failed before
publication. The comparison reported unavailable and produced no times.
The earlier successful boots saw runs of eleven, so one boot's mapping
layout cannot establish a minimum for this machine.

A model with the observed seven-slot limit reproduced this rejection.
The revised allocator keeps the ring, status and pixel pairs in separate
guarded runs if needed. The test supplied 66 additional four-slot gaps,
an artificial distribution because the count of smaller gaps was not
logged. The model verified the probe, translated the command addresses,
compared a full native frame including padding and completed the copy in
12 submissions. Tests also covered only two available pairs, the
three-pair minimum, a rejected pixel mapping during setup, loss of a
status mapping and a contiguous probe with separate two-page uploads.

All 33 focused Windows graphics tests passed. The Windows x64 workspace
library run passed 642 with 15 ignored. The Linux verification source
compiled to metadata in Debian.

A concurrent change to 32-bit provider exports interrupted the combined
runtime build. For an isolated comparison the release kernel was built
separately. DeadBoot repackaged the CopyBench payload with that kernel.
The boot command, timeout and all 164 modules matched the previous image
byte for byte. SHA-256 of `DeadOS-0.1.471-DevLink-Gen6-PairBench.iso`

```text
9f9fc3ad97d65cce1d072007cc5d4cdd6ac0503b9fa463d6ba0c11f0c75cb727
```

BIOS QEMU booted the resulting image on a disposable AHCI volume.
Standard VGA skipped the engine and rejected the timing request.
The 1280 by 800 DevLink capture agreed with every RGB channel of the
emulator screenshot. DHCP, transfer integrity, agent exit, seed rotation
and read-only FAT verification passed.

### EliteBook copy timing, 2026-12-16

The PairBench boot on the EliteBook 8460p found 32,852 non-present
entries. The longest aligned run was 11. The probe used nine contiguous
primary pages and 39 additional six-page upload regions. The offscreen
comparison and a full 1366 by 768 desktop fence passed. The log showed
no engine retirement after the comparison. This boot did not select
the new split layout. Its hardware behavior remains unverified.

Three consecutive `deadctl diag gpu` runs each discarded one warm-up pair
per order for each workload. The table pools the 24 remaining pairs per
size, with 12 in each order. The clock frequency was 2,494,714,365 Hz.
The GPU covered every requested row in all 48 measured pairs.

| Area | Submissions per copy | CPU median | GPU path median | Ratio of medians |
| --- | ---: | ---: | ---: | ---: |
| 1366 by 768 desktop | 5 | 68.931 ms | 1.892 ms | 36.44? |
| 640 by 400 centered rectangle | 2 | 16.840 ms | 0.750 ms | 22.46? |

When the GPU ran first, its medians were 1.902 and 0.762 ms. CPU-first
pairs yielded 1.880 and 0.738 ms for the GPU. The CPU medians stayed
within 0.002 ms across the two orders for each workload. The GPU path
finished sooner in every measured pair. These numbers compare the
existing volatile CPU scanout loop with the synchronous Intel blitter.
They do not measure composition, frame rate, input latency or 3D rendering.
Repeat on other boots before generalizing across GGTT layouts.

The combined release build subsequently passed after the provider
changes settled. The physical figures above apply to the isolated
PairBench image.

### Sandy Bridge offscreen 3D checkpoint, 2026-12-16

The [Gen6 encoder](../../kernel/src/graphics/intel_3d.rs) builds a fixed
32 by 32 scene for the render command streamer. It uses pretransformed
vertices, two SIMD16 constant-color pixel shaders, a linear BGRA8 render
target and a single Y-tiled D32_FLOAT depth tile. The implementation
does not accept user commands or change WGL dispatch. The desktop still
uses the software OpenGL provider and the separate BLT presentation path
where enabled.

| Case | Visible red | Visible green | Background | Depth result |
| --- | ---: | ---: | ---: | --- |
| Near first, LESS | 240 | 111 | 673 | Nearest fragment |
| Far first, LESS | 240 | 111 | 673 | Nearest fragment |
| Near first, depth disabled | 191 | 160 | 673 | Unchanged clear value |

The two triangles overlap at 49 pixel centers. Every center lies strictly
on one side of each edge. Host tests decode the geometry, draw order,
depth state and color immediates and compare edge-function rasterization
with a separate integer reference. They exercise corrupted color, stale
completion, bad depth values, overlapping placements and rollback on a
reused staging page. Placement checks cover offsets and guard ranges only.
They cannot establish GGTT ownership or pin pages.

The [WGL reference](../../user/tests/modules/gl_depth.rs) uses the build
procedure in [Rendering checks](ioquake3.md#rendering-checks) with
`gl_depth.rs` as input. The identical x64 PE ran on non-elevated Windows
10.0.26100.8457 and the DeadOS BIOS QEMU guest with standard VGA. All
eight results matched, including every RGB pixel in all three cases,
context release and window destruction. The guest exited with status zero
and retired its mappings. Neither run executed the Gen6 packets.

The [Linux verifier](../../scripts/verify_gen6.rs) uses the same encoder.
Build on x86-64 Linux with libdrm development files installed. The dump
command requires a new output directory and opens no graphics device.

```sh
rustc --edition 2024 -O scripts/verify_gen6.rs -o /tmp/verify-gen6
/tmp/verify-gen6 --dump-triangles /tmp/gen6-packets
```

All three unrelocated batches decoded offline as 856 bytes each, with
two sequential triangle lists, a 128-byte depth pitch and batch end.
The EU disassembler reported four channel moves and an eight-register
render target write with end-of-thread for each pixel shader.

The i915 submission path remains unverified. For a separate hardware run,
use `/tmp/verify-gen6 --triangles` as an unprivileged user with access
to the i915 render node on the 8086:0126 test board. The command submits
experimental packets that could hang the GPU. Each case uses fresh GEM
objects and a two-second wait. Check four post-sync writes, every BGRA
pixel, the histogram of raw tile depth values and three guard pages.
The depth histogram avoids assumptions about CPU address swizzling.
It cannot detect a permutation of depth samples. The color comparison
checks spatial occlusion. Linux owns mapping, scheduling and reset.
Native DeadOS render-engine initialization, completion and recovery
remain separate work before enabling hardware rendering.

### Render ring checkpoint, 2026-12-16

The `verify-boot` entry now prepares a [render ring](../../kernel/src/graphics/intel_3d/ring.rs)
and replays the three scenes in ordinary kernel RAM. A ten-page allocation
backs five separate pairs of simulated GGTT slots. The pairs contain
status and ring, batch and state, then color, depth and completion each
with a trailing guard. The state page immediately follows the batch in
graphics address space so command overfetch has a valid translation
(SNB PRM Vol 1 Part 3, p. 100). The Linux verifier reserves a second
zeroed batch page for the same reason. Its three offline batch and state
dumps matched the previous encoder output byte for byte.

The [CPU replay](../../kernel/src/graphics/intel_3d/ring/replay.rs)
follows the relocated pointers, decodes the limited solid-color shader
format and rasterizes the submitted triangles with integer edge tests.
It checks each sample in the unswizzled Y tile, all color pixels, four
post-sync writes, untouched sync padding and three guard pages. The
checkpoint clears and releases the allocation and checks the free-page
count before reporting a pass. No part of this test programs GT registers
or installs a graphics mapping. It cannot establish EU execution, cache
coherence, engine timing or recovery.

Nine focused Gen6 3D tests passed. Fault cases include a missing overfetch
translation, aliased regions, truncated packets, a missing final flush,
invalid relocation fields, a damaged shader, reordered depth samples and
stray writes. The release kernel passed both BIOS and UEFI checkpoints
under QEMU with standard VGA. To repeat these two boots, add
`--checkpoint` to the [DeadBoot verification command](deadboot.md#verification).
The original diagnostic was `Gen6 3D check   passed (3 scenes, CPU only)`.
The [current checkpoint](#single-submission-mesh-replay-2026-12-16) includes
batch recovery and a larger render target.

On the same test image, normal BIOS and UEFI boots passed Gears motion,
pause, rotation, reset, resume and teardown. Each software-rendered reset
frame matched the saved Windows reference exactly at 89,863 of 90,000
pixels. Two pixels exceeded a one-level difference in an RGB channel.

### Render command streamer lifecycle, 2026-12-16

The [RCS controller](../../kernel/src/graphics/intel_3d/ring/engine.rs)
runs the three checkpoint scenes through a RAM model of the registers.
It requires an idle, disabled, unclaimed ring using global translations.
It sets the initial head and tail while disabled, programs the ring and
status addresses, enables the empty ring and advances the tail. Completion
requires the expected head, final post-sync value and idle indication.
Polling has both an elapsed-time bound and an iteration limit.

The original probe used identical post-sync values across scenes. A test
that substituted a half of the first scene's final marker into the second
scene failed to detect a stale value. Both halves now identify the scene
and slot. The regression test rejects either substitution. The offline
Linux verifier dumps contain twelve distinct 64-bit values. The batches
otherwise match their previous bytes, including the two draws per scene.
All three state pages were unchanged.

After an attempted enable, the controller requests a stop, waits for idle,
disables the ring and requests a synchronous flush before releasing stop.
An observed loss of ownership prevents further writes. A failed scene
ends the run. The fault tests include dropped and partially completed
writes, delayed or missing completion, clock wrap and stall, page faults,
a changed ring owner, failed stop, failed disable and failed flush.

This verifies register sequencing in software. The physical engine still
requires exclusive access coordinated with the blitter, GT wake and FIFO
handling, pinned pages, translation invalidation and cache synchronization.
The CPU checkpoint can release its pages because it never publishes them
to hardware. A register model cannot establish physical retirement or
demonstrate recovery from a GPU hang.

All 16 focused 3D tests and 658 workspace library tests passed. The
release build completed the three-scene checkpoint on both BIOS and
UEFI QEMU boots using standard VGA. These boots exercised the RAM port.

### Native offscreen test under the copy driver, 2026-12-16

The [optional board path](../../kernel/src/drivers/intel_bcs/render.rs)
uses the [copy driver's GT owner](../../kernel/src/graphics/intel_blt/scratch/engine/rcs.rs)
after the isolated BCS test, before the first desktop transfer. It is
restricted to the existing EliteBook profile with all three boot options
`dev-lab intel-blt intel-rcs`. The two development image scripts reject
`--intel-rcs` without `--intel-blt`. The normal boot and the copy-only
profile do not start a render test.

The owner serializes the two engines under one GT wake request for the
render transaction. It checks the BCS status page, ring and occupied
translations, reserves five separate guarded pairs in the upper GGTT
and checks all ten installed entries. Failed installation restores only
entries still owned by the request while the engines remain unclaimed
or idle. After publication the DMA pages stay pinned for the boot. Only
the CPU staging allocation can return to the allocator. Before enabling
the RCS and advancing its tail, the owner rechecks both mapping sets.

The render parser must stop and report idle before synchronizing and
invalidating the render TLBs. The initial PIPE_CONTROL also invalidates
instruction, vertex fetch and state caches for reused addresses. The
offline libdrm decoder identified those invalidations and both triangle
draws in each batch. The three state pages and all twelve scene markers
matched the expected encodings. The physical verifier checks color,
depth counts, completion values and guard pages. The RAM model also
checks individual depth positions using its known Y tile layout.

Four integrated tests ran the shared owner against a simulated register
bus. They covered full and fragmented placement, a subsequent desktop
copy, conflicting DMA regions, unavailable slots, partial installation,
foreign translations, missing completion and a stalled invalidation.
The release build and 662 workspace library tests passed. Standard VGA
QEMU passed both BIOS and UEFI CPU checkpoints. A private BIOS guest
with both opt-ins logged the explicit BLT and RCS skips and reached
the compositor. This does not exercise Intel hardware. See the later
[physical result](#physical-render-result-2026-12-16) for the boot test.

### Triangles development image, 2026-12-16

The physical diagnostic now logs the ring and parser before installation
and on a failed install or run while the owner still holds forcewake.
Only a completed, stopped and flushed engine permits copying the render
targets back to the CPU. The log identifies the first readback mismatch
or gives verified red, green and clear pixel counts for each draw.
The integrated model checks the initial state, an occupied status page,
stalled invalidation and failures during execution. All 53 focused tests
and 662 workspace library tests passed.

The release image `DeadOS-0.1.471-DevLink-Gen6-Triangles.iso` has SHA-256
`8f9af3c628aa2dff95a070b3b865ee7c64314455af0d2efd2b962a76994e8ac0`.
A BIOS QEMU guest with a Sandy Bridge CPU model, standard VGA and
a disposable AHCI volume booted the default entry with both graphics
flags and the 6300 lab option. Both graphics engines skipped, the firmware
integrity check passed and Ethernet reached the gateway. DevLink passed
transfer and corruption checks, rejected the unsupported GPU comparison
and matched the QEMU screen capture at 1280 by 800. The agent exited,
the guest advanced its test seed and the FAT check passed.

### EliteBook status page handoff, 2026-12-16

The Triangles BIOS boot on the EliteBook reached the render preflight.
Both snapshots showed zero head, tail, base and control. MI_MODE was
`0x200`, GFX_MODE was `0x800`, and INSTPM, pending and fault were zero.
HWS_PGA was `0x527d8000` both times. Requiring zero there rejected the
ring before installing any render mappings or staging a draw. The
software compositor presented the desktop, the panel switched to
1366 by 768 and DevLink connected. The copy benchmark was unavailable.

[SNB PRM volume 1 part 3, section 1.1.2.1](https://cdrdv2-public.intel.com/690971/snb-ihd-os-vol1-part3.pdf#page=6)
defines HWS_PGA as a page-aligned global graphics address with an
unspecified upper half at reset. The observed value lies above the
[documented global range](https://cdrdv2-public.intel.com/690968/snb-ihd-os-vol1-part2.pdf#page=33).
The observation cannot establish who wrote it. The exclusive board
port now permits a stable aligned value outside that range when the
ring is otherwise unclaimed. It checks again immediately before writing
the private status page. All subsequent ownership checks require the
new value. The generic RAM port still requires zero at entry.

The integrated model reproduced the board rejection before the change.
Afterward the same initial state completed all three modeled scenes.
In-range nonzero and misaligned addresses, all-ones reads, an enabled
ring and missing idle still reject before mapping. A status change during
base programming stops the handoff without overwriting the changed
register or submitting a draw.

All 54 focused graphics tests and 663 workspace library tests passed.
The release kernel passed the BIOS and UEFI QEMU boot checkpoints.
The development image `DeadOS-0.1.471-DevLink-Gen6-Triangles-HWS.iso`
has SHA-256
`3537b43d1a27b06b674eb7f2a6a725b7bbcba5cfb82490e9a250e5fae82318d7`.
Its BIOS guest repeated the DevLink transfer, diagnostic, screen,
shutdown and disposable volume checks above. Standard VGA skipped both
Intel engines as expected.

### Physical render result, 2026-12-16

The EliteBook 8460p booted the Triangles-HWS image through BIOS with
`dev-lab intel-blt intel-rcs iwl6300-lab`. The Intel HD Graphics 3000
reported the same `0x527d8000` initial status address and otherwise idle
registers. This time the native render engine completed all three
32 by 32 offscreen scenes. DevLink session `20261216-155808-fadc2d8f`
recorded the following verified color counts in `kernel.log`.

| Draw order | Depth test | Red | Green | Background |
| --- | --- | ---: | ---: | ---: |
| Near then far | On | 240 | 111 | 673 |
| Far then near | On | 240 | 111 | 673 |
| Near then far | Off | 191 | 160 | 673 |

The kernel checked all 3,072 color samples, four completion markers
per scene, sync padding, the depth histogram and three guard pages per
scene. Depth testing kept the nearer red triangle in front in both draw
orders. With depth testing disabled, green replaced red at all 49
overlapping samples. No image was copied to the desktop.

The driver returned to BCS, presented at 1024 by 768 and completed a full
1366 by 768 update after the mode change. The same session's `0003.json`
records eight measured pairs per workload from `deadctl diag gpu`.
Median desktop copies took 68.928 ms on CPU and 1.897 ms on BCS
(768 rows, five submissions). The 640 by 400 region took 16.841 ms
and 0.758 ms respectively (400 rows, two submissions).

These are final copy times. There was no 3D timing measurement. The test
used fixed kernel commands before desktop startup. Application OpenGL,
repeated rendering during desktop activity, recovery from a GPU hang
and physical UEFI startup with RCS remain outside this result.

### Runtime submissions between copies, 2026-12-16

The opt-in driver retains the five guarded regions after the third
verified boot scene. A runtime request consumes the saved state and
returns it only after the render engine has retired, the owner has
verified both sets of mappings and the GT wake request has cleared.
No application-supplied commands, geometry or physical addresses enter
the render path. The ten-page staging buffer stays private to the CPU.
The [development operation](../../user/CONTRACTS.md) returns the verified
color buffer converted to RGB.

The offline Linux dump of the new generation-zero probe matched the
previous board verifier byte for byte for all three batches, state pages
and relocation lists. The integrated model interleaved twelve offscreen
submissions with twelve desktop copies using fragmented mappings. It
checked both halves of each completion value, an unchanged front buffer
during rendering and no new status page, ring base or mapping writes.
Tests also covered changed DMA addresses, foreign status and mapping
entries, missing fences, stale completions and generation exhaustion.
All 57 focused graphics tests and 666 workspace library tests passed.

The host test exercised the local screen requirement, sequence and
clock checks, pixel mismatch, truncation, cancellation after four draws,
PNG output and median selection. The release build and the private
agent build passed.

The standard release build produced the inputs for
`DeadOS-0.1.471-DevLink-Gen6-Runtime3D.iso` with SHA-256
`37ee41a2b83a538ec882b8872f949e0486f197c697c7f9ffe79f3e4559d72588`.
Two BIOS QEMU guests with separate disposable AHCI disks exercised the
same image. With local screen sharing enabled, the agent rejected
malformed requests and reported the render engine unavailable on VGA.
Without that opt-in it denied the requests. Both guests passed the
transfer, network, CLI, shutdown, seed rotation and FAT checks. The
shared screen matched QEMU at 1280 by 800.

### Runtime ring offsets on the EliteBook, 2026-12-16

The Runtime3D BIOS boot completed all three scenes and presented a full
1366 by 768 desktop. In session `20261216-163104-84dfb87a` the first
`diag gpu3d` request failed the ring ownership check before submission.
The resume log recorded zero head, tail and control, base `0x1000f000`,
status `0x1000e000`, idle mode `0x200` and no fault. Both accelerated
paths retired after eleven desktop frames. DevLink remained available.
This observation does not identify what cleared the offsets.

[Intel SNB PRM volume 1 part 3, section 1.1.6](https://cdrdv2-public.intel.com/690971/snb-ihd-os-vol1-part3.pdf#page=39)
describes programming the offsets before enabling the ring. The driver
already initializes both offsets on the disabled ring. The new runtime
preflight accepts a stable zero pair as well as a stable retired end
pair, with matching owner, mappings and the exact previous completion
value. Boot submissions still require the retired position between draws.

The model first reproduced the ownership failure with cleared offsets.
The fix passed three consecutive cleared-offset submissions and rejected
unequal offsets, arbitrary equal offsets, a moved cursor during staging,
foreign addresses, an enabled or non-idle ring and missing or stale
completion values. All 60 focused tests and 670 workspace library tests
passed. The release image `DeadOS-0.1.471-DevLink-Gen6-Runtime3D-Resume.iso`
has SHA-256 `0df19861911ac8e27eb465f05fefe57f0dd0d3392f662899949ee4fcee81f46a`.
The 172 module labels and hashes and boot command matched Runtime3D.
The release kernel passed the BIOS and UEFI CPU checkpoints. The BIOS
development image passed the QEMU DevLink checks, including unsupported
render requests on standard VGA, screen capture, exit and FAT checks.

### Physical runtime rendering, 2026-12-16

The EliteBook 8460p booted Runtime3D-Resume through BIOS. The three
startup draws and a full 1366 by 768 desktop copy passed. The first
runtime wake again reported zero head and tail, base `0x1000f000` and
status `0x1000e000`. The driver verified the previous completion and
successfully reused the ring. DevLink session `20261216-164153-ddefc8b7`
alternated three `diag gpu3d` runs with three `diag gpu` runs.

| Render and copy reports | Draw sequence | Render median | 1366 by 768 GPU copy | 640 by 400 GPU copy |
| --- | --- | ---: | ---: | ---: |
| 0003 and 0005 | 1–12 | 0.505 ms | 1.900 ms | 0.749 ms |
| 0006 and 0007 | 13–24 | 0.505 ms | 1.900 ms | 0.748 ms |
| 0008 and 0009 | 25–36 | 0.505 ms | 1.898 ms | 0.749 ms |

Each render median excludes three warm-up scenes and includes nine
driver calls with staging, execution, shutdown, verification and RGB
conversion. Each copy median uses eight measured pairs with full GPU
row coverage. All 36 render sequence numbers were consecutive. The
host verified every pixel and checked the decoded RGB of the nine
saved PNGs against all 36 sample hashes. Both depth-tested orders
produced the same 240 red, 111 green and 673 background pixels. With
depth disabled, exactly 49 red pixels became green.

This demonstrates serialized offscreen rendering between desktop
copies on the test board. It measures fixed 32 by 32 scenes. No
application OpenGL, concurrent engine use or frame rate was measured.

### Windowed Gen6 triangle, 2026-12-16

The private development image
`DeadOS-0.1.471-DevLink-Gen6-TriangleWindow.iso` has SHA-256
`8ca6173d95b81a8dd348a0f5052c6fadbe1840f441434a5c3cf0d6efcf388e30`.
The boot command and 171 of 172 modules match Runtime3D-Resume.
The kernel and fixture tree changed. The tree adds `C:\triangle.exe`.

The application selects one of 128 orientations on each timer tick
and sends six coordinates. The grid uses eighths of a pixel, representable
at either setup precision described in the
[Intel Sandy Bridge PRM, volume 2 part 1, section 6.3.8](https://cdrdv2-public.intel.com/690976/snb-ihd-os-vol2-part1.pdf#page=234).
The coordinates avoid pixel-center ties. A host test checks the fixed
commands, relocations and all state words outside those coordinates.
The standalone `scripts/verify_triangle.rs` tests replayed all 128
draws and compared 131,072 RGB samples to the window's CPU reference.
All 62 tests and 672 workspace library tests passed.

The host initially rejected interleaved draw numbers. After allowing
strictly increasing 28-bit identifiers, the mock accepted interleaved
draws and rejected zero, duplicate, decreasing and oversized values.
The guest agent still rejects requests for variable geometry.

The release kernel passed BIOS and UEFI boot checkpoints. On QEMU
standard VGA a small test image exercised Win+R launch, animation in
`/reference` mode, pause, reset, stepping both ways, resume and exit.
The reset and right-step screenshots matched poses 0 and 1 outside
the 102 cursor pixels. The default launch reported unavailable and
exited with status 3. Both exits retired the application mappings.
The full development ISO passed the BIOS DevLink test on a temporary
AHCI FAT32 volume, including unsupported renderer handling, desktop
capture, seed rotation and a read-only filesystem check.

On the full ISO, `python3 -B scripts/verify_compositor.py --triangle <iso>`
passed under QEMU TCG on standard VGA. The test waited for all 128
reference positions, checked the enlarged tiles with the pointer moved
aside, exercised pause, reset, step, resume and exit, then verified the
unavailable-GPU path. This tests the window without a physical GPU.

### Physical windowed rendering, 2026-12-16

The EliteBook 8460p booted TriangleWindow through BIOS. The Intel HD
Graphics 3000 passed all three startup scenes and the desktop copy at
1366 by 768. DevLink session `20261216-171452-87db1037` recorded the
following work on the same boot.

| Test | Before launching the window | With the window rotating |
| --- | ---: | ---: |
| Fixed render, median of nine after three warm-ups | 0.528 ms | 0.533 ms |
| Full desktop GPU copy, median of eight pairs | 1.915 ms | 1.940 ms |
| 640 by 400 GPU copy, median of eight pairs | 0.757 ms | 0.773 ms |

Render reports 0007 and 0011 passed all 24 fixed-scene pixel checks.
The host decoded the six PNGs and verified each sample's RGB hash.
Copy reports 0009 and 0013 covered all rows. The window started at
draw 13 and completed its first 128 distinct positions at draw 140.
During report 0011 the twelve diagnostic draws spanned sequence numbers
550 through 637, leaving 76 intervening window draws. The window
completed frames 1024 and 2048 at sequences 1048 and 2072, accounting
for both sets of twelve diagnostic requests.

Desktop captures 0010 and 0012 matched CPU reference positions 48
and 116 respectively. Each comparison covered every pixel of the
352 by 352 image at (507, 190), with zero differences. DevLink reads
the logical desktop before scanout. These checks cover the private
32 by 32 GPU render path, CPU enlargement and GDI painting. They do
not measure visible frame rate or exercise the OpenGL provider.

### Physical mesh rendering, 2026-12-16

The same TriangleWindow boot and session `20261216-171452-87db1037`
ran a new build of the triangle application from the work disk with
`/mesh`. The transferred 78,336-byte file and the copy pulled back
both had SHA-256
`e2ffba9cec48c13b96a40c7d03f456d1ca9012bd8e1d4c368e63b379a742d4b2`.
The original triangle exited with status zero and retired mappings.
No kernel, firmware or system DLL was replaced.

The application links the shared fixed-function renderer directly.
Each of the 20 faces uses one translated tile. The lab GPU draw
returns red samples for the submitted triangle, which form a coverage
mask. Software applies depth testing across faces and shades the
88 by 88 result. A frame requires all 20 masks.

| Completed frames | Last draw sequence | Distinct orientations |
| ---: | ---: | ---: |
| 1 | 12598 | 1 |
| 128 | 15138 | 128 |
| 1024 | 33070 | 128 |
| 4096 | 94510 | 128 |

These counters account for 81,920 mesh draws and the twelve fixed
diagnostic draws in report 0022. All twelve fixed scenes passed with
a median driver time of 0.325 ms after warm-up. Report 0024 confirmed
full copy coverage at 1366 by 768 and 640 by 400. Captures 0021 and
0023 matched software orientations 46 and 111 across all 123,904
pixels of each enlarged image. These results establish coverage and
composition correctness on this board. No speedup over software or
acceleration of ordinary WGL contexts was established.

All 18 renderer tests and the application library test passed. The
64-test host replay below includes all 2,560 mesh draws in a full turn.

~~~powershell
rustc --edition 2024 --crate-name deados_softgl --crate-type=rlib -O user/softgl/src/lib.rs -o target/libdeados_softgl.rlib
rustc --edition 2024 -O --test --cfg mesh --extern deados_softgl=target/libdeados_softgl.rlib scripts/verify_triangle.rs -o target/mesh-check.exe
target/mesh-check.exe --quiet
~~~

QEMU standard VGA passed both `verify_compositor.py --mesh` and
`--triangle` on a temporary fixture ISO. Both tests checked rotation,
pause, step, reset, resume, exit, unavailable hardware and cleanup.
The fixture used the earlier built providers, excluding the new
unbuilt `mpr.dll` from the checkout. The mesh reset and right-step
images matched software positions 0 and 1 outside the 102 cursor pixels.

### Tiled Gen6 batch replay, 2026-12-16

The MeshBatch development ISO has SHA-256
`db35bfd93f3947182433a36000823bb9953d1c02b1cf75bc8af88d099afbe1bd`.
The boot command and all 171 non-fixture modules match TriangleWindow.
This keeps the previous provider set without the unbuilt `mpr.dll`.
The kernel and fixture tree changed. The 86,016-byte triangle executable
was verified in the ISO against the local release build.

Each tile uses the clipped rectangle (0,0) through (31,31). The
signed drawing origin shifts the vertices by 0 or -32 on each axis
as described in the [Sandy Bridge PRM, volume 2 part 1, section 6.3.5](https://cdrdv2-public.intel.com/690976/snb-ihd-os-vol2-part1.pdf#page=228).
The vertex and program regions fit the existing state page even at
20 faces. The previous transaction is retained as a completion value
so the engine never holds an input reference across requests.

The 68-test host replay compared all 524,288 tile pixels from 128
orientations with the interpolated software depth result. This checks
the two-layer approximation for this particular convex solid and grid.
The model also rejected invalid coordinates, layers, winding, counts,
rectangle offsets and duplicate or malformed draws. Four tile submissions
followed by a fixed draw preserved the copy engine's front buffer.
A separate temporary host harness fed the application callback through
packet replay for 256 frames, checking 24 requests per frame in the
comparison turn and four afterward. Its clock was synthetic.

All 675 workspace library tests, 18 renderer tests and the application
test passed. On standard VGA, QEMU exercised the reference controls and
the unavailable-device exit with retired mappings. The first test script
expected a batch rejection after GPU coverage had already failed. The
corrected check verified the actual stop at the first missing request.
The full ISO passed BIOS DevLink transfer, capture, unsupported GPU,
WLAN firmware integrity, pairing rotation and temporary AHCI FAT checks.
The release kernel also passed the BIOS and UEFI CPU checkpoints
on the standard non-fixture test image. A first checkpoint attempt
with a fixture image failed. That profile skips the boot menu needed
to select the checkpoint.

The EliteBook 8460p booted MeshBatch through BIOS in session
`20261216-174236-533332e8`. All three boot scenes passed and the
display reached 1366 by 768. Before launching the batch window, report
0003 verified twelve fixed draws (median 0.499 ms after warm-up).
Report 0004 recorded full GPU row coverage with medians of 1.893 ms
for the desktop copy and 0.749 ms for the 640 by 400 region.

### MeshBatch overlap failure and MeshFront, 2026-12-16

On the same boot, the comparison completed pose 0 at draw 36. At
pose 2, tile 1 the kernel rejected pixel `0x106`, local (6,8) and
canvas (38,8). Both face 10 (far, `ff2d94c2`) and face 12 (near,
`ff1b72ae`) cover the sample. Their three signed edge values at
(308,68) in eighths of a pixel are (378,8325,4677) and (378,3003,511).
None is zero. The measured color was the far face's. Head and tail
were both `0x88`, control and fault were zero, and both accelerated
paths retired. DevLink stayed connected. The original log stops at
the first color difference and cannot distinguish a depth error from
a color write error.

MeshFront emits the two depth layers front to back and preserves
submission order within each layer. Strict LESS with opaque colors
and depth writes makes that transformation valid for this batch format.
A CS stall with pixel scoreboard stall separates the layers on mixed
tiles. See [Intel Sandy Bridge PRM volume 2 part 1, section 1.7.4.2.3](https://cdrdv2-public.intel.com/690976/snb-ihd-os-vol2-part1.pdf#page=73).
The physical cause of the original mismatch remains unresolved.
The driver still rejects any erroneous readback. The failure log now
includes the total color differences and expected and actual depth
counts, including invalid depth words.

The regression uses the captured pair plus equal-depth competitors.
The old stream failed the new ordering assertion. The revised stream
passed, including a check for the barrier and rejection of the observed
far color. The model reproduced the correct color in both orders and
cannot simulate physical timing. All 69 focused tests, 676 workspace
library tests on both Windows and Linux, and both CPU boot checkpoints
passed. The MeshFront ISO has SHA-256
`9ddff969a2056732503c23aaa75bf810a36c5b1e5ee526e6eec0861b1a54fb66`.
The boot command and all 172 module hashes match MeshBatch.

The second physical failure reproduced pose 2, tile 1, pixel
`0x106`, including both colors. The log still contained the full
`Batch { tile: 1, faces: [[...` dump. MeshFront uses the compact
`Tile` record and prints depth totals at this point. Inspection of
the packaged kernels confirmed the distinct diagnostics. Their
SHA-256 prefixes were `87caea28a1680a2b` (MeshBatch) and
`d7f4d728f3c63439` (MeshFront). The running kernel lacked an ID.
The evidence matches the older implementation and leaves the physical
MeshFront result unknown.

### Single-layer mesh diagnostic, 2026-12-16

The `/culled` variant keeps the front faces in input order. Host
packet replay compared all 524,288 tile pixels with the full software
mesh over 128 poses. Both the original and culled streams passed,
including the failed sample. All 70 focused tests passed. DevLink
transferred the 86,528-byte executable to the work disk and returned
an identical SHA-256 digest on readback. The live preflight reported
the missing kernel ID and the existing Gen6 retirement. No further
GPU submissions were attempted on this boot.

The QEMU guest log matched the staged kernel ID and failed comparison
with the older ID. DevLink transfers, desktop capture and the FAT32
scratch volume check passed. Standard VGA exercised mesh rotation,
pause, stepping, reset, resume and exit. Each of `/mesh`, `/batch`
and `/culled` reported missing acceleration and exited with status 3
after dismissal. These guest checks used the previous runtime provider
set because the new mpr.dll was absent from the staged binaries.
QEMU has no Intel panel owner and did not execute the hardware path.

### Rejecting a completed tile and replaying it over DevLink, 2026-12-16

The integrated model injected the captured far color at pixel 0x106
after a real packet replay. Before the change the owner became inactive.
Afterward the first request returned no frame, the desktop copy worked
and the next independent scene completed at sequence 2. A lost head,
lost fence or failed forcewake release still disabled the owner and
prevented a second submission. Separate tests covered a stray second
color, invalid depth, changed background counts, guard damage, padding
and lost markers. All 73 focused checks and 679 Windows workspace
library tests passed, with 15 workspace tests ignored. Both BIOS and
UEFI checkpoints ran the injected rejection and subsequent draw in RAM.

The saved pose 2 tile in scripts/fixtures/lab/overlap.json produced the
same 3,072 RGB bytes as the SoftGL frame after converting the background
to the diagnostic clear color. The Windows host checks rejected invalid
geometry, malformed replies, incorrect pixels and a retired session.
Two standard VGA guests tested the updated agent. Ordinary serve denied
tile requests. With serve-screen, malformed lengths and indices failed
and valid one-face and twenty-face requests reported missing hardware.
Both guests passed the scratch volume filesystem check.

The development image carries kernel ID `0baf401babeb7f7e` and SHA-256
`746bf02c982de02a732fb7b4ebd5815b5b4ef9ca69d4ad33a7f49c819d7c3ed9`.
The guest builds used the prior staged provider set without mpr.dll.
The physical overlap cause and live recovery on the HD 3000 remain open.

### Reloadable user-mode visibility pass, 2026-12-16

The existing recovery ISO booted unchanged with the new agent on a
disposable FAT32 work drive. On the same AHCI guest boot the guest Rust
compiler and linker built two DLLs from different source revisions. The
pass-through version returned mask `0xfffff`. After the first worker
unloaded and exited, the replacement returned `0x4181f` for pose 2,
tile 1. This preserves faces 0 through 4, 11, 12 and 18. The two DLL
hashes differed, both processes retired their mappings and the scratch
filesystem passed fsck.fat.

The host replayed all 512 compacted tiles through the packet model.
All 524,288 pixels matched the full SoftGL mesh. All 75 focused tests
passed, including layer ties, invalid inputs and empty coverage. Host
controller tests rejected stale DLLs, malformed masks and removal of a
winning face before submission.

The separate `verify_deadctl.py --gen6` run used the same ISO and a
virtio work volume. The CLI deployed the source, built the DLL inside
DeadOS, repeated the CPU test and attempted the compacted tile. The
guest log recorded three matching module loads and unloads. The test
receipt matched the Windows working source with snapshot
`47446961b7d4f629520a13a55521c0562ba71fb4a6bdc3a0d9ef7f914a405132`.
Standard VGA correctly reported no Intel renderer. These runs exercise
user-mode replacement only. The physical GPU path remains untested.

### Full rotation through the guest DLL, 2026-12-16

The Windows build generated 128 poses from the demo's mesh and the
SoftGL reference, translating the background to the lab clear color.
The SHA-256 of the geometry including the eight-byte header was
`1a42943f08c72214e1d6928253c703ae00be805fa1df5fe1223917ce0187592b`.
The 512 reference tiles in pose and then tile order hashed to
`7be0b35f263b171b1a324307338f56e059a40af2c14e4db86b1bddba0751d619`.

The standard VGA guest ran the current agent from a disposable work
volume on the same recovery ISO. The guest built the DLL from the
source snapshot above. For one rotation the worker read 40,968 bytes,
loaded the DLL once, evaluated 512 tiles and unloaded it. Its process
exited with status zero and retired mappings. The host verified the
receipt against the source. Of 10,240 candidate faces across tiles,
2,672 remained, between three and eight per tile. The captured mask
at pose 2 tile 1 was `0x4181f`.

Rasterizing just the selected faces reproduced all 524,288 SoftGL
pixels. Counting coverage independently at each pixel center found
249,767 samples covered by two input faces. Each of those samples had
exactly one covering face after filtering. No far face remained.
This result applies to this closed mesh. It does not show that the
physical device resolves overlapping layers correctly.

All 75 graphics checks passed with the guest masks supplied to the
host packet replay. Setting the last mask to zero failed at pose 127,
tile 3. To repeat the comparison in PowerShell, set `$receiptPath` to
the JSON file from `test gen6-turn` and run from the checkout root.

~~~powershell
rustc --edition 2024 -O --crate-name=deados_softgl --crate-type=rlib user/softgl/src/lib.rs -o target/devlink/libdeados_softgl.rlib
rustc --edition 2024 -O --test --cfg mesh --extern deados_softgl=target/devlink/libdeados_softgl.rlib scripts/verify_triangle.rs -o target/devlink/turn-check.exe
$receipt = Get-Content -Raw -LiteralPath $receiptPath | ConvertFrom-Json
$env:DEADOS_GEN6_MASKS = ($receipt.plan.masks | ForEach-Object { '{0:x5}' -f $_ }) -join ''
try { .\target\devlink\turn-check.exe } finally { Remove-Item Env:DEADOS_GEN6_MASKS }
~~~

Host tests used synthetic GPU responses for the image layout, timing,
cancellation, repeated sequence and changed clock checks. Injecting
the EliteBook's observed color at pixel `0x106` stopped the run after
the tenth draw and saved the compacted input. A second guest run
matched all masks and both fixture hashes. Standard VGA returned
error 50 on the first tile. The host saved its four faces and the
failure report without creating a GPU image. There was no physical
Intel submission during this check.

### Visible mesh window and offscreen preflight, 2026-12-16

The Visible development ISO preserved the recovery image's boot command,
kernel `0baf401babeb7f7e`, firmware, runtime and compiler. A package
comparison checked all 172 modules and the 25 files in the fixture tree.
Only `dc.exe` and `triangle.exe` changed in that tree. The ISO SHA-256 is
`9f4c04c5abfe1796d9f721cd055be2fada835893b9732668854952af85e0a4b9`.
It uses the previously staged runtime set, which excludes mpr.dll.

The window links the same face selection code as the development DLL.
The host test passes its actual in/out records through the Gen6 packet
model and rejects per-face coverage requests. It checked the first
512 draws, a repeat of pose 2, all displayed pixels and failure when
the tenth response contains the original wrong color. Timing functions
in this test are placeholders and provide no performance evidence.

The QEMU guest built both source files from snapshot
`b1a9fa71aa339439c9f68d23e0b43ecd75d7c310ae2bb17b801ecf46f80a1f3a`.
The receipt matched the working files. The full rotation kept 2,672
faces and standard VGA rejected the first hardware request with error
50. All 77 host checks passed with the masks from the guest. To include
the window loop, add these steps to the replay procedure above.

~~~powershell
rustc --edition 2024 -O --crate-name=deados_abi --crate-type=rlib crates/abi/src/lib.rs -o target/devlink/libturn_abi.rlib
rustc --edition 2024 -O --test --cfg mesh --cfg window --extern deados_abi=target/devlink/libturn_abi.rlib --extern deados_softgl=target/devlink/libdeados_softgl.rlib scripts/verify_triangle.rs -o target/devlink/turn-check.exe
~~~

The separate QEMU window run checked the software reference through
128 poses, image scaling, rotation, pause, reset, stepping in both
directions, resume and exit. On standard VGA the GPU modes reported
unavailability and exited after dismissal. The new `/visible` path
reported rejection at pose 0 tile 0. No simulated response was used
to display a GPU window in the guest.

### EliteBook visible tile readback, 2026-12-16

The physical 8460p booted the Visible kernel `0baf401babeb7f7e`. All
three startup draws passed and the copy engine fenced the 1366 by 768
desktop. The guest compiled the visibility DLL from the two graphics
sources above. The existing mirror also contained seven unchanged files.
The host verified the resulting nine-file snapshot
`ae04c013d6d8e4cf075d09bcf008083a04f96bb3a7f385bc055003a6fdcf7610`.

The first runtime draw used the captured pose 2 tile 1 with mask
`0x4181f`. All 1,024 RGB triples matched, including `1b72ae` at
`0x106`. The filtered tile retained face 12 and removed face 10.
The full rotation then returned sequences 2 through 513 in order.
The 2,672 selected faces produced 524,288 matching pixels, including
the same overlap location on draw 11. The assembled GPU PNG matched
the host software preview byte for byte. Its SHA-256 was
`46e9e686defe48b9d200727b2cd6f93b9c86a67ee595c4f0046f8e12e8b17fb8`.

At 2,494,827,563 ticks per second the median driver time was 447 µs
per tile. Summing each pose's four requests gave a median of 1,789 µs.
These measurements include staging, device execution, shutdown,
verification and readback. They exclude face selection, transport,
window drawing and presentation. The mesh contains no overlapping
samples after selection. This run does not resolve the original
two-layer depth or color write failure.

### EliteBook visible mesh window, 2026-12-16

On the same 1366 by 768 desktop, `C:\triangle.exe /visible` completed
its first 128 poses at render sequence 1025. All 128 assembled images
matched the independent SoftGL draw. The window submitted four tiles
per pose, starting with sequence 514. After the first rotation the
window continued making GPU requests without repeating the SoftGL
comparison.

The window alternated the order of the two paths and excluded eight
warm-up pairs. Across the next 120 poses the median was 529 µs for
SoftGL and 1,585 µs for the tiled path, including CPU face selection,
four synchronous driver calls, readback and image assembly. Neither
measurement includes the comparison, fourfold enlargement, painting
or timer waits. The hardware path took about three times as long on
this small workload. The measurement does not isolate GPU execution.

Two DevLink desktop captures matched poses 81 and 65 respectively.
For each capture, all 123,904 RGB pixels in the 352 by 352 render area
at (507, 190) matched the enlarged reference, including its border
and background. These captures sample the compositor buffer before
the final copy to the panel.

The window reached frame 4,096 at sequence 16,897 without a logged
render failure. From frame 3,072 to 4,096 the sequence advanced by
4,096. A host monotonic clock measured 40.96 seconds between those
log updates, about 25 rendered frames per second. The application
requests a 32 ms timer. DevLink log polling adds uncertainty, and
this measurement does not count physical panel refreshes.

### Single-pass visibility across four tiles, 2026-12-16

The window now computes the four masks together. Each triangle
contributes a 64-bit span on each intersecting scanline. Rows retain
coverage in 512 bytes of temporary storage. The window packs the
selected faces directly into the four requests. The driver interface
and number of submissions are unchanged.

A Windows host microbenchmark compared both selectors in one binary
with size optimization, fat LTO and one code generation unit. It used
the same precomputed geometry, checked the masks for every pose, and
alternated order. Each sample traversed all 128 poses 20 times. After
two warm-ups, medians over eight samples in three runs were 88–89 µs
per pose for four original calls and about 12 µs for one combined
call. Calling the revised selector once per tile as the V1 DLL does
took 45–46 µs per pose. These timings exclude geometry and submission.

On the running Visible boot, DevLink deployed two source files and
preserved the seven existing mirror files. The guest built and unloaded
the DLL. Its rotation receipt matched working snapshot
`3b0557cefdf484fa6dc6cf02c452dd72e31fb823b6dfbfa65dee05b999ec81ef`.
All 512 masks matched the previous hardware run. All 79 host checks
passed, including a scalar comparison over 256 sets of triangles,
driver clock changes and a synthetic timing check.

The transferred executable hashed to
`e617c20ef1aa1cc8fbe05a3f8fcf331d01aa72baa94fed05d8e3be84e5cf6786`
on readback. The physical window matched all 128 poses. A DevLink
capture matched pose 127 at all 123,904 enlarged pixels. Across the
120 timed poses the tiled path took a median 1,445 µs and SoftGL took
528 µs. The four driver calls per pose had a summed median of 1,318 µs
using their own clock. These intervals include verification and
readback. The two window runs on this boot used the same workload
and different executables. The 140 µs reduction in the tiled median
is a single before-and-after observation.

Frames 1,024 and 2,048 had render sequences 56,021 and 60,117.
Their log messages arrived 40.98 seconds apart, about 25 rendered
frames per second as before. No GPU retirement was logged.

### Single submission mesh replay, 2026-12-16

The CPU checkpoint models a single Gen6 batch for a 64×64 mesh. Color
is linear B8G8R8A8. Depth is D32_FLOAT in a 2×2 array of Y tiles.
Both surfaces use a 256-byte pitch. See [SNB PRM volume 1 part 2,
figures 4-5 and 4-6](https://cdrdv2-public.intel.com/690968/snb-ihd-os-vol1-part2.pdf)
and [volume 2 part 1, 3DSTATE_DEPTH_BUFFER](https://cdrdv2-public.intel.com/690976/snb-ihd-os-vol2-part1.pdf#page=322).
The five simulated GGTT regions hold 2, 2, 5, 5 and 2 pages respectively.
They contain the status page and ring, batch and state, guarded color,
guarded depth and guarded completion records. The test stops the simulated
engine, checks every color and depth sample, then submits a different
scene using the previous completion and register state.

The host test in `scripts/verify_triangle.rs` used the 512 masks from
the preceding Visible rotation. It combined the four masks per pose
and selected each face once in source order. The 128 successive frames
matched SoftGL at all 524,288 pixel positions. Counts include the batch
end and padding and exclude the ring itself and the separate state page.

| Work over 128 poses | Four tiles | Single target |
| --- | ---: | ---: |
| Submissions | 512 | 128 |
| Triangle draws | 2,672 | 1,278 |
| Batch command words (32 bits) | 134,038 | 42,716 |

All 85 focused host tests passed with the mesh and window checks enabled.
Faults included aliased or missing translations, a short target, stale
completion, damaged guards, a wrong pitch or rectangle, and swapped
depth samples with unchanged counts. A stale completion prevented
further submissions on that simulated controller.

The Windows workspace library run passed 685 tests with 15 ignored.
The release kernel with SHA-256
`c2309db51f0cdaa27d1191abe706591b156546e5064671353dd3c4f67189a5ba`
passed the BIOS and UEFI QEMU checkpoints. The test image reused all
170 modules from the earlier checkpoint image, verified byte for byte.
Both boots required the log line
`Gen6 3D check   passed (3 scenes + batch recovery + 64x64, CPU only)`.

This replay used only the simulated engine. It does not establish that
the regions are available on a given boot or predict frame time.

### Single submission driver and window, 2026-12-16

The Canvas development image adds the larger layout to the physical
miniport and a separate full-frame request to the local window. The
last Visible boot reported 32,773 non-present slots and a longest
aligned run of seven before BCS installation. Those counters cannot
establish that two guarded five-page ranges remain afterward. Check
the boot log for the selected layout before testing.

The Windows workspace library run passed 689 tests with 15 ignored.
All 91 focused checks passed with the previous guest mask receipt.
The integrated register model alternated full frames, a tile, a fixed
boot scene and desktop copies without installing mappings again.
It checked the ten-page fallback, failure during the thirteenth mapping
write, preservation of a foreign replacement, and detection of a changed
target, mapped guard or outer guard before submission. The window loop
made 128 requests in 128 poses, drew 1,278 faces and matched all SoftGL
frames. A changed final RGB byte caused rejection.

The private ISO reused the Visible image's runtime and tools. The
packaging check compared all 172 modules including the 25 files in the
fixture tree, with a new kernel and `triangle.exe`. The updated kernel ID
is `37590a5ecc3d89db`. Both BIOS and UEFI QEMU checkpoints passed on
the full image with 2 GiB and on the 170-module checkpoint image.
On standard VGA, `scripts/verify_compositor.py --mesh` checked the
reference window's rotation, appearance, pause, reset, stepping,
resume and close. All five hardware modes, including `/canvas`,
reported unavailable and exited with status 3 after dismissal.
Their process mappings retired.

| Artifact | SHA-256 |
| --- | --- |
| Kernel | `37590a5ecc3d89db05a853be9fefc9348fdfe57468971b4248e8b3be3780258e` |
| Triangle | `e0a4c30cbfe386fb757539d8b742e78e93774e27f2412f5fc1dce4ff271b86a5` |
| Canvas ISO | `b97e62e38fcb85112c808a6f6fdf5784dba2f92d2a463933e4e239a83f231219` |

### Physical single submission mesh, 2026-12-16

The EliteBook 8460p booted kernel `37590a5ecc3d89db` with 172 modules.
DevLink session `20261216-201833-78a0a1a2` reported 32,837 non-present
GGTT slots and a longest aligned run of 11 before BCS installation.
The RCS driver selected the sixteen-page layout. All three boot scenes
passed, the blitter fenced the full 1366×768 desktop and `diag gpu3d`
verified all twelve 32×32 readbacks. Receipt 0003 recorded a median
535 µs over the nine draws after warm-up.

The operator saw the blue solid rotating. The first 128 poses of
`C:\triangle.exe /canvas` matched SoftGL with render sequences 13 to
140 inclusive. DevLink captures 0010 and 0012 matched software poses
22 and 107 at all 123,904 RGB pixels in the 352×352 client image.
The reference was regenerated from the window's geometry and SoftGL
and checked against the earlier 128-frame RGB stream. The captures
sample the compositor buffer before final scanout.

Frame 1,024 carried sequence 1,036 and frame 2,048 carried sequence
2,060. Host monotonic time between their log updates was 40.96 seconds,
about 25 rendered frames per second with the 32 ms timer. DevLink
polling adds uncertainty. This measures application progress, not the
physical panel refresh rate. Frame 4,096 carried sequence 4,108.

The canvas window exited with status zero and retired its mappings.
On the same boot, the operator then launched `C:\triangle.exe /visible`.
All 128 poses matched. Frame 1 finished at sequence 4,697 and frame
128 at 5,205, a difference of four per pose. Capture 0015 matched
software pose 76 at every enlarged pixel. DevLink reported the same
kernel ID and no Gen6 retirement after both runs.

Each mode timed 120 poses after eight warm-ups. Values are medians
in microseconds per pose. The window alternates which renderer runs
first. Each driver sample includes wake, staging, execution, shutdown,
verification and readback. The four-tile measurement sums the driver
intervals within a pose before computing the median. GPU path time
includes those calls, face selection and image assembly. Neither path
includes enlargement, painting, presentation or timer waits.

| Mode on Canvas kernel | Requests | GPU path | Driver | SoftGL |
| --- | ---: | ---: | ---: | ---: |
| Full frame (`/canvas`) | 1 | 874 | 797 | 528 |
| Four tiles (`/visible`) | 4 | 1,940 | 1,808 | 528 |

The full-frame median was 55% lower than the tile median on this boot
and 40% lower than the previous Visible boot's 1,445 µs. The tile
median itself increased 34% between boots. The larger layout stages,
flushes and checks more memory for small draws, and the GGTT allocation
also changed. These two runs do not isolate the cost of those changes.
The full frame still took 346 µs longer than SoftGL for this mesh.
