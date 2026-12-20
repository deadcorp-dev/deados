# DeadSync Windows x64 startup

DeadSync 0.6.1743 (GPL-3.0, not redistributed here) runs from an exFAT
data partition with its default OpenGL renderer. These checks cover
startup, song loading and Raw Input registration. Gameplay input, audio
quality and timing are unverified.

## Song loading and Raw Input, 2026-12-20

Setup: QEMU with KVM, `-cpu host`, 3 GiB, VirtIO-VGA GL, the games image
attached read-only (`snapshot=on`) on AHCI, a portable DeadSync install with
one 30-song pack. Screenshots at 60, 120 and 180 seconds after launch.

Before the changes, startup took about 200 seconds before the song scan
began. With 1 vCPU the scan thread made one file call about every 3.9 s,
which is the scheduler's aging boost for a starved thread.

A QMP sampler (`info registers -a` every 50 ms, 400 samples) showed:

- CPU1 idle in 396 of 400 samples. Application processors run user slices
  only; the BSP services every system call and page fault.
- 222 of 233 CPU0 user samples in the HeapAlloc lock loop. DeadSync falls
  back to THREAD_PRIORITY_HIGHEST when MMCSS fails, and its main thread
  spun on the process heap lock while a lower-priority owner could not run.

Changes and results on 2 vCPUs:

| Change | 120 s | 180 s |
| --- | --- | --- |
| None | song scan not started | song scan not started |
| Heap lock waits after 64 spins | songs 18/30, 0.3/s | caching artwork 2/10 |
| HDA stream serviced at most once per ms | songs 27/30, 0.7/s | compiling noteskins 1/12 |

After the heap change, `hda::Controller::progress` was 125 of 400 CPU0
samples: every scheduler turn read the stream position registers.

DeadSync's log no longer reports Raw Input keyboard or controller
registration failures. The kernel session test
`keyboard_registration_posts_packets_and_withholds_legacy_keys` covers
WM_INPUT targets, RIM_INPUTSINK, RIDEV_NOLEGACY, removal and window
destruction. A key press during gameplay was not exercised.

Remaining startup costs on CPU0: AHCI command polling, VirtIO GPU queue
publication and polling, memcpy, and the single-BSP service model.

## Application processors during system calls, 2026-12-20

Setup as above, on the build after the HDA change. Each CPU0 system call,
fault and timer tick used to stop every AP user slice, and an AP's own
system call waited for CPU0's next kernel entry.

Changes:

- File, wait, synchronization, memory, section, registry, handle and GUI
  services run while AP slices continue. Page-table edits park only the
  slices on the edited root. Other services still stop every AP.
- An AP's system call interrupts CPU0 user mode and is serviced at once.
- An AP slice keeps its CPU across CPU0 ticks for up to 20 ms while other
  work is ready.
- An idle AP polls its mailbox for 1 ms before HLT, so most launches need
  no IPI.
- A first touch of a demand-zero page parks no slice.
- HDA stream position reads are limited to one per millisecond.

Findings while measuring:

- The runtime's FindFirstFileW table had no lock. With an AP running
  during the open, two threads claimed one slot and DeadSync logged
  "could not hash song directory: The handle is invalid (os error 6)"
  for three songs. The table now takes an SRW lock.
- Before the demand-zero and polling changes, 27% of CPU0 samples in the
  first 35 seconds were IPI work, and counters showed up to 36,468 parks per
  5 seconds. The window then appeared after 60 seconds, later than before.
  After them, parks were at most 164 per 5 seconds.

Results (screenshots after launch):

| Build | vCPUs | 60 s | 120 s | 180 s |
| --- | --- | --- | --- | --- |
| Before | 2 | Loading songs | songs 27/30 | noteskins 1/12 |
| After | 2 | Loading songs | noteskins 6/12 | title menu |
| After | 4 | window shown | noteskins 9/12 | title menu |

DeadSync's log has no new warnings and the process exits with status 0.
During song loading CPU1 is still idle in most samples: CPU0 spends about
half its samples in polled AHCI commands and 14% writing per-operation
serial diagnostics. Real hardware was not run.
