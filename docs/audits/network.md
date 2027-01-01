# TCP transport checks

See [Initial networking](../HARDWARE.md#initial-networking) for the supported
profile and [Windows Sockets](../../user/CONTRACTS.md#windows-sockets) for the
API limits.

## Larger windows and segments, 2027-01-01

An adapter stream used to offer a 4 KiB receive window. It sent segments of at
most 536 bytes and waited for each one to be acknowledged. It now buffers 64 KiB
in each direction, sends as much as the peer's window and the network allow, and
uses segments of up to 1460 bytes.

The design follows RFC 9293 (TCP), RFC 5681 (congestion control), RFC 6582
(recovery from several losses), RFC 6298 (retransmission timer), RFC 3042
(limited transmit), RFC 5961 (reset validation) and RFC 1191 and RFC 2923 (path
MTU). No code was taken from another implementation.

### Library checks

Two protocol owners exchange data over a simulated link with a delay, and
optionally with loss, late and repeated frames and a smaller MTU. Every frame is
checked against the window that its receiver offered, and every byte after
delivery. The times are simulated and repeat exactly.

| Case | Result |
| --- | --- |
| 2 MiB, 20 ms round trip | 0.88 s in one direction and in both at once |
| The same with 1% loss | 2.6 s. A timeout for each loss would take 14 s. |
| 500 KB over a 1400-byte path | 0.4 s with router reports, 3.9 s without |
| 12 links with up to 9.6% loss, reordering and repetition, where the path narrows during the transfer | All data and both ends of stream correct |
| A reader that pauses for a minute, and the loss of its window update | The sender waits and then continues |

Further cases cover short writes with and without TCP_NODELAY, a silent peer,
resets at wrong positions, closing while the peer does not read, and data left
unread after both sides have closed. To check the tests, 22 faults were put into
a copy of the code one at a time. Each made at least one test fail.

### Guest checks

The guests ran on QEMU 10.0.13 with KVM under WSL 2, with an RTL8139 unless
noted otherwise. The peer was Linux TCP in a private network namespace. A test
program checked every byte. The older kernel is commit `034f7cf` and ran once per
adapter. The new one ran three times, on successive builds.

| Adapter | Kernel | 3 MiB download | 1 MiB upload | 64-byte round trip |
| --- | --- | --- | --- | --- |
| RTL8139 | Older | 164 KiB/s | 24 KiB/s | 21 ms |
| RTL8139 | New | 2,850 to 3,060 KiB/s | 2,410 to 3,490 KiB/s | 20 ms |
| Intel 82574L | Older | 184 KiB/s | 24 KiB/s | 22 ms |
| Intel 82574L | New | 3,030 to 3,180 KiB/s | 2,290 to 2,930 KiB/s | 21 ms |

On an emulated USB Ethernet adapter the new kernel reached about 1 MiB/s in both
directions with 8 MiB transfers.

Round trips did not become shorter, and they now limit the speed. A waiting
socket is sampled every 10 ms at most, and an idle guest polls its adapter 120
to 240 times a second. One 64 KiB window per 20 ms is about 3 MiB/s.

Chrome 159 loaded a page from a local HTTP server. After 15 seconds it fetched
eight 512 KiB files at once and posted 1 MiB. The page verified the files and the
server verified the upload.

| Chrome | Older | New |
| --- | --- | --- |
| Eight downloads, 4 MiB | 3.6 s | 0.77 s |
| Upload, 1 MiB | 37.3 s | 0.36 s |
| Small request, median of 40 | 37 ms | 38 ms |

Seven streams ran at the same time in another test: a peer that starts to read
after 20 seconds, a program that does, data in both directions, a close right
after the last write, a half close, a peek and nonblocking writes with WSAPoll.
Two larger transfers followed. All data was correct on these links:

| Link | Download | Upload |
| --- | --- | --- |
| 20 ms, 1% loss, 2% late, 1% repeated | 416 KiB/s | 264 KiB/s |
| 20 ms, 1400-byte path with router reports | 1,489 KiB/s | 1,601 KiB/s |
| 20 ms, 1400-byte path without reports, Intel 82574L | 603 KiB/s | 587 KiB/s |
| 80 ms, 5% loss, 5% late, 2% repeated | 60 KiB/s | 13 KiB/s |

The guest never sent data beyond the offered window and never took back a window
of its own.

Raw Ethernet frames of random sizes then ran next to TCP transfers on one, two
and four virtual CPUs. All TCP data was correct. 1,664 of 1,665 ICMP echoes
were answered. An idle guest still makes about 260 port accesses a second.

### Faults found by these checks

- The RTL8139 driver reset the adapter after a receive overflow and lost every
  frame in the ring. A 4 KiB window never filled the ring, but a 64 KiB window
  does. The driver now continues as Realtek's programming guide describes.
  Downloads next to raw frames rose from 1.2 to 3 MiB/s.
- The Intel receive ring held 32 frames, fewer than the 45 of a full window.
- A program that read the last data after both sides had closed made the guest
  announce more window. The peer had already forgotten the connection and reset
  it, so the last read could fail with WSAECONNRESET. The guest no longer
  announces a window after the end of the peer's data, and a reset after both
  ends is ignored. 240 half closes in four guests then ended correctly.
- After several timeouts the first probe of a closed window came later than the
  limit of 15 seconds for a silent peer. It now comes after 5 seconds at most.

The 13 program checks and 1,397 provider values of the
[startup profile](steam.md#after-the-fixes) matched the older kernel's, and the
compositor, sleep, Chrome page and [USB Ethernet](ehci.md#usb-ethernet) checks
passed.

### Limits

- Physical adapters, Wi-Fi and connections over the internet were not tested.
- Window scaling and SACK are not supported.
- SO_SNDBUF and SO_RCVBUF do not change the 64 KiB buffers of an adapter stream.
- Two timeouts in a row limit a stream to 536-byte segments until it closes, even
  if the cause was not the size of its packets.
