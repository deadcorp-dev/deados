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
| The same with 1% loss, 11 patterns | 2.9 s on average. A timeout for each loss would take 14 s. |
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

Round trips did not become shorter, and they limited the speed of this version.
A waiting socket was sampled every 10 ms at most, and an idle guest polled its
adapter 120 to 240 times a second. One 64 KiB window per 20 ms is about 3 MiB/s.
The [next section](#shorter-waits-2027-01-02) describes what changed.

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

## Shorter waits, 2027-01-02

A blocked Winsock call used to look at its stream every 10 ms, and so did the
thread that delivers events and overlapped results, and the DNS resolver. An
idle processor looked at the adapter at its next timer tick. A round trip of 64
bytes over a fast link took about 20 ms.

Now a stream or DNS query records each change that can let a program go on:

- A blocked call gives the kernel the streams and conditions that it waits for.
  Only the threads whose own condition holds wake up. They hold no lock while
  they sleep.
- One event per process wakes the thread that delivers WSAEventSelect and
  WSAAsyncSelect notifications and overlapped results. It also looks by itself
  twice a second. Nothing depends on that: with the interval raised to 214
  seconds, the loopback test on one, two and four CPUs and the adapter tests on
  the Intel 82574L gave the same results.
- A send, connect, close, DNS query or window update services the adapter at the
  end of the same system call.
- While a stream or query is open, an idle processor looks for an answer after an
  eighth of the time since the last frame. It takes at least 1 ms and at most one
  timer period.

### Library checks

In every simulated millisecond of the cases above, the tests compare the wait
conditions of both hosts before and after. If one has become true, the owner
must have been told. The simulated programs now sleep until they are told. 50,000
random operations on loopback sockets get the same check. It found that a
connect did not tell other threads of the connecting process. Of 48 faults put
into a copy of the code, each made at least one test fail.

### Loopback

A test program measures how long another thread or process waits for one byte. It
also checks events, window messages, overlapped results, completion ports,
timeouts, accepts, full queues, six readers at once, readers that are suspended
or ended, and the handle count. It ran as a 64-bit and a 32-bit program on
Windows 11 build 26300 x64, without elevation, and in guests. The older build is
commit `ced31f4`. Times are averages in milliseconds of one to three 64-bit runs.

| Wait | CPUs | Older | New |
| --- | --- | --- | --- |
| Thread in the same process (Windows: 0.28) | 1 | 2.6 | 0.08 to 0.14 |
| | 2 | 3.5 to 4.9 | 0.9 to 1.3 |
| | 4 | 8.2 to 11.1 | 1.0 to 1.1 |
| Round trip with another process (Windows: 0.49) | 1 | 13.0 | 0.17 to 0.28 |
| | 2 | 14.8 to 18.2 | 0.6 to 1.0 |
| | 4 | 20.4 to 21.0 | 0.4 to 0.9 |
| Six readers in turn (Windows: 0.16) | 1 | 5.4 | 0.09 to 0.14 |
| | 2 | 7.5 to 10.4 | 0.8 to 1.0 |
| | 4 | 13.4 to 14.8 | 0.8 to 1.6 |

The functional results matched Windows, except for one older difference.
Windows reports FD_CLOSE together with FD_READ while data is still unread.
DeadOS reports it after the data has been read.

With several processors, each socket call from another processor is forwarded to
the first one. In these nested virtual machines a plain event already takes 0.25
to 0.45 ms to wake a thread on another processor, and a socket call adds about as
much. Six messages to six readers at the same moment take 14 ms on four CPUs and
0.4 ms on one (older: 26 to 30 ms and 10 ms).

### Adapters

The peer was Linux TCP in a private network namespace, as before. Up to four
guests with two virtual CPUs each ran at the same time. The laptop reduces its
clock speed under load, which halved the rates for some seconds. A fixed
calculation on the host slowed down in the same pattern. The table leaves those
phases out, except for USB. The new Intel row comes from the build with the long
interval. One guest alone with the normal build reached 17 MiB/s.

| Adapter | Build | 3 MiB download | 1 MiB upload | 64-byte round trip |
| --- | --- | --- | --- | --- |
| RTL8139 | Older | 2.1 to 3.1 MiB/s | 2.2 to 2.5 MiB/s | 20.7 ms |
| RTL8139 | New | 7.5 to 9.0 MiB/s | 5.6 to 9.1 MiB/s | 2.0 ms |
| Intel 82574L | Older | 2.5 to 3.1 MiB/s | 2.2 to 3.0 MiB/s | 21.1 ms |
| Intel 82574L | New | 11.6 to 13.6 MiB/s | 6.7 to 13.2 MiB/s | 1.9 ms |
| USB Ethernet | New | 5.0 to 6.9 MiB/s | 3.6 to 6.5 MiB/s | 2.6 ms |

Medians of 20 to 60 attempts against a small local server, in milliseconds:

| Wait | Older | New |
| --- | --- | --- |
| One byte and its echo | 20.4 | 1.8 |
| An answer that the server sends after 30 ms | 49.7 | 33.2 |
| DNS query | 30.6 | 3.3 |
| Nonblocking connect, seen through select | 20.1 | 4.1 |
| Refused nonblocking connect, seen through select | 39.4 | 4.6 |
| Refused blocking connect | 31.1 | 3.8 |

A missing name still returns WSAHOST_NOT_FOUND, and a DNS server that does not
answer still gives WSATRY_AGAIN after 5 seconds.

The seven streams ran again over the four poor links above, and the transfers
next to raw frames on one, two and four CPUs. All data was correct, and 1,737 of
1,739 ICMP echoes were answered. An idle guest makes about 275 port accesses a
second (older: 260).

In Chrome 159 the median small request took 25 to 30 ms in four runs, and 38 to
42 ms with the older build. The eight downloads and the upload did not change
measurably.

The 13 program checks and 1,397 provider values matched the older kernel's.
The sleep, Chrome page and USB Ethernet checks passed. The compositor check had
medians of 18 to 26 ms in seven runs, and the older build was not faster.

### Ending threads

TerminateThread on a reader that sleeps in `recv` no longer affects other
threads. 240 of 240 readers were ended on two and on four CPUs while another
connection stayed in use. The older build stopped within 40, because its readers
took the lock of the provider every 10 ms. Suspending a reader could stop it in
the same way. Ending a thread while it is inside WS2_32 can still leave that lock
held: without a pause before TerminateThread, the test stopped after 120 readers
on four CPUs. Windows completed it.

### Limits

- The adapters are still polled. Their interrupts stay masked.
- Physical adapters, Wi-Fi and connections over the internet were not tested.
- A select or WSAPoll for more than 64 different streams looks every 10 ms.
