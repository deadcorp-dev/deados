# Graphics phases 1 and 2, verification evidence

The baseline was commit `07a7925`. All product and guest test changes
are Rust. Private application files and the disposable verification ISOs
are excluded from the repository. The production image is built by
`python scripts/build.py --iso`.

## Implementation passes

| Pass | Change |
| --- | --- |
| 1 | Recorded the baseline, added damage tracking, incremental composition and cursor underlay tests. |
| 2 | Added checked surface layouts, BasicRender and GDI surface integration. |
| 3 | Introduced adapter identities, display topology, firmware and Standard VGA miniports, mode recovery, buffered scanout and frame statistics. |
| 4 | Implemented owned resources, physical storage, sharing, mapping, FIFO queues, synchronization, window presentation and process teardown. |
| 5 | Added the two native GDI32 ABI variants and standalone public and private graphics probes. |
| 6 | Isolated per-client resource exhaustion, tested allocation rollback, hardened framebuffer admission, DISPI revision handling and PnP fallback. |
| 7 | Protected nested GDI32 outputs against aliasing and added negative guest cases. |

## Checks and environments

- Windows 11 Pro x64, build 26100.8457. The public probes ran without
  elevation, once per architecture, with Rust 1.100.0. MSVC 14.44 layout
  reports for SDK 10.0.26100.0 headers supplied the AMD64 and I386
  sizes and offsets. Both targets compiled the ABI assertions.
- `cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc`
  passed 407 tests, with 15 ignored. The release workload below ran
  separately. `python scripts/pe_contract.py` verified provider exports,
  forwarders, imported application contracts and stack policy.
- QEMU 11.1.3, Debian under WSL, TCG, pc, max CPU, two vCPUs, 512 MiB,
  Standard VGA and no NIC. The ordinary desktop used no data disk.
  The private audio run used a newly created volume. All verification
  images had distinct paths. No physical GPU was tested.
- Baseline ISO SHA-256 was
  `F44F2AE9D77246E5D702647AB9AB87AD61918319275DB4EDE34103F58FC83B7C`.
  Final standard ISO SHA-256 was
  `C18B2EF256AFC70D163237487D91C2E29F3A354419B0591A9009E1FACB65AC5B`.

## Composition and resources

The [workload](../../kernel/src/win32k/session/measurements.rs) was
recorded before changing composition. Repeat using
`cargo test -p deados-kernel --release --lib --locked --offline --target x86_64-pc-windows-msvc desktop_workload -- --ignored --nocapture`.
Each case has 101 samples at 1024x768. The sink is RAM. Times include
composition and publication to the sink. Edit latency additionally
includes the initiating paint or move. All times below are microseconds.

| Workload | Median before | Median after | p95 before | p95 after | Edit to RAM median before / after | Pixels after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Full redraw | 444.0 | 406.1 | 516.2 | 529.3 | 637.2 / 583.5 | 786432 |
| 32x24 edit | 432.3 | 11.0 | 479.2 | 28.9 | 433.7 / 11.4 | 768 |
| Move a 400x280 window | 439.1 | 94.1 | 485.9 | 143.7 | 439.6 / 94.3 | 111168 |
| No change | 439.3 | 7.9 | 504.1 | 8.0 | 439.6 / 8.1 | 0 |

All baseline frames transferred 786432 pixels. Full-frame p95 increased
by 2.5% in this run. Full redraw still visits the whole screen and also
maintains the damage history. Timing is sensitive to host scheduling.
There is no claim of a consistent full-screen speedup.

Fifty create/destroy cycles and 100 session geometry changes left two
windows, 3593728 retained bytes and zero DCs on both builds, checked
after every cycle. Session metadata grew from 210816 to 219280 bytes.
The 24 MiB desktop arena is unchanged. The reserved pixel buffer grew
from 5 MiB to 8294400 bytes for 1080p, plus 8192 bytes of row bounds.
Managed client storage is charged separately on demand. A guest client
exiting with a blocked wait and pinned fill retired four handles, leaving
zero live handles, resident allocation bytes and pins in the isolated run.

## Desktop and input

QMP supplied keyboard and relative PS/2 mouse events. The performance
comparison used the same kernel and display path as the final image,
before the last user-mode buffer validation change. Host CPU is process
CPU time divided by wall time, expressed as a percentage of one core.

| Measurement | Before | After |
| --- | ---: | ---: |
| Idle, five seconds | 1.8% | 1.8% |
| Run dialog, 12 type/backspace pairs in about five seconds | 32.9% | 10.4% |
| Drag out and back, 20 steps each way | 22.2% / 21.7% | 7.9% / 7.4% |
| Input to observed frame median | 20.24 ms | 14.46 ms |
| Input to observed frame p95 | 26.17 ms | 21.48 ms |

Latency covers 40 ten-pixel title-bar moves. Each sample starts at
mouse injection and ends at the first QMP screen capture showing the
expected border at the new position. This includes emulator and capture
overhead. It does not measure a physical panel. Eleven paired captures
of the desktop, Run dialog and drag sequence matched outside the taskbar
and blinking caret. The automated incremental test also compares the
entire frame against a full redraw after paint, movement and teardown.

- Explorer, taskbar, Start, Run, Notepad typing and resize, title-bar drag,
  maximize, restore, minimize and taskbar restore were exercised. Calculator
  and Notepad exchanged stacking order. Calculator returned 15 for 12+3.
  Command Prompt ran `ver` and exited. Task Manager switched from Applications
  to Processes. Device Manager showed the QEMU display adapter.
- Display Properties timed out at 1920x1080 and returned to 1024x768.
  Accepting 1600x900 kept the mode for the session. The diskless guest
  correctly warned that settings could not be saved. Shutdown reported
  restored boot geometry and a stopped PCI device. The QMP connection
  closed before a further screenshot could be taken.
- A separate mode probe tested the nine admitted modes twice and restored
  the original geometry after each sweep. It verified that CDS_TEST
  preserved geometry and an unsupported width failed. The fixed-mode
  boot option and a separate image with the Bochs service disabled both
  reached Explorer through the firmware driver. Unit tests induced
  failed programming, failed rollback and later recovery.

## Compatibility and audio

[The public probe](../../user/tests/modules/graphics.rs) uses ordinary
PE imports. Compare redirected stdout on Windows with guest debug
strings without arguments. The optional argument `b` exercises the
DeadOS-only driver payload in a disposable guest. For the reference run,
the AMD64 and I386 observations agreed on each system.

| Probe | Windows host | DeadOS |
| --- | --- | --- |
| EnumAdapters2 capacity, live count | 34, 2 | 3, 2 |
| Non-null array with zero capacity | C0000023, count unchanged | Same |
| Invalid device input, invalid close, second device destruction | C000000D | Same |
| Adapter type bits, hexadecimal | 31B and 105 | 2 and 5 |
| Number of sources | 4 and 0 | 1 and 0 |
| Reopen by LUID, close, software device and context, fence create, signal, wait and teardown | Success | Success |

The host hardware context returned C0000001 without vendor private data.
The DeadOS display adapter is display-only. The Windows comparison
covers the public subset above. Software allocation descriptors and
command formats are driver-specific.

Guest-only checks covered malformed pitch, 272-byte stride, two fills,
a copy, 64x64 to 256x256 scaling, stale window and allocation rejection,
and GDI pixel readback of 00BB6C18 and 00259DE2. The aliasing regression
returned success before the fix and the test process exited with code 14.
After the fix, both architectures returned C000000D for overlapping
enumeration outputs, a null allocation record and an invalid command
length. Both guest probes then completed with exit code zero. The final
standard ISO also booted to Explorer and repeated the Run workload at
1.8% idle and 9.9% active CPU.

`wsl.exe -d Debian -- python3 scripts/verify_hda.py` detected both
440 and 880 Hz with Intel HDA output and ICH9 HDA duplex. A missing codec
was rejected. QEMU warned that the duplex input had no host ADC.
Only playback was tested. Private Winamp 5.9.2 loaded the MP3 and WASAPI
plug-ins, played and replayed a two-second 48 kHz MP3 and toggled the
playlist off and on. A WAV capture contained the four expected stereo
sections in order, alternating 600/1000 and 1000/600 Hz. The final
run had 19 consecutive matching 50 ms windows per section. The process
exited with status zero and retired mappings. The serial log also
reported declined GUI requests for some fonts, colors, text extents,
DCs and window lookups. The verified Winamp interactions do not establish
full GDI compatibility. The mode sweep logged one refused window query
after the Run dialog had already been destroyed.

## VirtIO-GPU 2D scanout

The original BIOS and OVMF guests enumerated PCI 1af4:1050 and started
`bootdisplay` on its VGA aperture. The new profile checks the transport
and the visible result independently. Build a fresh ISO, then run in WSL
with a matching OVMF code and variable template pair.

```sh
python3 -B scripts/verify_deadboot.py target/virtio-gpu.iso --virtio-gpu \
  --code /usr/share/OVMF/OVMF_CODE_4M.fd --vars /usr/share/OVMF/OVMF_VARS_4M.fd
```

The script uses Q35, two CPUs, 1 GiB RAM, xHCI input and no data disk.
It copies the UEFI variables for each boot. The normal case requires a
started PCI service, a page-aligned backing address, a full scanout fence
and a subsequent damage fence at a nonzero offset. It compares the
cursor area before and after motion and exercises Gears animation,
pause, rotation, reset colors, resume and exit. Start > Shut Down
must retire the resource and return the queue and scanout pages.
The driver checks the change in free page count during release.

Setting `max_hostmem=1M` forces resource creation to fail. The test
requires the out-of-memory response, a failed PCI node, a started
firmware display and a visible cursor update. The separate Basic Display
boot checks for a working firmware plane without PCI driver startup.
These cases exercise the 2D backend. They do not measure throughput
or exercise virgl, a physical GPU or an unresponsive device.

On 2026-12-17, QEMU 11.1.3 under Debian WSL with TCG passed all three
cases under both SeaBIOS and OVMF. Normal boots fenced 1024 by 768 and
1280 by 800 respectively, then a 12 by 18 cursor rectangle. Both
constrained boots returned 0x1201 on resource creation. The same ISO
passed the Standard VGA `--gears` regression under both firmware types.
The workspace library run passed 731 tests with 15 ignored, including
checks of the PCI chain, DMA address encoding, damage bounds, rejected
and stale completions, ownership and deferred release.

## VirGL display lists

The GL profile uses [QEMU's VirtIO GPU](https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html)
with a private VirGL v1 context. The wire definitions follow the
[VirtIO GPU public interface](https://github.com/torvalds/linux/blob/master/include/uapi/linux/virtio_gpu.h)
and Mesa's [VirGL commands](https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/virtio/virtio-gpu/virgl_protocol.h)
and [format declarations](https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/virtio/virtio-gpu/virgl_hw.h).
The kernel supplies fixed vertex and fragment programs in
[TGSI](https://docs.mesa3d.org/gallium/tgsi.html).

The Debian 13 WSL host used QEMU 11.1.3 from trixie-backports,
virglrenderer 1.1.0, SDL 2.32.4 and Mesa 25.0.7. QEMU modules must match
the installed QEMU binary. For this host the packages were staged locally
under the ignored build directory. The launcher also works with system
packages. Xvfb and xauth were already installed.

```sh
mkdir -p target/virgl/pkgs
(
  cd target/virgl/pkgs
  apt-get download qemu-system-modules-opengl/trixie-backports \
    qemu-system-gui/trixie-backports libvirglrenderer1 libepoxy0 \
    libsdl2-2.0-0 libdecor-0-0 libva-drm2 libva2 libxss1 libxcb-shape0 \
    x11-apps x11-utils mesa-utils-bin
  for package in *.deb; do dpkg-deb -x "$package" ../host; done
)
sh scripts/virgl.sh --verify target/deados-dual.iso \
  --code /usr/share/OVMF/OVMF_CODE_4M.fd --vars /usr/share/OVMF/OVMF_VARS_4M.fd \
  --gears-reference target/gl-reference.ppm --texture-references target
```

The verifier runs SDL on a private 24-bit Xvfb display. It uses
`xwininfo` and `xwd` to capture the actual GL window because the monitor
could not dump this texture scanout. Under the same Xvfb configuration
`glxinfo -B` with `GALLIUM_DRIVER=d3d12` reported accelerated D3D12 on
the NVIDIA GeForce GTX 1650 SUPER. The default driver reported llvmpipe.
The [unchanged Windows reference](gears.md#evidence) came from the
300 by 300 reset scene on Windows NT 10.0 build 26100 x64 with a standard
non-elevated token.

The startup test submits overlapping red and green triangles and checks
BGRA and depth inside and outside the triangle using a packed 449 by
450 transfer. Gears has to submit all three gears together before
culling, react to keyboard input and exit cleanly. The shutdown
check accounts for eight bytes per pixel per buffered batch, four per
color restore and zero for the direct draw and blit itself. It checks
retirement of the private context and return of its command, vertex and
readback pages after device reset. This covers one fixed-function scene.

### Baseline with one draw per list

On 2026-12-17 the Q35 TCG runs used `target/deados-virgl.iso` (SHA-256
`3B4D5563999327D6852DDA0B2099071E03D4FEFBABC27BBAAD1791455E1A7AB5`).
Both BIOS and UEFI retired 96 VirGL application draws each and matched
all 90,000 RGB pixels in the Windows reset scene exactly. Both passed
cursor, keyboard, animation and shutdown checks, including page release.
With plain VirtIO 2D the same image passed under both firmware types.
Software Gears matched 89,863 pixels exactly in each run, with two pixels
outside the one-level tolerance. The forced 1 MiB host memory limit and
the Basic Display boot each preserved the firmware display and working
cursor under both BIOS and UEFI.

The workspace library tests passed 733 tests with 15 ignored. The
separate SoftGL library suite passed all 94 tests.

### Grouped lists and packed transfers

The 2026-12-17 follow-up used `target/deados-batch.iso` (SHA-256
`148B9C2A9F791A9C3424CD2AD05FCB63E0EEE7FA5B67783B74D168CE2439C933`).
The primary metric was requested color and depth readback per Gears
frame. The baseline transferred three pairs of 512 by 512 planes
(6,291,456 bytes). The grouped version transferred one pair of 300 by
300 planes (720,000 bytes), a reduction of 88.6%. This counts the
VirtIO transfer payload. Host driver internals, vertex uploads and
desktop composition are outside that count.

For the extended runs, the verifier waited 10 seconds instead of two
after launching Gears, then performed the same interaction sequence.
Each optimized build ran alone on the same host. The baseline verifier
used the old serial format. Both builds matched all 90,000 reference
pixels on BIOS and UEFI. The first application draw grew from 762
vertices to 1,530 on both firmware types.

| Firmware | Baseline draws | Grouped draws | Grouped readback bytes |
| --- | ---: | ---: | ---: |
| BIOS | 300 | 162 | 116,640,000 |
| UEFI | 300 | 163 | 117,360,000 |

With three draws per frame initially and one after grouping, these
counts correspond to 100 frames before and 162–163 after. The test
includes launch, pauses and host-driven input. These counts do not
establish a steady-state frame rate or a general OpenGL speedup.
The workspace passed 733 library tests with 15 ignored. SoftGL passed
96 tests, including batch boundaries, matrix changes, packed rows and
software replay.

The standard verifier passed the same image on BIOS and UEFI with
52 and 53 VirGL batches respectively, 720,000 bytes per batch and exact
reset pixels. Both firmware types also passed plain 2D with the baseline
pixel counts, the 1 MiB allocation failure and Basic Display recovery.

### Direct presentation

The 2026-12-17 Q35 TCG checks used `target/deados-present.iso` (SHA-256
`418ADFA066C7A92917357C644AC3677DEC2EF7870EFF75171AFDBFE403FA9FDB`).
The VirGL context attached the existing BGRX scanout and submitted a
nearest RGBA blit from the private BGRA color target. In this QEMU
configuration the scanout and render target use opposite row origins.
The first trial showed an inverted image displaced by ten rows. Reversing
the source box and converting the destination Y coordinate matched all
90,000 Windows reset pixels on BIOS and UEFI.

The standard check rotates the paused scene, moves the software cursor
over it, rotates back while the cursor is inside and checks every pixel
after the cursor leaves. Both firmware types passed this check, motion,
keyboard controls, exit and fenced shutdown. The table counts only
application transfers, excluding the startup probe.

| Firmware | Direct presents | Buffered draws | Color restores | Readback bytes |
| --- | ---: | ---: | ---: | ---: |
| BIOS | 65 | 7 | 9 | 8,280,000 |
| UEFI | 66 | 6 | 9 | 7,560,000 |

Both runs had 72 direct or buffered draws. At the previous 720,000 bytes
per draw these would have requested 51,840,000 bytes each. Including
restores, the reduction was 84.0% on BIOS and 85.4% on UEFI. The
corresponding 2D, forced allocation failure and Basic Display boots
passed. The workspace passed 735 library tests with 15 ignored. SoftGL
passed all 97 tests.

The extended run used the earlier interaction sequence and ten-second
launch delay for comparison with grouped lists. One BIOS run failed
the post-resume motion threshold. Its cause is unresolved. A repeat
with the same threshold and extra pixel counts passed on both firmware
types. After resume 6,922 pixels changed on BIOS and 4,601 on UEFI.
BIOS recorded 222 direct presents, six buffered draws and 12 restores
(8,640,000 bytes). UEFI recorded 219 direct presents, ten buffered
draws and ten restores (10,800,000 bytes). Both reset images again
matched the Windows reference exactly.

### Texture sampling

The 2026-12-17 Q35 TCG checks used `target/deados-tex2.iso` (SHA-256
`C060CC1ABB8F78C9DFAB06FAB5FFCD8B5DFBF30A937C0D487F19546ACF4ABF87`).
The host GL check under Xvfb reported accelerated D3D12 on a GeForce
GTX 1650 SUPER. The [Gears reference](gears.md#reproducing-the-checks)
ran on Windows NT 10.0 build 26100 x64 with a standard non-elevated token.
The untextured reference was byte-identical to the earlier capture.
The SHA-256 digests of the two new 300 by 300 PPM files were

- Nearest `856F433B3771FDB25055326690AEBE271295FC9CB8C609C349F3D2D3640DB74D`
- Linear `82943B10820A308C9326568B7ACA8018F4FE406F37C593C1814BE68C12609304`

The startup probe clamps S past the right edge of a two-texel RGBA8
image, changes one texel and checks both BGRA8 results. It drops the
view and image before application draws. The upload counter excludes
this probe. The user provider still sends the image on each textured
request. The driver compares all captured bytes and dimensions to
avoid redundant transfers to the device.

The table shows exact matches and pixels outside +/-1 in any channel
out of 90,000. BIOS and UEFI returned the same counts.

| Scene | VirGL exact | VirGL outside | VirtIO 2D with SoftGL exact | SoftGL outside |
| --- | ---: | ---: | ---: | ---: |
| Reset | 90,000 | 0 | 89,863 | 2 |
| Nearest | 90,000 | 0 | 88,883 | 5 |
| Linear | 89,991 | 0 | 87,927 | 2 |

Both VirGL boots recorded five textured draws and one application
upload. Each restored the exact linear-filtered frame after rotating
the scene under the cursor and back. Turning texturing off restored
the original reset frame. BIOS reported 66 direct presents, 10 buffered
draws and 12 restores. UEFI reported 65, 11 and 12 respectively. Both
passed fenced shutdown and page retirement. These checks cover one
fixed-function scene and the small startup texture.

The forced allocation failure and Basic Display boots also passed the
firmware and cursor checks on both BIOS and UEFI.

The workspace passed 737 library tests with 15 ignored. SoftGL passed
99 tests. Checks include maximum upload and draw sizes, bad dimensions,
nonfinite UVs, sampler changes, state transitions and CPU replay.

### Mipmaps and texture residency

The 2026-12-17 Q35 TCG image was `target/deados-mipmap.iso` (SHA-256
`1775351F27253502D58FF142ACDEE1E92624295787B5B90504264408B2A9C58E`).
The [Windows check](gears.md#reproducing-the-checks) on NT 10.0 build
26100 x64 with a standard non-elevated token and a GeForce GTX 1650
SUPER reproduced the three earlier hashes. The new trilinear image
`gl-mipmap.ppm` had SHA-256
`63FA30F7C38080625011B89B3A6576DCA4897253E86C62116CBF0467D8C1F7C1`.

The startup check fills four slots, refreshes the first and inserts a
fifth texture. Reading the first again must hit, and reading the second
must miss. All eight reads check the sampled color and together require
six image uploads. A second check forces minification on a 2 by 2 image
and changes only the 1 by 1 level. Both colors must read back correctly.
Each slot can hold 349,524 bytes of texels. The driver reserves four
CPU copies and one capture buffer in addition to the vertex streams.
It still captures user data on cache hits. A complete image upload
counts once even when it takes several fenced writes.

An initial UEFI run missed motion between the first two captures.
The cause was not established. The verifier now waits up to six captures
for two visible frames of the red gear that differ by at least 3,000
channel values across the scene. The pause, rotation, cursor and
restoration checks still compare individual frames.

The first plain 2D run exceeded the one-level threshold on the new
mipmap scene. Of 1,129 differing pixels outside that threshold, 1,127
were off by two levels. The other two were on gear boundaries at
(131, 53) and (170, 193) in the top-down client. SoftGL uses analytic
perspective derivatives. [OpenGL 3.1 section 3.8](https://registry.khronos.org/OpenGL/specs/gl/glspec31.pdf)
allows approximations to the texture footprint. The exact source of
these differences is unverified. The verifier reports both thresholds
for this software case and allows up to 90 pixels outside two levels.
The VirGL checks and the three previous scenes retain the one-level
threshold.

Both final VirGL boots had nine textured submissions, including two
mipmapped submissions, and two application image uploads. Switching
back to the first image reproduced its linear frame byte for byte.
Of 90,000 mipmapped pixels, 89,995 matched Windows exactly and all
were within one channel level. The plain 2D boots had 72,815 exact
mipmap pixels, with the differences above on both firmware types.
All three earlier scenes retained their previous pixel counts.

| Firmware | Direct presents | Buffered draws | Color restores | Readback bytes |
| --- | ---: | ---: | ---: | ---: |
| BIOS | 70 | 12 | 16 | 14,400,000 |
| UEFI | 69 | 12 | 13 | 13,320,000 |

Both profiles passed interaction, process exit and fenced shutdown.
The forced allocation failure and Basic Display boots passed under
both firmware types. The workspace passed 737 library tests with
15 ignored. SoftGL passed 100 tests. These runs cover one texture
unit and a fixed-function scene on the accelerated D3D12 host.

### Persistent vertex and index buffers

The 2026-12-17 Q35 TCG runs used `target/deados-geometry.iso` (SHA-256
`7AAA27759491554789D9CE59428ED01F49F1F6F26CCC838428A43517796B36FD`)
and the unchanged Windows images from the mipmap check above. The
[encoder](../../kernel/src/graphics/virtio/virgl/geometry.rs) uses
VirGL SET_INDEX_BUFFER and DRAW_VBO with 16-bit indices. The driver
reserves 307,200 bytes of device vertex storage, 15,360 bytes for
indices and 99 guest pages for compaction and CPU copies.

The startup probe reads a pixel in the second triangle of a quad.
Five distinct colors cycle through four vertex ranges, then the
last color repeats. Six draws must reuse indices five times and skip
all vertex writes once. Startup transfers are excluded below.

The primary metric is geometry payload sent to the device over the
Gears interaction sequence. Expanded bytes count the captured vertices
and UVs for the same batches, which the previous driver uploaded in full.
Vertex bytes include UV writes. Index bytes include word padding. The
comparison excludes protocol headers, texture transfers and readbacks.

| Firmware | Indexed batches | Expanded bytes | Vertex bytes | Index bytes | Reduction |
| --- | ---: | ---: | ---: | ---: | ---: |
| BIOS | 79 | 3,985,920 | 1,713,280 | 205,512 | 51.9% |
| UEFI | 89 | 4,476,672 | 1,940,640 | 233,148 | 51.4% |

All batches used indices. BIOS skipped vertex uploads on 11 batches
and index uploads on 12. UEFI skipped 12 and 13 respectively. The
CPU still transforms and lights vertices, so rotation usually changes
the vertex stream. The counters measure transfer volume only. They
do not establish a frame-rate change.

Both runs matched all 90,000 Windows pixels for reset and nearest,
89,991 for linear and 89,995 for trilinear. All remaining differences
were within one channel level. Both passed pause, rotation, cursor
overlap, texture switching, resume, process exit and fenced shutdown.

The BIOS and UEFI plain 2D runs retained the earlier software pixel
counts, including two mipmap pixels outside two levels. Allocation
failure and Basic Display recovery passed on both firmware types.
The workspace passed 741 library tests with 15 ignored. SoftGL passed
100 tests. Packet tests cover cold writes, prefix reuse, rollover,
failed submission, attribute seams, odd index padding and the full
1,920-vertex unindexed path.

### Vertex transformation and lighting

The 2026-12-17 Q35 TCG runs used `target/deados-lit2.iso` (SHA-256
`BD34FAA297D92F77DDF60F562A54E960B04AC966D65B2322510DBDC593CECEE2`). The host reported
accelerated D3D12 on the GTX 1650 SUPER. The guest used the unchanged
Windows reference images described above.

The [vertex shader](../../kernel/src/graphics/virtio/virgl/lighting.rs)
uses [TGSI](https://docs.mesa3d.org/gallium/tgsi.html) constants for
the transforms, light direction and material. Gears supplies 2,640
vertices before culling and three groups per batch. For each indexed
group the driver binds the byte offset of its first index. A check with
a shared binding and different DRAW_VBO start values produced 22,459
pixels outside tolerance on this host. The last two gears appeared to use
the first gear's geometry. The startup check now uses opposite corners
of a quad, two transforms, a rotated normal and two materials. It checks
a pixel in each triangle and a pixel that would be covered if both ranges
started at index zero.

The larger batch limit reserves 491,520 bytes of vertex storage, 24,576
bytes of index storage and 158 guest pages for compaction and mirrors.
The verifier counts a reuse only when the batch writes no positions,
normals, UVs or indices. Every group still sends 160 bytes of constants.
The kernel still captures the full input on each submission.

| Firmware | Lit batches | Groups | Full geometry reuses | Expanded bytes | Vertex and UV bytes | Index bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| BIOS | 88 | 264 | 86 | 7,624,320 | 52,040 | 5,280 |
| UEFI | 85 | 255 | 83 | 7,370,880 | 52,040 | 5,280 |

Both runs indexed every batch. Each transferred 57,320 geometry bytes
in total, over 99% below its expanded input. The counts exclude
constants, command headers, texture uploads and readbacks. The expanded
input now includes back faces, so this ratio describes the current
workload only. It does not measure a frame-rate improvement.

Both runs matched 90,000 Windows pixels exactly for reset and nearest,
89,990 for linear and 89,995 for mipmapping. Every remaining difference
was within one channel level. Both passed animation, pause, rotation,
cursor overlap, texture switching, resume, exit and fenced shutdown.
BIOS recorded 75 direct presents and 13 buffered draws. UEFI recorded
71 direct presents and 14 buffered draws.

The workspace passed 743 library tests with 15 ignored. SoftGL passed
101 tests. These cover rejected lighting batches with saved state,
invalid group boundaries and constants, index offsets, matrix changes
and a 3,072-vertex textured packet spanning all eight groups.

Plain VirtIO-GPU 2D retained the previous software pixel counts on
both firmware types, including two mipmap pixels outside two levels.
Both also passed the 1 MiB allocation failure and Basic Display checks.

### Immutable geometry handles

The 2026-12-17 Q35 TCG runs used `target/deados-handles.iso` (SHA-256
`FA02A69131511E1A52C7870645B265F64D09B9B65A792F927D39E3D8A29DD4C8`).
The host again reported accelerated D3D12 on the GTX 1650 SUPER.
The verifier used the same Windows captures and tolerance as the
vertex lighting run.

The primary metric is geometry copied from the application into the
kernel over the Gears interaction sequence. Expanded bytes count the
vertex and UV arrays that the pointer path would submit for the same
batches. Captured bytes include both successful registrations and any
ordinary geometry drawn by value. These counts exclude lighting records,
texture pixels, readbacks and protocol headers. They measure traffic
across the guest syscall boundary. WGL still assembles and compares the
arrays in the application process.

| Firmware | Handle draws | Expanded bytes | Captured bytes | Reduction |
| --- | ---: | ---: | ---: | ---: |
| BIOS | 91 | 7,877,760 | 190,080 | 97.6% |
| UEFI | 87 | 7,539,840 | 190,080 | 97.5% |

Both runs created and released two handles. One registration captured
2,640 vertices at 32 bytes each and the other added eight bytes per
vertex for UVs. Every batch used a handle. Each run uploaded 52,040
vertex and UV bytes and 5,280 index bytes to the device, unchanged
from the lighting run. The counters do not measure frame rate.

BIOS had 79 direct presents and 12 buffered draws. UEFI had 74 and 13.
Both passed keyboard, cursor overlap, texture switching, process exit
and fenced shutdown. The accelerated scenes matched 90,000 Windows
pixels exactly for reset and nearest, 89,990 for linear and 89,995
for mipmapping. All other pixels were within one channel level.
Both plain 2D runs retained the earlier software counts, including
two mipmap pixels outside two levels. Allocation failure and Basic
Display checks passed on both firmware types.

The workspace passed 745 library tests with 15 ignored. SoftGL passed
102 tests. Checks include cross-process rejection, stale handles,
resource limits, shared ranges, failed submissions, exact stream
replacement and cleanup on drawable destruction.

### Immutable texture handles

The 2026-12-17 Q35 TCG checks used `target/deados-images.iso` (SHA-256
`693441E603AAE8DDA16951F4499FE22EC21A4B647295ABB50AC452F0C2355845`).
The WSL host reported accelerated Mesa D3D12 on the GTX 1650 SUPER.
The verifier reused the Windows captures and tolerances from the
geometry handle checks.

The primary metric is the number of RGBA8 bytes copied from the Gears
process into the guest kernel. Each pointer draw previously captured
every sampled level. The verifier derives the equivalent pointer traffic
from the actual draws and checks the driver counters against the known
texture sizes. The 32 by 32 image takes 4,096 bytes. All nine levels of
the 256 by 256 image take 349,524 bytes. The counts exclude descriptors,
pointer tables, geometry, lighting constants and readbacks.

The startup probe pins a two-level image and uploads five variations
through the ordinary pointer cache. It samples the original lower level
by handle and verifies its color before releasing the binding. Startup
traffic is excluded from the application counters.

Both BIOS and UEFI recorded seven base-only and two mipmapped draws.
Each run created and released two handles. All nine textured draws used
a handle. The kernel captured 353,620 bytes instead of the equivalent
727,720 pointer bytes, a 51.4% reduction. Device uploads stayed at two.
These counters measure transfer volume only. BIOS used geometry handles
on all 88 batches and UEFI on all 87.

Both accelerated boots matched all 90,000 Windows pixels for reset and
nearest, 89,990 for linear and 89,995 for mipmapping. Every remaining
difference was within one channel level. Both passed pause, rotation,
cursor overlap, texture switching, resume, exit and fenced shutdown.
The plain 2D runs retained the earlier software counts, including two
mipmap pixels outside two levels. Allocation failure and Basic Display
checks passed on both firmware types.

The workspace passed 746 library tests with 15 ignored. SoftGL passed
103 tests. Checks include cross-process and stale handle rejection,
slot sharing, quota limits, sampler changes, mip edits, mutable
framebuffer access, name reuse and context teardown.

### Compiled display list replay

The 2026-12-17 Q35 TCG runs used `target/deados-lists.iso` (SHA-256
`086B9C8C1DF28F61C6482B36BB6684FB98E4FE805E2E1FECE8AF78CB8086CAFC`).
The WSL host reported accelerated Mesa D3D12 on the GTX 1650 SUPER.
The reference images and tolerances were unchanged.

The primary metric is the number of expanded vertices that SoftGL
avoids assembling in the Gears interaction sequence. Previously the
provider dispatched all list commands and built 2,640 vertices for
each three-list invocation, even with a matching geometry handle.
At window teardown WGL reports list calls that built geometry and
those that reused a registered range. The verifier checks the number
of vertices skipped against the known size of each complete sequence.
List calls and device batches are counted separately because a paint
can also require a buffered resolve of the same submitted scene.

| Firmware | Lists assembled | Lists reused | Vertices assembled | Vertices skipped | Device batches |
| --- | ---: | ---: | ---: | ---: | ---: |
| BIOS | 6 | 321 | 5,280 | 282,480 | 114 |
| UEFI | 6 | 312 | 5,280 | 274,560 | 111 |

Both runs assembled the three gears once per layout, plain and textured.
The CPU still builds matrix and lighting constants, and the kernel still
encodes VirGL commands. These counts do not measure frame rate. Each
run captured 190,080 geometry bytes and 353,620 texture bytes and
released both pairs of handles.

Both accelerated boots matched all 90,000 Windows pixels for reset and
nearest, 89,990 for linear and 89,995 for mipmapping. Every remaining
difference was within one channel level. Both passed pause, rotation,
cursor overlap, texture switching, resume, exit and fenced shutdown.
The plain 2D results included the same two mipmap pixels outside two
levels. Low-memory and Basic Display recovery passed on both firmware
types.

The workspace passed 746 library tests with 15 ignored. SoftGL passed
107 tests. The new cases check primitive counts, final attributes,
matrix changes, texture replacement, inherited normals, shorter and
divergent sequences, context switches and CPU replay after rejection.

### Asynchronous direct presentation

The 2026-12-17 Q35 TCG runs used `target/deados-fences.iso` (SHA-256
`BB4D43E9DBACDD010DB1D8D2A1BD59FDBC928FAC21F401BAF77FBD1EA1482E8F`).
The WSL host reported accelerated Mesa D3D12 on the GTX 1650 SUPER.

The metric is the number of direct draw and flush fences that required
a blocking wait during the Gears interaction sequence. Previously the
driver entered a synchronous completion loop for each of the two fences
before returning from `EndPaint`. The new path submits one registered
draw and blit, then polls from the scheduler. Only a conflicting operation
that observes an incomplete fence enters the wait loop. The counters
exclude uploads, buffered draws and restores. They measure neither wait
duration nor frame rate.

| Firmware | Submitted | Flushes retired | Draw waits | Flush waits | Pending at shutdown |
| --- | ---: | ---: | ---: | ---: | ---: |
| BIOS | 104 | 104 | 0 | 0 | 0 |
| UEFI | 95 | 95 | 0 | 0 | 0 |

Each run also completed 14 buffered draws and 14 color restores,
reading back 15,120,000 bytes. Both passed animation, pause, rotation,
cursor overlap, texture changes, exit, handle release and device reset.
The unchanged Windows images matched exactly at all 90,000 pixels for
reset and nearest filtering, 89,990 for linear and 89,995 for mipmapping.
All accelerated differences were within one channel level.

Plain VirtIO 2D passed on both firmware types with the same two software
mipmap pixels outside two levels. The first low-memory run exposed a
missing command name in the rejection log. Restoring it allowed the
unchanged verifier to identify the failed resource creation. Both
low-memory and Basic Display boots passed the firmware and cursor checks.

The workspace passed 749 library tests with 15 ignored. SoftGL passed
107. The control queue tests exercise ring and clock wraparound,
overlapping submissions, expired deadlines, reset, invalid used entries,
device rejection and stale fences. No runtime fault was injected into a
live VirGL draw or flush.

### Two direct frames in flight

The 2026-12-18 Q35 TCG checks used `target/deados-dual.iso` (SHA-256
`97FC5FE712BDA019E09D61BD1E17ABC06CB6AAE289E6DBD081DC5D61CDA65106`).
The WSL host reported accelerated Mesa D3D12 on the GTX 1650 SUPER.
The previous driver drained the only frame slot at each direct submission.

The metric is how many submissions the guest accepted with the previous
frame still outstanding. It measures queue occupancy. It cannot establish
simultaneous GPU execution or an increase in frame rate. A second draw
gets its own target. Its separate blit waits for the previous flush and
its own draw fence. The first draw on an idle queue keeps the combined
draw and blit. The additional guest allocation is 1,152 KiB per device.

The startup probe submitted four 8 by 8 frames before binding scanout.
It filled both slots before polling and reused each once. Both firmware
runs recorded three overlapping submissions, four retired flushes and
slot 1 as the final published target. BGRA readback at (0, 7) returned
`[0, 0, 127, 255]` from slot 0 and `[0, 127, 0, 255]` from slot 1.
The driver resets these counters before application rendering.

| Gears | Submitted | Retired | Overlaps | Blocking waits | Pending at shutdown |
| --- | ---: | ---: | ---: | ---: | ---: |
| BIOS | 108 | 108 | 0 | 0 | 0 |
| UEFI | 100 | 100 | 0 | 0 | 0 |

An initial BIOS run during compilation failed to start Gears from
the Run dialog (process creation error 2). The final image ran with
the build finished and each guest alone. Both accelerated boots passed
animation, pause, rotation, cursor overlap, texture changes, exit and
device teardown. The Windows reference matched exactly for all 90,000
reset and nearest pixels, 89,990 linear pixels and 89,995 mipmapped
pixels. Every other accelerated difference was within one channel level.
Gears gave the scheduler enough time to finish each frame before the
next submission, so this workload alone does not demonstrate overlap.

Plain VirtIO 2D, low-memory recovery and Basic Display passed under both
firmware types. The software mipmap comparison retained the same two
pixels outside the two-level tolerance.

The workspace passed 752 library tests with 15 ignored. SoftGL passed
107. Host tests exercised reversed completions across ring wrap,
wrong-chain fences, independent deadlines, reset with two outstanding
requests, both slot reuse orders and the separate blit packet. The
guests exercised real queue reuse. Out-of-order completions and stale
replies were simulated in the host tests.

### VirGL submission deadlines

The first x64 Debian run of the [D3D12 compute probe](d3d12.md#three-dimensional-compute-on-virgl2)
completed the compute checks. During a later draw, QEMU traced a
376-byte context submission, fence `0x132` of type `0x207`, device
reset and then the fence response. The guest reported a command timeout
at `twelve_cb_done`. The trace establishes the order of those events.
It cannot distinguish a slow renderer from host scheduling delays.

[Virtio 1.2 section 5.7.6.5](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)
defines when a device may return a fenced command. DeadOS gives
`SUBMIT_3D` two seconds to allow for shader compilation and execution.
This local policy uses the same interval as the default
[Windows GPU preemption timeout](https://learn.microsoft.com/en-us/windows-hardware/drivers/display/timeout-detection-and-recovery).
DeadOS has no WDDM preemption here. A stalled synchronous submission
can now block for an extra second. Other requests retain one second.

Each chain keeps its publication timestamp even when the other chain
completes. At expiry the [queue](../../kernel/src/drivers/virtgpu/queue.rs)
checks the used index again in case a completion arrived between the
first read and the clock sample. A published entry still needs the
correct head, length and fence. An empty ring at expiry reports the
fence, elapsed ticks, calibrated frequency and, for VirGL packets,
the opcode. Only a valid completion or confirmed reset permits reuse.

With 100 ticks per second the [regression](../../kernel/src/graphics/virtio/control.rs)
originally timed out after 130 ticks. It now waits through tick 199
and fails at 200, including across clock wrap and after another
completion. The tests also check one-second transfers and controls,
a late entry on the second read, invalid indices, short replies,
wrong chains and stale fences. The kernel suite passed 841 tests
with 18 ignored.

On 2026-12-24 the delayed x64 checks used an unmodified QEMU in
Debian WSL with TCG, GTK and Mesa llvmpipe. To delay a specific
submission, send the `virtio_gpu_cmd_ctx_submit` trace to a 4 KiB
pipe. Drain the first three records. The next 93 records occupy
4,061 bytes. After the writer blocks on record 97 (376 bytes of
context commands), hold the reader for the chosen interval and
then drain it normally. The two vCPUs can also be descheduled.
The host delay does not guarantee a particular guest observation.

| Kernel | Host delay | Observed outcome |
| --- | ---: | --- |
| Previous | 1.30 s twice | One timeout at `twelve_cb_done`, one pass |
| Updated | 1.30 s twice | Two passes, including all 640 by 360 displayed pixels |
| Updated | 2.45 s | Timeout at `twelve_cb_done`, fence `0x134`, type `0x207` |

The last run logged 4,724,146,602 ticks at 1,886,262,344 Hz. Both
timed-out guests reported successful reset, exit status 1 and retired
process mappings. Each successful run matched 616 of 617 Windows
results and exited with status zero and retired mappings.

The ordinary runs used kernel SHA-256
`dd9fd395de052c9604a6617078d2abe7050f42c9d4cef632bce43f5cbad6b86a`
and the unchanged [x64 and x86 runtimes](d3d12.md#three-dimensional-compute-on-virgl2).
The probes and cached Windows 10.0.26300.10251 AMD64 results matched
by binary hash and build at medium integrity (native x64 and WOW64).
Direct3D 10 through 12 used WARP references. OpenGL used Intel Iris Xe
32.0.101.7088. Each row gives the result per architecture on both
Debian and Windows VirGL. The last column counts Debian transfers from
compute resource `0x101` with matching submission and transfer fences.

| Probe | Matched Windows | Remaining difference | Compute transfers |
| --- | ---: | --- | ---: |
| [Direct3D 10, 10.1 and 11](d3d11.md#virgl2-floating-point-compute) | 4,177 / 4,178 | Optional compute flag | 67 |
| [Direct3D 12](d3d12.md#three-dimensional-compute-on-virgl2) | 616 / 617 | Fifth mip at width eight | 20 |
| [OpenGL compute](ioquake3.md#opengl-compute-dispatch) | 31 / 32 | High-bit unsigned uniform query | 4 |

The Direct3D 10 and 11 comparison checked fenced device readback.
Debian also captured every client pixel after presentation for
Direct3D 12 and OpenGL compute. The private verifier captured the
GTK client via XWD. All 12,385 fenced commands in the six Debian
traces had responses. Windows QEMU loaded virglrenderer and Intel's
OpenGL driver. Its process 3D engine counter advanced in each run.
This includes presentation and cannot isolate individual shaders.
Debian exercised the virtual device with a software host renderer.

Eight more x86 probes ran under Windows VirGL with the same kernel.
The verifier checked each Windows result, device counters and process
cleanup. QEMU loaded Intel's driver and its 3D counter advanced for
each probe. The Direct3D 8, 9 and 9Ex differences were all the
[spotlight inner cone](d3d11.md#direct3d-spotlights). Direct3D 9
exercised device drawing and readback with composed presentation.

| Probe | Matched Windows | Direct presents / presents |
| --- | ---: | ---: |
| [Direct3D 1](d3d11.md#original-direct3d-execute-buffers) | 73 / 73 | 1 / 1 |
| [Direct3D 2](d3d11.md#windowed-direct3d-2) | 76 / 76 | 1 / 1 |
| [Direct3D 3](d3d11.md#windowed-direct3d-3) | 127 / 127 | 1 / 1 |
| [Direct3D 7](d3d11.md#windowed-direct3d-7) | 237 / 237 | 1 / 1 |
| [Direct3D 8](d3d11.md#windowed-direct3d-8) | 150 / 151 | 1 / 1 |
| [Direct3D 9](d3d11.md#mirror-once-addressing) | 750 / 751 | 0 / 2 |
| [Direct3D 9Ex](d3d11.md#windowed-direct3d-9ex) | 201 / 202 | 2 / 2 |
| [OpenGL multitexturing](ioquake3.md#fixed-function-multitexturing) | 65 / 65 | 1 / 1 |

A separate VirtIO 2D BIOS run under concurrent load opened Run but
timed out waiting for Gears to launch. With the other guests stopped,
the unchanged image passed the BIOS and UEFI Gears interaction and
shutdown checks. Both firmware types also passed low-memory fallback
and Basic Display cursor checks. The original launch failure remains
unexplained.

### Cursor movement during a staged paint

Gears passed the visible rotation, texture and cursor checks on Debian
VirGL, then exceeded the verifier's limit of three input barriers.
The previous kernel recorded seven. Two runs with the updated deadlines
recorded eight and four. The trace included pairs of color transfers
with a draw between them during rapid motion. These correspond to
restoring the published client and rendering the pending paint for
composition. Host scheduling changes how often input arrives during
this interval.

[Capturing a paint](../../kernel/src/process/direct.rs) only copies
the next draw's inputs. The GPU still has the last published color.
For the same owner, window and client rectangle, a moving cursor can
use that color until `EndPaint` submits the new frame with the latest
mask. Existing checks for desktop damage, capture, button transitions,
dragging and pointer overflow still apply. Without a published color
the cursor must stay clear of the pending paint.

The [session regression](../../kernel/src/win32k/session/mod.rs)
first failed when the cursor entered the pending client. It also
checks leaving the client, moving without a published frame, pressing
a button, changing the owner, window or region and finishing the paint.

With the cursor change the kernel suite passed 842 tests with 18
ignored. The new kernel's SHA-256 was
`47f0aeed07fda25aad02e29a7571301e9a254cbc9651c9e625d24ac2c83be4b5`.
The unmodified Gears executable ran under both firmware types on the
same diskless image (SHA-256
`9fc6c09f5b9cbcce1ffc98bffbbfb1e477b5138cfafe80ceae2d36debe8538e6`).
The first UEFI capture expected a 1280 by 800 client in a 1024 by 768
GTK window. Resizing the host window to the guest framebuffer let
the same checks run. Neither run used external reference images.

| Firmware | Retained motions | Input barriers | Submitted / retired frames | Fences / replies |
| --- | ---: | ---: | ---: | ---: |
| BIOS, 1024 by 768 | 116 | 0 | 341 / 341 | 1,412 / 1,412 |
| UEFI, 1280 by 800 | 115 | 0 | 355 / 355 | 1,405 / 1,405 |

Both runs passed animation, pause, rotation, cursor round trips,
stationary and moving cursor overlap, texture and mipmap changes,
exit and device reset. All geometry and texture handles retired.
No frame or cursor work remained at shutdown. Other desktop operations
still required nine color restores on BIOS and thirteen on UEFI.

Four Windows VirGL runs repeated the earlier comparisons on this
kernel. The x64 D3D12 probe matched 616 of 617 with 471 device draws
and zero software draws. The x86 probes matched 201 of 202 for D3D9Ex,
65 of 65 for OpenGL multitexturing and 31 of 32 for OpenGL compute.
The individual differences were unchanged. All four recorded direct
presents, host 3D engine activity and successful process cleanup.

### VirGL timing profile

Use the optional `virgl-profile` kernel feature with the same Gears
references and firmware as the [VirGL check](#virgl-display-lists).
From a built tree, rebuild the kernel, then package a fresh image in
Linux or Debian WSL. Choose an unused output path.

```sh
cargo build --release --locked --offline -p deados-kernel \
  --target x86_64-unknown-none --features virgl-profile
python3 -B scripts/image.py . --output target/deados-profile.iso
sh scripts/virgl.sh --verify --virgl-profile target/deados-profile.iso \
  --code /usr/share/OVMF/OVMF_CODE_4M.fd --vars /usr/share/OVMF/OVMF_VARS_4M.fd \
  --gears-reference target/gl-reference.ppm --texture-references target
```

The driver resets its counters after the startup probes. It uses the
BSP's ordered TSC timestamps and the same PIT calibration as the queue
deadline. The verifier checks the shutdown counts against draw, transfer
and lifetime counters before converting total, mean and maximum ticks
to microseconds. The timestamps include measurement overhead, guest
preemption and host scheduling. Driver stages exclude user-mode
OpenGL processing. The additional [frame submission intervals](#timer-driven-frame-submission)
include the time between kernel calls. Small differences can be noise.

`DirectLatency` spans return from draw publication through observation
of the flush fence. It overlaps other work and includes the time to
the next scheduler poll. `DirectWait` measures only blocking waits for
direct work. `DrawWait` covers synchronous draw completion, including
an interrupted paint that has to render before restoration. Transfer
timings include the read command and fence. Clearing the destination
and copying pixels after the transfer are separate measurements.

On 2026-12-18, three repetitions per firmware used the same optimized
kernel in `target/deados-profile.iso` (SHA-256
`BF4511018C7CD2BC086A9421D177FAA7523E38DCA4161B90ED74A45E563B4F5A`).
Each Q35 TCG guest ran alone after compilation. The WSL host reported
Mesa D3D12 acceleration on the GTX 1650 SUPER. The workload used the
existing Gears interaction sequence and unchanged Windows references.

The table gives estimated mean milliseconds per operation. Submission
adds input capture and validation, draw packet encoding and queue
publication. Readback adds the sequential color and depth transfers for
a buffered draw. Restore reads only color for desktop composition.
The two copy columns cover writing both planes to the caller and
restoring desktop and client pixels respectively. The rows have
different numbers of draws and restores, so these columns do not sum
to a per-frame time.

| Run | Firmware | Submission | Draw wait | Readback | Caller copy | Restore read | Restore copy |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | BIOS | 0.120 | 3.782 | 9.267 | 0.604 | 7.071 | 1.662 |
| 1 | UEFI | 0.157 | 3.514 | 9.269 | 0.628 | 7.099 | 1.636 |
| 2 | BIOS | 0.091 | 2.965 | 7.531 | 0.465 | 5.269 | 1.300 |
| 2 | UEFI | 0.080 | 2.370 | 6.704 | 0.360 | 4.073 | 1.054 |
| 3 | BIOS | 0.114 | 3.557 | 9.640 | 0.584 | 7.110 | 1.885 |
| 3 | UEFI | 0.117 | 3.829 | 9.416 | 0.580 | 6.874 | 1.592 |

The six runs completed 593 direct frames without a blocking direct
wait, 82 buffered draws and 85 color restores. Per buffered draw,
readback took 59 to 84 times the mean submission cost in the same run.
Image registration averaged 18 to 32 ms per call but happened only
twice per run. These figures suggest reducing how often the CPU needs
pixels, particularly on input events that leave the client untouched.

A separate experiment used both queue slots for the two transfers
after the draw fence. Two runs per firmware measured the entire
interval through the last completion. The estimated means were 9.565
and 9.066 ms on BIOS and 6.028 and 9.080 ms on UEFI. The guest PIT
calibration varied from 2.20 to 3.42 GHz across these boots. The paired
intervals averaged 19.92 to 21.65 million TSC ticks, compared with 21.17
and 21.21 million for the sequential transfers in run 3. Only the last
baseline run and the experiment retained raw clock rates. There was no
consistent improvement beyond run variation, so the driver retains
sequential transfers.

All ten profiled boots passed the two-slot probe, animation and input
checks, texture changes, resource retirement and shutdown. Reset and
nearest matched all 90,000 reference pixels. Linear and mipmapped
scenes matched 89,990 and 89,995 exactly, with all remaining channels
within one level.

With profiling disabled, `target/deados-standard.iso` (SHA-256
`9772956386620AB5A7CF70CF13EF8B9B7D822EB27ED39985AFC66DFAD8A82248`)
passed the same checks on BIOS and UEFI. Each retired 107 direct
frames with no blocking waits. The final workspace library suite passed
752 tests with 15 ignored. SoftGL passed 107. A separate verifier check
covered conversion, empty wait counters and nine invalid timing reports.

### Retaining direct clients across input

On 2026-12-18 the [profile setup](#virgl-timing-profile) compared the
previous kernel in `target/deados-profile.iso` with
`target/deados-input.iso` (SHA-256
`BE8F5A169174553E2573C5647920F7367A9121A2175DB98C167C7BD3B11BFF96`).
Q35 TCG guests ran one at a time with the same user programs and
Windows references. Mesa reported D3D12 acceleration on the GTX 1650
SUPER. The previous kernel lacks the new input counters, so those
checks applied only to the new kernel.

For both plain and linearly filtered Gears, the verifier moves the
cursor horizontally outside the paused client and back. The client
must stay identical. The restored desktop must also match outside the
taskbar. The extended sequence then sends Up, Right, Left and Down
before moving the cursor onto the client. Each key must change the
image and the final one must recover the starting pixels. Both
sequences also redraw under the cursor and check the uncovered client.

The primary measure is the number of GPU color restores. Each reads
360,000 bytes for a 300 by 300 client. A buffered draw reads twice
that amount for color and depth. The totals include both paths.

| Sequence | Firmware | Restores before / after | Buffered draws before / after | Total MB before / after |
| --- | --- | ---: | ---: | ---: |
| Cursor | BIOS | 13 / 11 | 13 / 15 | 14.04 / 14.76 |
| Cursor | UEFI | 14 / 12 | 13 / 14 | 14.40 / 14.40 |
| Extended | BIOS | 21 / 13 | 12 / 12 | 16.20 / 13.32 |
| Extended | UEFI | 20 / 14 | 12 / 14 | 15.84 / 15.12 |

In the shorter sequence, extra buffered draws offset both saved
restores on each firmware. The extended runs together reduced restores
from 41 to 27 and readback from 32.04 to 28.44 MB. The new kernel
kept the published client through 30 key events on BIOS and 29 on
UEFI, including key releases. Both kept eight motion events and took
two input barriers. A retained event need not save a transfer if
another operation needs the pixels before the next direct draw.

Total restore read time in the extended runs went from 358 to 257
million TSC ticks on BIOS and from 321 to 248 million on UEFI.
The guest clock calibration varied from 2.20 to 4.36 GHz across all
eight boots. These are individual workload measurements. They do
not establish a frame rate improvement.

All eight boots passed the two-slot probe, animation, cursor, texture,
handle retirement and shutdown checks. Reset and nearest matched all
90,000 reference pixels. Linear matched 89,990 exactly and mipmapped
matched 89,995. Every difference was within one channel level.

The final build shares the cursor size limit between the underlay and
the input check. With profiling disabled, `target/deados-input-release.iso`
(SHA-256
`D945C4028CFE92D33AEE4EDC3663B4951D57B7ABBFBFAD00801AEEB49B3DAAB6`)
passed the extended sequence on both firmware paths. BIOS retired
118 direct frames with 12 restores and UEFI retired 103 with 11.
Neither guest reported a blocking direct wait or a pending frame at
shutdown. Both kept eight motion events and took two input barriers.
Plain VirtIO 2D, the forced 1 MiB allocation failure and Basic Display
passed on both firmware paths. SoftGL retained the two mipmapped
pixels outside the two-level tolerance.

The workspace library suite passed 753 tests with 15 ignored. The new
test covers both cursor positions, clipping, capture, button state,
drag, lost input, overflow and pending desktop damage. SoftGL passed
107 tests.

### Color-only GPU paints

On 2026-12-18 the [profile setup](#virgl-timing-profile) used the
[extended input sequence](#retaining-direct-clients-across-input) and
the same Windows images. Q35 TCG guests ran one at a time after
compilation. Mesa reported accelerated D3D12 on the GTX 1650 SUPER.

The primary measure is full color and depth readbacks. The first
version of the change used `target/deados-color.iso` (SHA-256
`F6E3ED942BA4420975CC13E532CA8F9622176ECF9EAAD80C5D745B7608F63849`).
The final version also checks the active paint on a writable copy
and preserves DC cleanup on a failed transfer. It used
`target/deados-paint.iso` (SHA-256
`5213944C4CE40B9E5755B83A0A7F0FE6B1AB9B099F351F8AB7FD872F659F04B7`).

A composed draw transfers only the color of a new paint. A restore
reads the color of an already published frame. Both use the same
`RestoreRead` and `RestoreCopy` timers. The verifier checks the sum
of those counts, one depth transfer per full readback, the exact byte
total and one geometry batch per direct, composed or full draw.
Previously a draw interrupted before publication counted as a restore.
The baseline runs had no such interruptions.

| Kernel | Firmware | Direct | Full | Composed | Restores | Readback MB | Depth transfer, million ticks |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Input baseline | BIOS | 114 | 12 | 0 | 13 | 13.32 | 86.3 |
| Input baseline | UEFI | 106 | 14 | 0 | 14 | 15.12 | 99.3 |
| First | BIOS | 116 | 6 | 8 | 11 | 11.16 | 54.0 |
| First | UEFI | 121 | 6 | 6 | 11 | 10.44 | 42.4 |
| Final | BIOS | 103 | 6 | 12 | 13 | 13.32 | 39.8 |
| Final | UEFI | 132 | 6 | 8 | 13 | 11.88 | 46.7 |

The final pair reduced full readbacks from 26 to 12. Depth transfers
took 86.5 million TSC ticks combined, down from 185.6 million. Total
readback fell from 28.44 to 25.20 MB. The final BIOS run had enough
extra color reads to offset the depth savings on that boot. The number
of direct and composed draws varies with desktop activity. These
measurements do not establish an improvement in frame rate.

All four new profiled guests passed the two-slot probe, animation,
cursor overlap, texture changes, resource retirement and shutdown.
The final pair retired all 235 direct frames without blocking waits.
Reset and nearest matched every pixel. Linear matched 89,990 of
90,000 exactly and mipmapped matched 89,995. All differences were
within one channel level.

The workspace library suite passed 755 tests with 15 ignored. SoftGL
passed 107. Host tests exercised short color buffers, stale and nested
paints, snapshot visibility beneath a cursor and covering window, and
cleanup after a simulated lost device on common and private DCs.
No live device failure was injected during a draw.

The final profiled image also passed VirtIO 2D, forced allocation
failure with 1 MiB host memory and Basic Display on BIOS and UEFI.
The software mipmap comparison retained the same two pixels outside
the two-level tolerance.

With profiling disabled, `target/deados-paint-release.iso` (SHA-256
`5F149D05C537C909FD67592E2E6E39C1AA7E853FC5FB24A6327A95E488AB44D1`)
passed the same extended VirGL sequence and pixel checks. BIOS retired
105 direct frames and composed 12 paints. UEFI retired 118 and
composed eight. Each needed six full readbacks. Neither had a
pending frame or a blocking direct wait at shutdown.

### Preserving a swap across texture changes

On 2026-12-18, the [extended Gears sequence](#retaining-direct-clients-across-input)
used the same [profiling setup](#virgl-timing-profile) and Windows images
as the [color-only paint tests](#color-only-gpu-paints). The Q35 TCG
guests ran one at a time after compilation. Mesa reported accelerated
D3D12 on the GTX 1650 SUPER. The new profiled image was
`target/deados-sampler.iso` (SHA-256
`3A39F79DC191AFAB61E5BF7206026B1F3BCDC94614BCCCCAFDC8AC6B770572C0`).

The sequence switches to nearest filtering, linear filtering, a mip
chain, the original texture and finally untextured rendering. Each
next paint clears both color and depth. The verifier checks the first
full readback marker before sending Escape, then checks the transfer
counts after shutdown. The previous BIOS release image failed the
new pre-exit check. The SoftGL regression also failed on the previous
code when a texture bind forced a readback of a frame that the next
clear would replace.

| Profiled kernel and provider | Firmware | Direct | Full | Composed | Restores | Readback MB | Color and depth transfer, million ticks |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Paint baseline | BIOS | 103 | 6 | 12 | 13 | 13.32 | 114.6 |
| Paint baseline | UEFI | 132 | 6 | 8 | 13 | 11.88 | 124.8 |
| Saved sampler | BIOS | 109 | 1 | 9 | 10 | 7.56 | 20.8 |
| Saved sampler | UEFI | 104 | 1 | 9 | 9 | 7.20 | 21.2 |

The last column sums the `Color` and `Depth` timers for full readbacks
only. Neither new guest performed one until exit. Skipping ten full
readbacks saved 7.20 MB across the pair. The remaining 3.24 MB of the
observed reduction came from fewer color-only transfers. Those counts
vary with desktop activity. The result does not measure frame rate.

Both guests captured two images, drew ten textured batches including
one mipmapped batch, and released both texture and geometry handle
pairs. All 213 direct frames retired without a blocking direct wait.
Reset and nearest matched every reference pixel. Linear matched 89,990
and mipmapped matched 89,995 of 90,000 exactly. All other channels
were within one level.

The workspace passed 755 library tests with 15 ignored. SoftGL passed
111 tests. New coverage includes a full clear with no readback, replay
after rebinding and inserting names, restoration of the current
filters and binding after a rejected draw, edits to the default
texture, immediate error reporting and a subsequent draw without a
clear. Both x64 and x86 providers built. The Gears guest uses x64.

The same profiled image passed plain VirtIO 2D, a forced allocation
failure at 1 MiB host memory and Basic Display on both firmware paths.
The software mipmap comparison retained the same two pixels outside
the two-level tolerance.

With profiling disabled, `target/deados-sampler-release.iso` (SHA-256
`C16269986D62536DF9239DE4D103A1130F397340692A2A14307AC94C84D3D90F`)
passed both VirGL runs. BIOS retired 112 direct frames with 6.84 MB
of readback, UEFI retired 105 with 7.56 MB. Each had just one full
readback after Escape. The pixel counts matched the profiled runs,
with no blocking direct waits or pending frames at shutdown.

### Retiring the last untextured swap

On 2026-12-18 the [same interaction sequence](#preserving-a-swap-across-texture-changes)
ended with untextured animation, Escape and desktop shutdown. The
verifier now requires zero full color and depth readbacks through
shutdown. The previous release image failed this check on BIOS with
one full readback after Escape. The new profiled Q35 TCG image
`target/deados-retire.iso` (SHA-256
`98D16F86D7BDEEA94BA6328E6BDE88C3B942D5541AFE68A3165A3B540F11C319`)
ran on accelerated Mesa D3D12 on the GTX 1650 SUPER.

| Profiled run | Firmware | Direct | Full | Composed | Restores | Readback MB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Saved sampler | BIOS | 109 | 1 | 9 | 10 | 7.56 |
| Saved sampler | UEFI | 104 | 1 | 9 | 9 | 7.20 |
| Drawable retirement | BIOS | 102 | 0 | 12 | 9 | 7.56 |
| Drawable retirement | UEFI | 114 | 0 | 4 | 7 | 3.96 |

Each guest avoided one 720,000-byte transfer of two 300 by 300
planes. The profiled Color, Depth, Map and Copy stages all recorded
zero calls. Composition and desktop restores still transfer 360,000
bytes of color each. Their frequency varies, so the change in total
bytes cannot be attributed entirely to teardown.

All 216 direct frames retired with no blocking direct waits. Both
guests released two meshes and two images. Reset and nearest matched
all 90,000 reference pixels. Linear matched 89,990 exactly and
mipmapped matched 89,995 exactly. Every channel was within one level.

The drawable keeps the saved swap through unbinding and context
deletion. This respects the distinction between flushing work in
[wglMakeCurrent](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-wglmakecurrent)
and retaining the DC after
[wglDeleteContext](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-wgldeletecontext).
The optimization applies only to [self-contained lit groups](../../user/CONTRACTS.md#graphics-kernel-and-gdi32-thunks).

SoftGL passed 113 tests, including a rejected presentation, cached
mesh replay after deleting the original context, equal-depth rejection
in another context and exactly one mesh release on destruction.
A temporary single-threaded host harness exercised WGL with simulated
window and device calls. It created two contexts, deleted the first
and bound the second. Rejecting the replay submission recovered the
original color and depth in software. Deleting the current context
and closing without rebinding issued no readback. The guest runs
exercise the close path. The workspace passed 755 library tests with
15 ignored. Both provider architectures built and Gears used x64.

The profiled image also passed plain VirtIO 2D, forced allocation
failure at 1 MiB and Basic Display on both firmware paths. As before,
two software mipmap pixels differed by more than two levels.

With profiling disabled, `target/deados-retire-release.iso` (SHA-256
`48412395A2CEFB31083B4F9B9FAB64EE698653386012CFBCFA0932B89E728B52`)
passed both VirGL runs with zero full readbacks. BIOS retired 101
direct frames with 6.48 MB of color transfers. UEFI retired 107 with
6.84 MB. Pixel comparisons matched the profiled runs and both guests
released all registered geometry and images before shutdown.

### Direct paints under a stationary cursor

On 2026-12-18, the Q35 TCG tests extended the [Gears sequence](#retiring-the-last-untextured-swap)
with four more paused rotations under the cursor in each of the plain
and linear cases. Reversing them must reproduce the covered client
exactly. After further rotations, moving the cursor outside must reveal
the expected frame. The verifier checks the entire 300 by 300 client,
including the transparent parts of the glyph. The primary metric is
the number of those 11 paints that avoid a CPU color transfer. The
test requires at least eight direct redraws to allow for desktop activity.

The [previous release](#retiring-the-last-untextured-swap) ran the
extended sequence with the new counter check in report-only mode.
It composed all cursor-covered frames. The new path blits the complete
client and appends VirGL inline writes for opaque cursor spans before
the scanout flush. Both frame slots retain their own glyph masks.
A move over the client or a shape change can still require a color
restore to update the software cursor underlay.

The profiled image `target/deados-ink.iso` (SHA-256
`987AC2AA1C93CE0FBBB0C2780C5814E8035FB958F4C8F528CE1C2C74C748E70D`)
used the [existing host and profiling setup](#virgl-timing-profile).
`MaskedLatency` measures the cursor-covered subset of `DirectLatency`,
from submission to observing the flush fence. It includes scheduling
and polling time. Both guests completed all 11 covered frames directly.
BIOS retired 129 direct frames and UEFI retired 121. Neither had
blocking direct waits, unfinished frames or color-plus-depth readbacks.

| Profiled run | Composed | Restores | Readback MB | Covered mean ms | Covered peak ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| BIOS | 5 | 12 | 6.12 | 46.2 | 50.9 |
| UEFI | 6 | 11 | 6.12 | 68.2 | 76.6 |

An earlier implementation split the blit around opaque pixels. Its
covered frames averaged 199.4 ms on BIOS and 231.8 ms on UEFI, so
those rectangle commands were removed. The retained inline writes
still cost time. Uncovered direct frames averaged approximately
10.2 ms and 15.4 ms respectively. The previous release composed
covered frames on a different path, so these timings do not establish
a speedup over that release.

All 758 workspace library tests passed with 15 ignored. Coverage
includes a clipped glyph, exact black and white runs, rejected masks
and short packets, the maximum lighting state with a checkerboard
cursor, and out-of-order completion of two draws. The packet checks
caught a bottom-edge error during development. Both profiled guests
released two meshes and two textures. Reset and nearest matched every
reference pixel, linear matched 89,990 exactly and mipmapped matched
89,995 exactly. Every channel was within one level.

The release image `target/deados-ink-release.iso` (SHA-256
`D661FA142B8784C5A76F48F1D191403112EE711FD898665131E49FD154694AD4`)
used the same extended inputs and references as the previous release.
Both firmware paths retained the profiled pixel counts and zero full
readbacks.

| Release | Firmware | Direct | Direct under cursor | Composed | Restores | Readback MB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Previous | BIOS | 109 | 0 | 19 | 9 | 10.08 |
| Previous | UEFI | 110 | 0 | 14 | 9 | 8.28 |
| Cursor overlay | BIOS | 119 | 11 | 5 | 11 | 5.76 |
| Cursor overlay | UEFI | 120 | 11 | 5 | 12 | 6.12 |

Across the release pair, 23 fewer composed paints and five additional
restores reduced color transfers by 18 planes, or 6.48 MB (35.3%).
Desktop activity affects both counts. All 239 new direct frames retired
with one blocking draw wait on BIOS and none on UEFI. Both guests
released two meshes and two textures and shut down without a pending
frame. The profiled image passed plain VirtIO 2D, forced low-memory
failure and Basic Display on both firmware paths. As before, two
software mipmap pixels differed by more than two levels.

### Resident cursor points

On 2026-12-18, the [stationary cursor test](#direct-paints-under-a-stationary-cursor)
used the same 11 paused rotations with the pointer inside the client.
Use `--virgl-cursor-inside` with `scripts/virgl.sh --verify --virgl-profile`
for this workload. The Q35 TCG guests ran one at a time after the
builds. Mesa reported accelerated D3D12 on the GTX 1650 SUPER.
The primary metric was mean submission-to-flush latency for the
cursor-covered frames. This includes guest scheduling and host
load. It does not measure application frame rate.

Each opaque pixel now contributes one vertex to a single
[point list](https://dri.freedesktop.org/doxygen/gallium/p__defines_8h.html).
The cursor draw binds a scanout surface without depth, then restores
the viewport, depth state and private framebuffer. The vertex buffer
holds up to 441 vertices at 32 bytes each and uses a separate host
resource from registered meshes. Only the frame that owns the next
scanout blit can update it. An unchanged glyph, placement and screen
reuse the last successful upload. The driver commits the cache key
after publishing the command packet and clears it on queue restart.

| Profiled implementation | Firmware | Covered mean ms | Covered peak ms | Composed | Restores | Readback MB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Inline cursor spans | BIOS | 46.2 | 50.9 | 5 | 12 | 6.12 |
| Inline cursor spans | UEFI | 68.2 | 76.6 | 6 | 11 | 6.12 |
| Points uploaded every draw | BIOS | 16.8 | 23.3 | 0 | 10 | 3.60 |
| Points uploaded every draw | UEFI | 17.2 | 22.0 | 7 | 8 | 5.40 |
| Resident points | BIOS | 11.3 | 16.1 | 10 | 10 | 7.20 |
| Resident points | UEFI | 14.1 | 18.2 | 5 | 12 | 6.12 |
| Resident points, repeat | BIOS | 17.0 | 24.2 | 5 | 9 | 5.04 |
| Resident points, repeat | UEFI | 19.2 | 28.4 | 6 | 11 | 6.12 |

The profiled image `target/deados-glyph.iso` (SHA-256
`2B280700042A395CCA28002A662E6D8C714B1FCA759F181B9D698BE31C74B53F`)
uploaded 3,264 cursor bytes once in each guest. The first pair retired
114 and 117 direct frames. The repeat retired 122 and 115. Reusing the
points saved ten vertex uploads per guest, but its timing advantage
over uploading points every draw was within run-to-run variation.
Both versions of point rendering completed the covered draws sooner
than inline spans. Each final guest retained the published frame
across two resource requests. Handle changes still drain pending
fences and resolve a staged paint. Other desktop activity varied enough
that these measurements do not show a consistent reduction in total
color readback. Every run had zero full color and depth readbacks.

The workspace passed 760 library tests with 15 ignored. They cover
all 8,192 possible pixel centers per axis, the maximum cursor and
lighting packet, invalid masks, short packets, placement and color
changes, cache lifetime and restoration of rendering state. Both
firmware paths passed plain VirtIO 2D, forced allocation failure and
Basic Display. The software mipmap comparison retained its two pixels
outside the two-level tolerance.

The release image `target/deados-glyph-release.iso` (SHA-256
`8ABAE28E7F1030B89779369E9D9D0CCC55D7D28EFB1604234C5A45FE7B407CB1`)
passed the default VirGL sequence. The first five rotations place the
arrow six pixels inside the right edge with part of the glyph outside.
The verifier compares that border before and after the redraws and
again after moving the cursor away. The next six rotations use the
unclipped cursor. Each guest uploaded two sets of points totaling
5,408 bytes for the 11 redraws. Both retained the frame across two
resource changes and released both meshes and both images.

| Release guest | Direct | Composed | Restores | Readback MB |
| --- | ---: | ---: | ---: | ---: |
| BIOS | 121 | 5 | 9 | 5.04 |
| UEFI | 111 | 9 | 10 | 6.84 |

All 232 direct frames retired with no blocking direct wait. The
combined 11.88 MB of color transfers equaled the previous release
pair despite the extra cursor motion. Reset and nearest matched every
reference pixel, linear matched 89,990 exactly and mipmapped matched
89,995 exactly. Every channel was within one level.

### Moving the cursor over a published client

On 2026-12-18, the Q35 TCG Gears test added a pointer round trip on
each paused, rotated frame. The first arrow straddles the right edge
and the second sits inside the textured client. Each moves into the
client and returns before another application redraw. The test checks
the border, cursor damage and exact recovery of the client. The
release check also compares each channel obscured by the old glyph
with the clean frame immediately after the move. Mesa reported
accelerated D3D12 on the GTX 1650 SUPER.

The primary measure was how often dispatch had to restore the
published client for input. The [previous release](#resident-cursor-points)
recorded eight retained movements and four input barriers per guest.
Replaying the extended workload on that BIOS image gave the same
counts and passed the image checks, then failed verification because
it lacked GPU movement accounting.

The GPU now erases the old clipped box from the latest retired
color target before drawing the new points. A move can force pending
frames to retire. The synchronous move timing includes that wait,
command submission and the scanout flush. It excludes desktop
transfers outside the client. The profiled image (SHA-256
`0E55DF387B3647526C031E42953DB3787DE8F6CD33AA60FE229BFC78148F1745`)
ran the default edge sequence. The host library tests overlapped
BIOS startup. These timings describe the driver work in these runs,
without establishing an improvement in input latency or frame rate.

| Profile guest | Retained movements | Input barriers | GPU moves | Erased pixels | Mean ms | Peak ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| BIOS | 24 | 0 | 12 | 1,908 | 13.33 | 16.22 |
| UEFI | 22 | 0 | 12 | 1,908 | 13.61 | 15.37 |

Each guest uploaded 27,136 bytes of points in nine moves. All 11
covered redraws reused the resident glyph. The driver read back
3.24 MB of color under BIOS and 3.60 MB under UEFI. Other desktop
activity and composed paints also affect total readback.

The workspace passed 762 library tests with 15 ignored. They cover
both color targets, the inverted source box, entry and exit, invalid
bounds, short packets, staged paints, all four corners and refreshing
the cursor underlay on return to CPU composition.

The uninstrumented release image `target/deados-motion-release.iso`
(SHA-256 `82BA18D6E12CC77E45B5193F65329D6B2F8F4BD1952407BF18782B5B72870200`)
passed the stricter exposed-pixel check on both firmware paths.
Each retained 24 movements with zero input barriers, 12 GPU cursor
updates and 1,908 erased pixels. All 210 direct frames retired with
no blocking direct wait. Both images and both meshes were released.
No full color and depth readback occurred.

| Release guest | Direct | Composed | Restores | Color readback MB |
| --- | ---: | ---: | ---: | ---: |
| BIOS | 120 | 7 | 6 | 4.68 |
| UEFI | 90 | 6 | 5 | 3.96 |

Reset and nearest matched every reference pixel. Linear matched
89,990 exactly and mipmapped matched 89,995 exactly. Every channel
was within one level. Both firmware paths also passed plain VirtIO
2D, forced allocation failure and Basic Display on the profiled image.
The software mipmap comparison retained its two pixels outside the
two-level tolerance.

With `--virgl-cursor-inside` on the profiled image, the first BIOS
attempt timed out during built-in device enumeration before reaching
the desktop. The serial log contained no panic. The cause remains
unresolved. A retry with the same image and options passed BIOS and
UEFI. Each retained 20 movements with zero input barriers, eight GPU
moves, 1,296 erased pixels and five point uploads. The 10 BIOS and
11 UEFI covered redraws required no additional upload.

### Asynchronous cursor movement

On 2026-12-18, the Q35 TCG Gears verification added two rapid
out-and-back bursts to the [published client test](#moving-the-cursor-over-a-published-client).
Each burst sends three horizontal reports in each direction, four
milliseconds apart, then checks the entire client against its
pre-burst image. USB delivery and desktop activity can vary the
number of requests reaching the driver. An initial check of the
previous BIOS release, with both bursts starting leftward, passed
the pixel comparisons and submitted 22 synchronous updates. It lacked
the new queue counters. The final test starts the interior burst
rightward to keep it clear of the left edge.

For deterministic ordering coverage, the startup probe queues two moves
behind the last two frame slots, then three more without polling.
The five requests must produce three completed flushes, two point
uploads and two erased pixels. No cursor packet can start while either
frame is outstanding. The probe verifies the two private color targets
and clears its accounting before the desktop runs.

The profiled image (SHA-256
`296BBF260D469204E3920CA376967897D1FB73184989A0C254A2E021DCA5680F`)
ran one guest at a time. The primary metric is time in the driver
from receiving a cursor request to returning to the input handler
(`CursorMove`). The earlier implementation waited for the flush
inside that interval. The new `CursorLatency` interval starts just
after packet submission and ends when the desktop observes flush
completion. This excludes time waiting for a free packet. Separate
2D transfers outside the client can also block. These counters do
not measure input-to-display latency or application frame rate.

| Burst guest | Requests | GPU updates | Mean driver time ms | Mean submission to retirement ms | Input barriers |
| --- | ---: | ---: | ---: | ---: | ---: |
| BIOS | 21 | 17 | 0.131 | 14.37 | 1 |
| UEFI | 21 | 18 | 0.142 | 15.71 | 0 |

Neither burst run needed a blocking cursor wait. Both retired every
submitted cursor update and all 254 direct frames. All 11 covered
redraws per guest reused the resident points. Ordinary desktop
activity can still require a client restore.

The workspace passed 765 library tests with 15 ignored. They cover
two frame slots, replacement during the draw and flush stages,
cancellation, invalid completions, bounds and failed publication.

For the timing comparison, the same profiled image repeated the
previous 12-move sequence with only the new burst block omitted from
the verifier. Both guests retained 24 movements with zero input
barriers. Each retired all 12 GPU updates, erased 1,908 pixels and
uploaded 27,136 bytes of points. Neither recorded a cursor wait.

| Guest | Synchronous driver mean ms | Queued driver mean ms | Queued driver peak ms | Submission to retirement mean ms |
| --- | ---: | ---: | ---: | ---: |
| BIOS | 13.33 | 0.098 | 0.186 | 10.09 |
| UEFI | 13.61 | 0.119 | 0.211 | 13.94 |

The measured benefit is the earlier return to input processing.
The guest TSC calibration varied between runs, including 3.04 GHz
on the isolated BIOS run and 2.21 GHz on UEFI. The raw aggregate
driver counts also fell from 352 and 359 million ticks to 3.0 and
3.2 million ticks. The driver still observes the flush several milliseconds
after submission, and another frame can wait for that flush.

The release image `target/deados-asyncmove-release.iso` (SHA-256
`85E82C9DCD78C086A230BE0518EE58BF23BC0659427E47065F1D288CFF1A1772`)
passed both burst runs. BIOS submitted 18 cursor updates for 21
requests and UEFI submitted 14 for 17. All 32 updates and 251 direct
frames retired without blocking fence waits. The BIOS run had zero
input barriers and UEFI had one. Neither needed a full color and depth
readback. Both released the meshes, textures and scanout backing.

The release guests matched every reference pixel on reset and nearest,
89,990 exactly on linear and 89,995 exactly on mipmapped filtering.
All channels were within one level. The profiled build also passed
plain VirtIO 2D, forced allocation failure and Basic Display under
both firmware paths. As before, two software mipmap pixels differed
by more than two levels.

### Overlapping a frame with a cursor update

On 2026-12-18, the Q35 TCG tests used Mesa D3D12 on a GTX 1650
SUPER. The primary metric was how many registered draws the driver
could submit while a cursor packet still owned scanout. Previously
a new frame drained the cursor draw and flush first.

The cursor now uses the descriptor chain of the last published
color target. A frame can render into the other slot immediately.
Only the oldest operation can blit to scanout. If the private draw
finishes first, the cursor flush completion releases its blit. In
the opposite order, the private draw completion releases the blit.
A matching full frame can include a pending cursor destination,
saving an erase and a separate flush. It cannot cancel an outstanding
packet. The driver uses the two existing packets and color targets.

The guest startup check adds two 8 by 8 frames after the original
four-frame probe. It queues one draw before polling the cursor draw
and one after submitting the cursor flush, with opposite front slots.
Both submissions must occupy the other slot while the cursor is still
outstanding. Each frame also replaces a pending erase. All six frames
and five cursor operations must retire. The final published slot is
1, with distinct red and green samples in the private color targets.
The driver resets its counters before the desktop runs.

The previous release and the profiled image (SHA-256
`1E2E9856F5661F5EC69C3A46DD50875DFA4DA9FB2A18FFBECBC3FA6612CD4CE2`)
ran a short live Gears test with 24 alternating horizontal reports
11 ms apart. Both images recorded zero blocking cursor waits on BIOS
and UEFI. The new image passed the two forced overlaps per guest,
but the short live run recorded none. BIOS retired 168 direct frames
and 21 cursor updates. UEFI retired 163 and 21. These counts measure
queue occupancy and do not establish simultaneous hardware execution
or a frame rate improvement.

The workspace passed 767 library tests with 15 ignored. They cover
each completion order on both slots, duplicate completions, failed
publication, mismatched destinations and movement after a frame
takes over the pending glyph.

The release image `target/deados-mixed-release.iso` (SHA-256
`14FA704D60F9DA3F62C43121FB01273B3BB24458B784E63AFE89A73E11037B3A`)
passed both forced overlaps on each firmware path. The live test
sent ten sweeps of eight reports while Gears animated. It paused,
checked the cursor round trip and exposed pixels, then resumed and
exited. The counters below cover the entire Gears sequence.

| Guest | Direct frames | Cursor requests | Cursor updates | Concurrent draws | Pending moves included in frames |
| --- | ---: | ---: | ---: | ---: | ---: |
| BIOS | 160 | 103 | 78 | 0 | 0 |
| UEFI | 153 | 33 | 26 | 0 | 0 |

All 313 direct frames and 104 cursor updates retired without blocking
fence waits. BIOS recorded zero input barriers and UEFI recorded one.
Neither run needed a full color and depth readback. Reset and nearest
matched all 90,000 reference pixels. Linear matched 89,990 exactly
and mipmapped matched 89,995 exactly. Every channel was within one
level. Both firmware paths also passed plain VirtIO 2D, forced
allocation failure and Basic Display on the profiled image. The
software mipmap comparison retained its two pixels outside the
two-level tolerance.

### Timer-driven frame submission

Use the [VirGL timing profile](#virgl-timing-profile) to measure where a
timer-driven client spends the interval between consecutive registered
draw submissions. The profile follows the process and window selected
by a successful direct paint. It ignores startup draws and discards
incomplete sequences, key-driven redraws, repeated timers before
invalidation, nested paints and restores. This selects continuous
direct painting. It excludes many interactive and composed frames.

Gears requests a 16 ms timer. Its timer handler checks visibility and
invalidates the window. The message loop dispatches the resulting
paint, draws the scene and calls `SwapBuffers` on a retained DC.
The actual GPU submission occurs during `EndPaint`. No client names
or requests to change animation speed enter the measurement path.

Each phase starts at the preceding boundary. The first starts at
publication of the preceding draw. The labels identify the end of
each interval.

| Phase | Observed boundary |
| --- | --- |
| Finished | Kernel finishes the previous paint and releases its snapshot |
| Receive | Owner requests the next message on its main queue |
| Timer | Kernel delivers the timer message |
| Invalidate | Kernel processes the invalidation request |
| Paint | Kernel delivers the paint message |
| Begin | Kernel starts acquiring the paint DC |
| Acquired | DC and paint snapshot are ready |
| Validated | Kernel clears the pending paint request after clip setup |
| DcLookup | First matching DC lookup, used by WGL at swap entry in Gears |
| Capture | Direct presentation passes eligibility checks for staging |
| Staged | Kernel has captured the draw inputs |
| End | Kernel matches the paint DC to the staged draw |
| Submit | Driver submits the next draw to the control queue |

The verifier checks that the phase ticks sum to the submission interval.
It counts each preceding flush once at the phase where the driver
observed retirement, or marks it outstanding at the next submission.
The retirement gap is averaged over completed predecessors. The
desktop pump runs between system calls and on scheduler turns. Its
elapsed time is a subset of the phase times, split at message delivery
if a blocked call wakes during a pass. A blocked timer here means
that a pump delivered it to a pending message read. Other messages
can be delivered between the first read and the timer.

The profile splits out three more parts of each phase. `user` runs
from the BSP's decision to resume a user thread to the next kernel
entry. It includes address space switches, any process selected on
the BSP and delays imposed by the host. `idle` covers the scheduler's
idle interval. `join` covers stopping and collecting AP work after
either kind of return. The remaining time includes other kernel work.
The verifier checks that the four parts fit in each phase.

For all direct frames, `FlushPublish` measures submission of a frame's
flush command. `FlushLatency` spans the return from that submission
through observation of its completion. Both are part of `DirectLatency`.
Queue progress depends on polling. These measurements cannot isolate
execution time on the host GPU or physical display latency.

On 2026-12-18, `target/deados-timeline.iso` (SHA-256
`AB5B4962FD71A3786682FA397761AD636399A7130EF241FA940577FBBAA803D4`)
ran the Gears check in a two-vCPU Q35 TCG guest under WSL. With
`GALLIUM_DRIVER=d3d12`, Xvfb's `glxinfo -B` reported accelerated Mesa
25.0.7 on the GeForce GTX 1650 SUPER. The table gives means in
milliseconds. The gap starts at observation of the previous flush.

| Firmware | Direct frames | Matched pairs | Submit interval | Gap | Finished to Receive | User within that phase | Pump across all phases |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| BIOS | 166 | 131 | 32.11 | 17.91 | 15.20 | 13.08 | 10.68 |
| UEFI | 167 | 134 | 40.00 | 24.44 | 19.17 | 15.41 | 13.83 |

The driver observed the previous flush between `Finished` and
`Receive` in all 265 matched pairs. No timer delivery needed to
wake a blocked read. The BSP recorded no idle time in this phase.
Stopping APs averaged 0.025 and 0.040 ms. One UEFI interval from
`Finished` to `Receive` reached 215.83 ms, so the means are sensitive
to outliers. The two firmware runs do not establish a firmware cost.

Across all 333 direct frames there were no blocking frame or cursor
waits. Flush publication averaged 0.074 and 0.080 ms. Observation
of completion after publication averaged 6.48 and 7.67 ms. Both
guests passed the forced cursor overlap, movement, pause, rotation,
texture, resume, exit and shutdown checks. Neither recorded a
concurrent draw during live motion. Reset and nearest matched all
90,000 pixels. Linear matched 89,990 exactly and mipmapped matched
89,995 exactly. Every channel was within one level.

A control used the same ISO and VirGL device with
`GALLIUM_DRIVER=llvmpipe` on the host. Xvfb reported unaccelerated
llvmpipe with LLVM 19.1.7. On BIOS the reset, nearest and linear
comparisons had 0, 3 and 1 pixels outside one level. The mipmap
comparison failed with 6,593 of 90,000 outside one level against the
same [Windows reference](gears.md#reproducing-the-checks). The
cause remains unresolved. This is separate from DeadOS SoftGL
on the VirtIO 2D path.

For timing only, a separate control omitted `--texture-references`.
It retained the reset reference, texture switches, redraws and checks
for exact scene restoration. It establishes no mipmap match. The
driver observed 144 of 145 previous flushes before the next message
request on each firmware path. The remaining one retired during the
`Paint` interval on BIOS and `Validated` on UEFI. The mean gap was
18.22 and 16.63 ms respectively. Both runs recorded one draw wait,
one flush wait and no overlapping frame draws. UEFI recorded one
draw while a cursor update was outstanding.

The workspace passed 772 library tests with 15 ignored. Five tests
cover frame pairing, owner and slot selection, interruption, blocked
delivery, BSP transitions and invalid timestamps. The verifier accepted
a synthetic valid report and rejected 13 inconsistent variants. The
profiled ISO passed plain VirtIO 2D, forced allocation failure and
Basic Display under both firmware paths. On 2D the software mipmap
scene retained two pixels outside the two-level tolerance.

The ordinary release image `target/deados-timeline-release.iso`
(SHA-256 `2872ED6A60762C357B707420742A2A800BB6F0A1EFA271DA2C60AF425DBFE86A`)
passed the same accelerated Gears and shutdown checks. BIOS retired
163 direct frames and UEFI retired 161. Both had zero blocking frame
waits and the same pixel counts as the accelerated profiling runs.
BIOS recorded one cursor wait and UEFI recorded none.

In these runs Gears supplied the next draw too late to use the second
slot for continuous frame overlap. The next measurement should
separate the work after returning from `EndPaint` from host scheduling
delays, and break down desktop device service during message dispatch.
Deeper frame queues would not have filled the measured gaps.

### Retained device frames

`deados_abi::graphics::frame` gives each process device surfaces with
color and depth, texture handles and command streams of state, clear
and triangle commands. The kernel decodes and validates a whole stream
before the backend sees it. A stream must set state before its first
triangles, because the shared device state can belong to another
process. The VirGL backend keeps every frame object in sub-context one
and leaves the fixed triangle pipeline in sub-context zero untouched.
SoftGL records filled fixed-function triangles that no list batch
takes into one process stream and releases retired texture copies
after the stream that can sample them.

Unit checks cover stream decoding and rejection, handle ownership,
VirGL state, cache and packet encoding, and in SoftGL the recorded
stream, state translation, promotion and demotion, texture retirement
order, transport failure and coexistence with list batches. The kernel
library ran 671 tests and SoftGL 119. The user workspace `win32` and
`startup` library tests did not compile, for reasons outside this change.

The guest ran the working tree on build 0.1.626 under QEMU with KVM,
the `pc` machine, BIOS and `virtio-vga-gl` at 1024 by 768. SDL used a
private Xvfb display and Mesa D3D12 on WSL. ioquake3 1.36 started with
`+set cl_renderer opengl1 +set r_fullscreen 0 +set cg_drawFPS 1 +map q3dm1`.
The map, sky, lightmaps, translucent console, weapon and HUD rendered
correctly. Walking, turning and firing changed the view and ammunition.
The counter showed 30 to 40 frames per second. The earlier software
check used the OpenGL 2 renderer, so it is not a direct comparison.
`/quit` exited with status 0 and this summary:

```text
Device frames presents=1229 submits=1229 triangles=5240110 clears=1208
reads=1229 promotions=1 demotions=0 textures=326 failed=false
```

Each present submitted one stream and read color back once. The
kernel reported no frame resources left at process exit. On the same
ISO, `sh scripts/virgl.sh --verify` passed with BIOS and UEFI. Gears kept
the list transport: 167 and 160 direct presents, no buffered draws and
two geometry and image handles, all released.

No Windows reference was captured for this scene. Only the VirGL
backend exists. Each swap still reads back the whole color plane and
presents it through GDI. x86 WGL does not use device frames.

### Intel retained frames in the Linux lab, 2026-12-19

The Intel backend was developed on an HP EliteBook 8460p with Intel HD
Graphics 3000 (8086:0126, revision 09, subsystem 103c:161c) under a
Gentoo live system with Linux 7.2.5. The lab program in
`scripts/intel_frame` compiles the kernel's frame decoder, Gen6 encoder
and backend sources unchanged and compares each scene with SoftGL's CPU
rasterizer. It runs either through i915 execbuffers or, with i915
unbound, through the kernel backend itself on BAR0 and pinned pages.

The first encoder wrote render targets with SEND. Overlapping triangles
then showed 2×2 and 4×2 blocks of an earlier primitive's color, and the
pattern changed between runs. Mesa crocus emitted `sendc` for the same
message in a captured batch. With SENDC, 12 of 12 runs produced
identical images with 80 pixel shader threads.

| Scene | Pixels beyond tolerance | Tolerance | Worst |
| --- | ---: | ---: | ---: |
| Depth | 1 | 3 | 72 |
| Textured | 109 (0.22%) | 32 | 39 |
| Blending | 0 | 3 | 2 |
| States | 0 | 3 | 1 |

Both paths gave these results. The depth pixel lies on a triangle
intersection. The textured differences follow the GPU's LOD choice per
2×2 subspan.

For the direct path, the display manager and user session were stopped,
the framebuffer console was unbound and i915 was unbound. The device
stayed in D0 with PCI command 0x0007. The backend put its ring at GGTT
0x18002000 and its status page at 0x18001000. A per-pixel check compares
the depth plane, read through the Y-tile and swizzle code, with the color
plane after a diagonal triangle:

| ARB_MODE bit 4 | TILECTL bit 0 | Swizzled reader | Unswizzled reader |
| ---: | ---: | ---: | ---: |
| 1 | 1 | 0 | 64 |
| 0 | 1 | 64 | 0 |
| 0 | 0 | 64 | 0 |
| 1 | 0 | 0 | 64 |

Values are mismatched pixels of 3,072. i915 had left ARB_MODE 0x10 and
TILECTL 0x1. Once the backend programmed ARB_MODE from its own setting,
both settings gave no mismatches from either starting value.

Before starting the backend, the lab planted a disabled ring with start
0x10000000, head and tail 0x40 and status page 0x10001000, standing in
for the tile renderer. After each of 200 frames it parked the ring and
read the four registers back unchanged, with ring control zero.

The benchmark drew 1,000 opaque and 1,000 blended textured quads per
frame at 1024×768 and read color back each frame. Over 200 frames:

| Path | Frames per second | Submit total | Read total | Park total |
| --- | ---: | ---: | ---: | ---: |
| i915 execbuffer | 50.6 | | | |
| Direct | 71.5 | 12.4 ms | 1.96 s | |
| Direct, parked each frame | 72.3 | 14.6 ms | 1.95 s | 1.96 ms |

Submit covers decoding, encoding and queuing. Read includes the wait for
the engine and the copy. Swizzled depth ran at 71.3 frames per second.
The kernel library ran 683 tests with 15 ignored, including a register
model for parking and resuming.

On the same tree, `sh scripts/virgl.sh --verify` passed with BIOS and
UEFI. Under VirGL, ioquake3 with the OpenGL 1 renderer made 961 frame
presents with no demotions and exited with status 0.

The EliteBook then booted a private ISO of this tree with ioquake3 at
`C:\ioquake3` from a Ventoy USB stick. The game was started with
`+set cl_renderer opengl1 +set r_fullscreen 0 +set cg_drawFPS 1 +map q3dm1`.
The operator reported about 60 frames per second facing a wall and 20
to 30 during play, and found the game playable. The tile path had run the same game at 1 to 2.
The frame backend starts only after the copy probe passes, so the copy
engine found its guarded regions below 384 MiB. Sound played but was
distorted. The boot log was not captured.

### Intel frame presents in the Linux lab, 2026-12-19

The same EliteBook ran `intel-frame-lab --direct present 200` with i915
unbound. The lab mapped a 1366×768 linear plane with a 5,504-byte pitch
at GTT 256 MiB, standing in for the panel plane below the backend's
range, and filled it with 0x5a. Each case cleared a surface, drew a
vertex-color gradient and a linearly filtered, repeating textured
triangle, presented it with no wait between the draws and the present,
then compared bytes with the color plane read back afterwards:

| Surface | Position | Distinct colors | Client pixels differing | Copy pixels differing | Bytes changed outside |
| --- | --- | ---: | ---: | ---: | ---: |
| 640×480 | 13, 7 | 138,145 | 0 | 0 | 0 |
| 333×251 | 1, 1 | 75,626 | 0 | 0 | 0 |
| 64×48 | 1302, 720 | 3,072 | 0 | 0 | 0 |
| 1366×768 | 0, 0 | 253,968 | 0 | 0 | 0 |

The outside count covers every byte of the plane, including the row
padding past 1366 pixels. The same run drew 200 frames of that scene at
1366×768 per mode; each loop waited only for a free batch:

| Mode | Milliseconds per frame |
| --- | ---: |
| Draws only | 6.75 |
| Draws and a present (panel and private copy) | 12.84 |
| Draws and a color read | 7.67 |

The engine was the bottleneck: each full-panel copy cost about 3 ms. The
GT ran at 650 MHz: RPSTAT1 reported 13 × 50 MHz, and RP_STATE_CAP
0x000d0d1a gave a 1300 MHz limit with 650 MHz as both RP1 and RPn.
Writing 26 × 50 MHz to RPNSWREQ alone, with RP control zero, left the
frequency at 650 MHz and the timings unchanged.

The kernel library ran 684 tests with 15 ignored, among them a register
model check that invalid presents are refused before anything is placed
or queued. SoftGL ran 120 tests, among them direct, busy and unsupported
presents against a recording transport.

On the same tree, `sh scripts/virgl.sh --verify` passed with BIOS and
UEFI. Under VirGL, ioquake3 with the OpenGL 1 renderer turned mouse
look through SetCursorPos, made 634 frame presents, all read back after
the first refused present (`direct=0`), with no demotions, and exited
with status 0.

The EliteBook then booted a private ISO of this tree with the same
ioquake3 command as above. The operator reported up to 100 frames per
second facing some walls, against about 60 with readback presents, and
about 25 in large open areas, unchanged from before. The boot log was
not captured, so the share of frames the engine presented is unknown.

### Direct3D 9 frames under VirGL, 2026-12-19

A build of this tree booted under QEMU/KVM with VirtIO VGA GL, 3,072 MiB
and two vCPUs. DxDiag's benchmark ran every row without an error, so the
Direct3D 9 back-buffer lock checks passed after device draws. The
process frame counters rose by 62 submits, 62 promotions and 62 color
reads for each Direct3D 9 row, with no demotions and `failed=false`.
VirGL reports PRESENT unsupported, so each present read color back. On
this host Direct3D 9 measured 67.6 frames per second and D3D9 indexed
71.9, against 66.7 for OpenGL in the same run. SoftGL ran 120 tests.

The EliteBook then booted an ISO of this tree. The operator's DxDiag
benchmark showed Direct3D 9 at 3,193.8 frames per second (median
0.308 ms) and D3D9 indexed at 3,921.0, against 26.0 and 26.1 with the
tile path, with no tile readbacks and no rejections. OpenGL measured
2,064.4. Direct3D 10, 10.1 and 11 and the GL 2.0 and 3.0 rows stayed
on the tile path at 20 to 27 frames per second.

### Frames in x86 processes, 2026-12-19

The x86 runtime now installs the same frame transport for WGL drawables
and Direct3D 9 back buffers. A private image of this tree with Warcraft
III 1.27b booted under QEMU/KVM with VirtIO VGA GL, 3,072 MiB and two
vCPUs. `war3.exe -window -opengl` reached the main menu. When Alt+F4
closed it, the process reported `presents=143 direct=0 submits=285
triangles=1661085 textures=72 demotions=0 failed=false` and exited with
status 0. No x86 process had reported frame statistics before, because
none had a device. The menu buttons still draw black without labels, as
the December 17 audit recorded before frames existed. In the same guest,
`war3.exe -window` drew the Direct3D 9 menu with its labeled buttons and
exited with status 0. Both the x64 and x86 builds of the Win32 provider
type-check without errors.

The EliteBook then booted the same image. The operator reported that
`war3.exe -window -opengl`, which had run at under one frame per second
with the CPU path, ran much faster. No frame rate was recorded.

### Direct3D 9 textures on frames, 2026-12-19

Textured Direct3D 9 draws can now use device frames, and the shared
sampler word carries a mip LOD bias in sixteenths. Intel encodes it in
SAMPLER_STATE DW0 bits 13:3 as S4.6, as Mesa's `gen60.xml` declares; VirGL
passes it as the sampler object's float bias. VirGL sampler objects now
use the same bounded cache as blend and depth state, because a 16-bit
sampler word no longer fits a fixed bitset. The kernel decoder test
accepts a negative bias and rejects a fourth mip mode and bits above the
bias. All 178 kernel graphics tests passed.

Under QEMU VirGL the dxdiag benchmark reported Direct3D 9 at 65.5 FPS and
indexed Direct3D 9 at 71.4 FPS with `demotions=0`, matching the previous
run. Those rows draw no textures. A temporary probe in Warcraft III's
Direct3D 9 menu found two blockers in turn: a mip LOD bias of about −0.5,
now supported, and vertex fog. With fog-free draws admitted, the first
menu texture uploaded (`textures=1`), but its draw still fell back
because its fog factors are below one. No textured draw has yet been
seen on the device in a game, and frame fog remains unimplemented.

### Direct3D 9 fog on frames, 2026-12-19

The frame ABI gained a FOG state flag and a fourteenth STATE word, an RGB8
fog color. With FOG, texture R carries the fog factor, which neither
backend's 2D sampling reads. VirGL creates a fog variant of each
fragment program that clamps the interpolated factor, blends RGB toward
fragment constant 0 and keeps alpha; the color is set with
SET_CONSTANT_BUFFER only when it changes. On Gen6 the fog kernels
compute the combine result in GRFs, because message registers cannot be
read back, and take the color as one pushed register:
3DSTATE_CONSTANT_PS buffer 0 is an offset from Dynamic State Base
Address with a length-minus-one read length (Mesa `gen60.xml`, crocus),
and the payload holds pushed constants at the dispatch start register,
before the setup data (Mesa `elk_fs` `assign_urb_setup`). The program
area grew to 16 KiB for 14 kernels. Fog colors and the VirGL LOD bias now
come from compile-time float tables rather than runtime kernel
arithmetic. New tests check the decoder's fog word, the VirGL constant
and program binding, and the Gen6 enable, disable and program
selection; all 180 kernel graphics tests passed.

In QEMU VirGL, Warcraft III 1.27b (`-window`, Direct3D 9) from the
trimmed FAT32 games disk drew its main menu on the device:
`submits=2636 triangles=44090501 textures=73 demotions=0`, with exit
status 0. The build before fog showed `triangles=0 demotions=7` for the
same menu. Screenshots of the two builds match in composition, fog color
and density; remaining differences are animation timing and the
device's perspective-correct factor. Frames are still read back for
presentation on VirGL. The Intel kernels have not yet run on the
EliteBook. Started from the full install on the laptop's exFAT copy,
Warcraft III created and released one Direct3D 9 device, closed its
window and then copied a file from D: to C: in 64 KiB reads and durable
writes, with or without the fog change; it had not reached the menu after
four and a half minutes. Each append re-read the earlier part of the file
(`disk_read` grew with the file). The trimmed copy, which reaches the
menu, lacks the full install's Movies folder, so the copy is most likely
the first-launch intro movie being extracted; this was not confirmed by
a run without that folder.

On the EliteBook (HD 3000) the fog build drew the Warcraft III menu with
a pale cyan cast and sheared, scrambled textures, while VirGL drew it
correctly. A new lab mode, `intel-frame-lab d3d9`, checks fog without and
with a texture, non-square mipmapped textures (16x8, 8x16, 64x4, 32x32,
12x6) at level 0, at half size and with a +1 LOD bias, and the same
textures with fog at factor 1, all against exact values. Through i915 the
untextured fog cases, every unfogged texture case and the pushed fog
color were already exact; textured fog was not (modulate at factor 0.25
gave `[0, 26, 229]` BGR for `[0, 64, 191]`, and all five textures were
wrong with fog). Pushing the fog color moves the STRQ setup to R9 and
R10, and the textured programs wrote interpolated S to R10-R11 before
reading R and Q, so both the fog factor and the 1/Q divide read S. The
coordinate temporaries now start at R12, after the setup data, with a
compile-time check. With that change every `d3d9` lab case was exact
through i915 and again with i915 unbound on the kernel backend
(`--direct`, INSTPM 0), and `raw` still passed. The lab helper now
emits the 14-word STATE, and the lab scenes use the current
`present_device` signature.

### GLSL triangles on frames, 2026-12-20

SoftGL now specializes the fragment program for each GLSL triangle
before recording it. A symbolic run of the program's bytecode treats
never-written registers (uniforms and literals) and varyings equal at
the three vertices as constants, folds branches, calls and array
indices on them, and tracks other values as interpolated vertex values
or as a texel channel times one. Vertex value bounds decide min, max,
clamp and comparisons. A residual of interpolated color, a texture read
times color, or color RGB with texel alpha times color alpha maps to
the COLOR, MODULATE, REPLACE_RGB or new MODULATE_ALPHA combine, and
`if (a <= k) discard;` on the result alpha maps to the alpha test.
Constant folding shares one builtin implementation with the VM. Any
other result demotes the drawable as before.

The frame ABI gained COMBINE_MODULATE_ALPHA (fragment RGB, fragment
alpha times texel alpha). On HD 3000 through i915 the new
`intel-frame-lab d3d9` case drew `[192, 128, 64, 64]` BGRA for color
`[64, 128, 192, 128]` and texel alpha 128, the expected result; the fog
and texture cases stayed exact after the fog programs moved to indexes
8-15, and `raw` passed. The 698 kernel tests and 123 SoftGL tests
passed; a new device test checks the modulate, mask and full-discard
paths and the CPU fallback for a tint above one, a partial edge fade
and a read reused through another channel.

In QEMU VirGL, DeadSync 0.6.1743 with its OpenGL 2.1 renderer drew the
loading screen entirely on the device:
`presents=190 submits=190 triangles=80028 textures=6 demotions=0`. The
progress text, missing when SoftGL drew the same screen on the CPU, now
shows. Song loading still stayed at 0 of 30 for two minutes, as it did
with the software renderer, and each VirGL present still reads color
back. The EliteBook has not run this build.
