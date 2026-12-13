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
after building, or pass the path to a saved ISO. This uses the default
desktop theme and resolution. A separate run of this script on each image
gave the following results.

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
