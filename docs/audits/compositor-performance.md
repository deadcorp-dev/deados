# Phase 4 compositor performance

The baseline was the uncommitted [phase 3 image](compositor.md) on top
of `07a7925`. The [private contract](../../user/CONTRACTS.md#desktop-compositor)
describes the memory, publication and recovery rules.

## Implementation passes

| Pass since the last commit | Change |
| --- | --- |
| 14 | Skip fully hidden layers per damage rectangle, commit snapshot storage on demand, reuse an opaque base in place and copy overlays in fixed-size blocks. Preserve the wakeup deadline and damage during a sizing retry. |
| 15 | Retain only the window fields needed for composition, bound export walks to the active layers and compute the changed span once per buffered display row. Add regression tests and a [guest measurement script](../../scripts/verify_compositor.py). |

## Measurements

Debian under WSL ran one QEMU TCG guest at a time for timing, with two
vCPUs, 512 MiB RAM, Standard VGA at 1024x768, Intel HDA, no NIC and no
data disk. A temporary diagnostic build recorded 148552 input words
for 63903 output pixels during horizontal drag. It included descriptors
and overlapping layers. The timed builds had no diagnostic instrumentation.

Two runs per production image used the same QMP input sequences. CPU is
the QEMU process's user and system time as a percentage of one host core.
Latency runs used 20 horizontal moves of 10 pixels each way, checking
the Run border before injection and polling for it at the destination.
The interval includes QMP input and screen capture. It measures neither
physical refresh nor end-to-end hardware latency.

| Workload | Phase 3 | Phase 4 |
| --- | ---: | ---: |
| Five seconds idle, individual runs | 1.8%, 2.0% | 2.6%, 2.0% |
| Run, 12 type/backspace pairs | 14.4%, 15.0% | 13.4%, 13.2% |
| Drag out and back, 20 moves per direction, pooled | 13.2% | 8.9% |
| Input to captured border, median of 80 | 27.24 ms | 20.89 ms |
| Same interval, nearest-rank p95 | 34.80 ms | 28.43 ms |
| Private frame storage committed during Run | 33546240 bytes | 3276800 bytes |
| Task Manager compositor working set | 6392 KiB | 3320 KiB |

To repeat the timed workload with a longer idle interval, run
`wsl.exe -d Debian -- python3 scripts/verify_compositor.py target/deados.iso`
after building, or pass the path to a saved ISO. Build the ISO with
`scripts/image.py --trace-vm` to include the frame storage. This uses the
default desktop theme and resolution. A separate run of this script on each
image gave the following results.

| Script measurement | Phase 3 | Phase 4 |
| --- | ---: | ---: |
| 20 seconds idle | 2.2% | 2.1% |
| Typing | 14.4% | 12.2% |
| Drag out and back | 13.3% / 12.8% | 7.9% / 7.9% |
| Median of 40 moves | 26.04 ms | 20.64 ms |
| Nearest-rank p95 | 34.16 ms | 28.03 ms |

The idle samples varied and do not establish an idle improvement.
The working set comes from the Processes
tab during the isolation check and includes the executable and other
resident pages. The VM allocation records measure only the compositor's
buffer commitments. The 32 MiB address reservation stays in place. The
longer desktop exercise reached 5.625 MiB of buffer commitment and the
mode sweep reached 13.625 MiB. A larger scene can require more.

## Reproduction and compatibility

`python scripts/build.py --iso` produced SHA-256
`4F62EF8445DAFD61C725C9C3F309F1F65A29B4A425B0D5B0D823FCC3BC4800F9`.
`python scripts/pe_contract.py` verified exports, forwarders, imported
application contracts and stack policy. The workspace command
`cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc`
passed 412 tests with 15 ignored. Substituting
`--manifest-path user/Cargo.toml -p deados-dwm` for `--workspace` passed
five tests. New coverage includes opaque and partial bases, copy tails,
disjoint retries, layer retirement, padding bytes and invalidated rows.

- All 80 border transitions per image were observed. Across 20 paired
  desktop, Run and drag screenshots the only differences above the
  taskbar were blinking 1x13 carets.
- The production ISO supported Start, typing in Notepad, resize, maximize,
  restore, minimize, taskbar activation, Calculator overlap and dragging.
  Shutdown logged 440 accepted frames, two discarded frames, process
  retirement and mode restoration.
- The first close sequence sent an extra Alt+F4 and missed the Notepad
  save dialog in its capture. A diagnostic retry timed out waiting for a
  Calculator exit that had already been logged before the wait began.
  Moving the observation point before the mouse click and checking for
  exit before sending any further close key fixed the test. The next run
  captured the save prompt, clicked No, verified exit status zero and
  captured the cleared desktop. Shutdown restored the display after 421
  accepted frames and three discarded frames.
- Separate verification images used the [phase 3 probes](compositor.md).
  The isolation probe passed and an ordinary second compositor exited
  with code 5. Ending the compositor in Task Manager produced a new PID
  and a full frame. Ending the replacement left Calculator interactive.
  In the BasicDisplay stall fixture both withheld frames timed out and
  Run opened after fallback.
- The display probe swept all nine Standard VGA resolutions twice and
  returned to 1024x768 each time. Run opened after the sweep. The AMD64
  and I386 graphics probes passed, including BasicRender pixel `00259de2`,
  with no remaining allocation bytes or pins after queued work.
- The AMD64 audio probes exited with status zero and retired mappings in
  default, `s`, `p` and `r` modes.
- Winamp used a fresh temporary disk. Playback and replay through WASAPI
  produced 19, 19, 19 and 18 consecutive matching 50 ms blocks alternating
  600/1000 and 1000/600 Hz stereo. The playlist disappeared and returned.
  The process exited with status zero and retired mappings without a
  compositor restart. Some unsupported GUI operations were still declined,
  as in phase 3. This run covers the exercised interactions only.

The compatibility checks could overlap on the host. No physical adapter
or external display driver was tested. The work changes the private
software compositor and adds no public Windows graphics interfaces.

## Live window resizing on 2026-12-15

Run the diskless [guest check](../../scripts/verify_compositor.py) with
`python3 scripts/verify_compositor.py <iso> --resize --kvm`. The timing
runs used QEMU/KVM, Q35, two vCPUs, 512 MiB, Standard VGA at 1024 by 768,
xHCI USB keyboard and mouse, and no i8042. Guests ran one at a time.
The baseline was the uncommitted laptop test image on top of 546dc77.
The final release test ISO used cached unchanged resource objects and the
same Windows SDK Explorer resource as the baseline.

The test opens My Computer and injects 90 small diagonal moves each way
with 8 ms between requests. Each burst took about 1.1 seconds including
monitor round trips. It checks both window edges in a screenshot halfway
through each burst, then polls for the final edges after button release.
The separate 32-step drag waits for both borders after every input. These
are observed guest screen timings including capture and polling overhead.

| Build | Grow after release | Shrink after release | 32 live updates |
| --- | ---: | ---: | ---: |
| Laptop baseline | 6823.5 ms | 6929.7 ms | 3.031 s |
| Queue, surface copies and serial logging | 14.7 ms | 38.8 ms | 1.622 s |
| Also submit clipped solid fills by rectangle, run 1 | 17.5 ms | 16.6 ms | 1.325 s |
| Same final image, run 2 | 14.4 ms | 15.3 ms | 1.181 s |

The baseline had advanced 7 of 45 pixels at the first midpoint. Both
final runs had advanced 45. Escape restored the original window in each
run. The two optimized builds produced matching Explorer screenshots
before resizing, after growing and after closing except for the clock.
A separate OVMF guest resized Explorer on a 1366 by 768 desktop scaled to
1360 by 768. A Notepad upper-left drag retained the edited text and focus,
and the next keystroke appeared in the document.

The host regression observed the oldest pending nonclient move before the
fix. Afterward the latest unread position was observed while preserving
peeked messages, application posts and release. A second test compares
overlapping row moves against an immutable copy across pitches and base
offsets. The host workspace passed 519 library tests with 15 ignored.
Use the kernel option `trace-gui` to restore synchronous per-move and
per-paint serial traces for diagnostics. These measurements do not cover
a physical laptop.

Final ISO SHA-256
`b6b444c7adb427f3ca138bc58828e6885021cc4a1c9ea99d881d61c2bf0df742`.

## BasicDisplay at 1920 by 1200

On 2026-12-17 the previous 1920 by 1080 output limit rejected a
2,304,000-pixel damage rectangle. A QEMU UEFI guest using the previous
ISO reached the 1920 by 1200 Explorer desktop but never attached the
compositor. Direct presentation also reported no retained frame, so
even a small update requested composition of the entire desktop.

The revised limit adds 900 KiB of kernel back buffer. The DWM size test
accepts the native frame and rejects an additional row. All six DWM
library tests and 602 kernel library tests passed with 15 ignored.

On the regular 0.1.597 image, `scripts/verify_deadboot.py --wuxga`
checked the fixed firmware adapter and first 2,304,000-pixel compositor
publication on both SeaBIOS and OVMF. Gears animated, paused, stepped,
reset, resumed and closed. A separate OVMF run at 2560 by 1440 passed
the same interaction checks using direct kernel composition.

In an OVMF guest at 1920 by 1200, Run opened DxDiag, keyboard input
selected 3D Tests and a USB mouse click started Direct3D 9. Basic Render
matched both views and presented 50 frames in 5,147 ms. This is a QEMU
TCG observation. The Dell XPS has not been measured on the new image.

ISO SHA-256
`39556c0495fb24b2eb282ab460dcc8ca485675bf2443a0b45ce733138ad8fa38`.
