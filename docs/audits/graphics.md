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
