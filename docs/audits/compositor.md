# Phase 3 desktop composition verification

The starting point was the uncommitted [graphics work](graphics.md)
on top of `07a7925`. The [contract](../../user/CONTRACTS.md#desktop-compositor)
describes the private channel, display limits and failure behavior.

## Implementation passes

| Pass since the last commit | Change |
| --- | --- |
| 8 | Moved opaque desktop composition into a session process. Added a protected snapshot stream, coalesced wakeups, publication fences, cursor handling and recovery. |
| 9 | Routed the private import through the runtime provider, copied published BGRX spans directly and added guest isolation and stall probes. |
| 10 | Suppressed acquisition on an offline display and skipped redundant clears under a full opaque base. Tested partial coverage separately. |
| 11 | Excluded stopped kernel intervals from the compositor watchdog and repeated the guest checks. |
| 12 | Restricted recovery to a stopped scheduler boundary and started the compositor at above-normal priority. |
| 13 | Replaced the shared audio packet guard's retry loop with an address wait after replay hangs during the compositor workload. |

## Build and tests

The production image from `python scripts/build.py --iso` had SHA-256
`7C75F4AFD258641477B257D0CAB983ECAA5D1044B9DC2922F39CB4D8023DCFB1`.
`python scripts/pe_contract.py` verified provider exports, the compositor
import, PE subsystem and stack settings. The command
`cargo test --workspace --lib --locked --offline --target x86_64-pc-windows-msvc`
passed 410 tests with 15 ignored. The same test command with
`--manifest-path user/Cargo.toml -p deados-dwm` in place of `--workspace`
passed three tests.

The kernel checks cover clipped publication during an unfinished paint,
ownership and retirement on destruction, stale and duplicate fences,
failed copies, cursor restoration, coalescing, restart and watchdog time.
The compositor checks cover occlusion, disjoint damage, partial coverage,
truncation, invalid dimensions, excess layers and undersized output.

## Guest checks

QEMU under Debian WSL used TCG, a PC guest, two vCPUs, 512 MiB of RAM,
Standard VGA, Intel HDA and no NIC. The desktop image had no data disk.
The playback fixture used a fresh temporary disk. Verification images
had separate paths. No physical display adapter was exercised.

- The standard image started Explorer and the compositor in separate
  processes. The first accepted frame covered 786432 pixels at 1024x768.
  Keyboard and mouse input exercised Start, Run, Notepad text entry,
  resize, maximize, restore, minimize, taskbar activation, Calculator
  overlap and title-bar drag. Shutdown logged 387 accepted frames, 12
  discarded frames, process retirement and successful mode restoration.
- The [guest probe](../../user/dwm/examples/verify.rs) built as the
  `verify` example with the same linker flags as the imported programs.
  Running it as an ordinary PE checked refusal of all three channel
  operations, foreign memory and handle duplication rights and allowed
  limited query access. A separately launched `dwm.exe` exited with
  status 5. Ending the active compositor in Task Manager caused a new
  PID to present a full frame. Ending the replacement left the desktop
  responsive to Run and Calculator input.
- A separate BasicDisplay fixture on pass 12 used the probe as the boot compositor.
  Each instance acquired a frame, checked rejection of a wrong fence and
  withheld the real frame. Both timed out and released their mappings.
  Run remained interactive after fallback.
- The mode probe traversed all nine Standard VGA resolutions twice and
  restored 1024x768 after each pass. Run opened after the sweep.
- AMD64 and I386 graphics probes exercised the public calls and private
  BasicRender path. Both produced the expected foreground pixel
  `00259de2`. Exiting with queued work left zero allocation bytes and
  zero pins in each isolated run.

## Playback and recovery regression

The first playback run completed with a compositor restart during a
synchronous image load. The watchdog had charged the time spent in the
kernel while all user roots were stopped. The new accounting test
simulates a 12-second kernel interval and then five seconds of user and
idle time. Only the latter reaches the timeout.

Two subsequent replays stalled with both compositor instances timing out.
Moving recovery to the scheduler boundary and raising the session
compositor priority kept it responsive. A further replay still hung
inside the application workload. Tracing changed the timing and all
three diagnostic replays completed. The old audio guard used a yield
while competing for the same packet state. A higher-priority waiter
could keep winning dispatch. The final guard parks on contention and
wakes one waiter on release. The diagnostic logging was removed. The
tests establish recovery in the exercised runs, without isolating the
cause of every earlier hang.

- The AMD64 [audio probe](../../user/tests/modules/audio_services.rs)
  exited successfully in default, `s`, `p` and `r` modes. These cover
  concurrent clock observation, packet flow, reset and client teardown
  with native and converted sample rates.
- Two uninstrumented Winamp runs on separate temporary disks played and
  replayed the MP3, toggled the playlist twice and exited with status
  zero. Each retained its original compositor PID. WAV captures showed
  alternating 600/1000 and 1000/600 Hz stereo sections twice, with
  19/19/19/18 and 19/19/19/19 matching 50 ms blocks. As in phase 2,
  the provider still declined some unsupported GUI requests.

## Timing observations

These are QEMU samples from pass 13. The comparison uses the final
phase 2 image and the same input sequences. Other guest checks could overlap on the host. CPU is QEMU
process time divided by wall time as a percentage of one host core.

| Workload | Phase 2 | Phase 3 |
| --- | ---: | ---: |
| Five seconds idle | 1.8% | 2.4% |
| Run, 12 type/backspace pairs | 9.9% | 14.4% |
| Drag out and back, 20 moves each way | 7.9% / 7.4% | 13.8% / 13.8% |
| Mouse injection to observed frame, median | 14.46 ms | 27.18 ms |
| Same interval, p95 | 21.48 ms | 34.53 ms |

Eleven paired desktop, Run and drag captures matched above the taskbar
apart from a 1x13 blinking caret. The latency check observed the expected
border after each of 40 moves through QMP. It includes capture overhead.
A second 40-move run measured a 26.48 ms median and 34.21 ms p95.
The measurements show higher CPU use and latency on the software path.
They do not isolate individual costs.
