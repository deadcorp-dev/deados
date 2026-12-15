# Static import coverage for Chrome

The [inventory](chrome-imports.txt) records the 247 distinct AMD64 imports
missing at 3906aaa across the installed 159.0.8154.58 chrome.exe,
chrome_elf.dll and chrome.dll. It contains import names and ordinals only.
Delay imports and runtime lookups are outside the inventory. No browser
binaries are included. Resolving these imports does not establish that the
browser loads, renders a page or operates securely.

Run these checks at the repository root on the Windows build host. The last
command checks both the built exports and the exact names and ordinals
imported by the comparison executable. Either gap fails verification.

~~~powershell
python -B scripts/build.py
python -B scripts/verify_provider_imports.py --distribution Debian
python -B scripts/check_imports.py docs/audits/chrome-imports.txt --probe target/provider-probe/ct.exe --verbose
~~~

The comparison uses rust-lld, the Debian WSL MinGW resource compiler with
cpp, the [standard DeadBoot image tools](../../README.md#build) and QEMU.
The executable contains its own version resource. Windows runs it as the current user. The runner caches
its output under target/provider-probe while the executable and fixture
sources are unchanged. The runner launches the same executable from Run
on a separate verification ISO with a disposable DOSFS disk, no NIC, two
virtual CPUs, standard VGA, HDA output and 512 MiB RAM. The runner automates
the dialog, compares individual results from the guest PID, checks exit and
mapping retirement, and saves the serial log. The probe creates and deletes
a temporary file and one uniquely named volatile user key, removing both.
It does not write or delete an existing key. It changes its process environment
and submits a silent WinMM buffer on Windows. The guest-only argument adds
an HDA signal, checks MIDI delivery within the virtual cable and exercises
process-local service registration, enumeration and removal. The guest
also checks its virtual serial pair. The Windows reference
uses a private hidden console and does not send MIDI or serial data to
physical devices. A child process tests attachment and shared output.
Temporary named pipes and a directory are local to the probe.

## Comparison record

Windows reference was AMD64 build 26100.8457, non-elevated. Results describe
these specific probes on this host and the QEMU guest. Counts are cumulative
for the recorded import set. A result can cover several calls. Some results
compare properties rather than machine-dependent values such as process IDs.

| Pass | Added coverage | Linked |
| --- | --- | ---: |
| 1 | ANSI paths, environment, modules, mapping and virtual memory | 14 |
| 2 | Version resources and installed language selection | 31 |
| 3 | System queries, initialization, waits and timers | 43 |
| 4 | Socket creation, conversion, events and synchronous vector I/O | 59 |
| 5 | Narrow and wide address results and their release | 63 |
| 6 | Private heap creation, recursive locking and destruction | 67 |
| 7 | Process identity, module snapshots, live module queries and PC lookup | 77 |
| 8 | Mapped image names, vectored handlers, breakpoints and AMD64 tables | 83 |
| 9 | Number, currency, geographic and folding functions | 88 |
| 10 | Thread handles, times, saved contexts, boost policy and group affinity | 96 |
| 11 | CPU topology and multimedia timer resolution requests | 101 |
| 12 | Waveform output and capture endpoint count | 111 |
| 13 | Virtual MIDI ports, callbacks and short and long messages | 129 |
| 14 | Native registry mutation, counted strings and NT status | 138 |
| 15 | Volume discovery, final paths and object and filesystem queries | 147 |
| 16 | Process paths, cycle counts, session, DOS devices, resources and packages | 157 |
| 17 | Registered waits, startup attribute lists and default DLL directories | 164 |
| 18 | Winsock catalogue, provider path and socket duplication | 168 |
| 19 | Local namespace enumeration, service registration and lookup | 173 |
| 20 | Event-based overlapped socket results and address lookup cancellation | 175 |
| 21 | Working set queries, page locks, prefetch and discard | 180 |
| 22 | Process and thread policy, power status and product queries | 188 |
| 23 | ACPI table retrieval and counted power requests | 192 |
| 24 | Job creation, membership, limits, queries and termination | 197 |
| 25 | Certificate names, validity bounds, key usage and extensions | 202 |
| 26 | Logical and collection stores, notifications and context copying | 206 |
| 27 | RSA verification and cached key acquisition | 208 |
| 28 | Local issuer chain enumeration | 209 |
| 29 | Binary certificate and PKCS#7 queries and message ownership | 212 |
| 30 | Data and memory protection | 216 |
| 31 | Completion ports and overlapped file transfers | 223 |
| 32 | Local named pipes, transactions and cancellation | 232 |
| 33 | Serial communications and device control | 240 |
| 34 | Directory change notifications | 241 |
| 35 | Current-process memory and threads, runtime exception registration | 244 |
| 36 | Console attachment and windowed display mode | 246 |
| 37 | DirectWrite base factory and font services | 247 |

* The first comparison of preferred language lists differed in the neutral
  fallback. After correcting that list, the 59-import run matched 69 outputs.
* The 63-import run matched 72 outputs. Heap tests brought that to 78,
  including fixed-size exhaustion, growth while locked and destruction of
  a heap with a live block.
* A native module path failed comparison with GetModuleFileNameW. The
  corrected queries use the DOS projection. A breakpoint then stopped
  the test after handler removal. Allowing user INT3 through its own IDT
  gate restored dispatch and continuation. All 105 results matched at 83
  imports, including lookup in a gap and after function-table removal.
* The 88-import run matched 119 outputs, including custom digit grouping,
  rounding, insufficient capacity, composition and conflicting folding flags.

* The 96-import run matched 130 outputs, including access denial on a
  query-only thread handle and reading exit time after termination. The
  101-import run matched 139, covering core masks, group layout and paired
  timer requests.
* At 111 imports, 149 shared outputs matched. At 129, 150 matched and the
  guest passed 11 loopback MIDI checks. The host had no input MIDI device.
  Guest WAV capture showed a 48-frame period at 48 kHz on both channels,
  with output levels +1924 and -1925 after mixing. The verifier uses the
  existing HDA WAV reader for QEMU's zero length fields and checks frequency
  and channel agreement rather than requiring exact pre-mixer amplitude.
* The 138-import run matched 169 shared results. Native key tests checked
  readback via ADVAPI, access denial, deletion and rejection of stale writes.
  At 147 imports, 186 shared results matched, including drive round trips,
  enumeration end, object type and name, file system size and attributes.

* At 157 imports, 197 shared outputs matched. At 164, 209 matched, including
  unregistering a wait during a callback. At 168, 215 matched, including
  a duplicated socket retaining its peer after the source handle closed.
* At 173 imports, 217 shared outputs matched. Seven guest-only service
  checks included resizing a lookup buffer, deregistration during lookup
  and a stale handle. At 175 imports, 225 outputs matched. A pending
  receive reported incomplete before sending and returned the expected
  bytes after notification. The cancellation probe accepts either winner
  of the race with a numeric address lookup.

* The 180-import run matched 231 outputs. The kernel private paging test
  also checks locked pages under replacement pressure and atomic rejection
  of an unlock extending past committed memory. The 188-import run matched
  242 outputs, including rejection of an executable allocation after
  enabling the dynamic code restriction.
* Windows build 26100 denied same-process duplication of a power request
  with error 5. The probe verifies that the original handle remains usable.

  A desktop boot faulted while drawing the final boot log. Moving large
  object stores out of the boot stack reduced the startup frame by 296 KiB.
  Two consecutive boots then passed all 248 shared checks.
* The 197-import run matched 268 outputs. The probe starts its own two
  child processes, testing explicit job termination and last handle close.
  The Windows build required 48 bytes for basic job accounting and rejected
  a 144-byte buffer with error 24.
* The certificate runs matched 277, 289, 297, 300 and 307 outputs in order.
  The self-signed public test fixture was created with OpenSSL using an
  ephemeral RSA-2048 key, SHA-256, serial 42, CN DeadOS-Test, DNS name
  probe.invalid, digitalSignature and keyEncipherment, and both TLS EKUs.
  The private key was discarded. Windows accepted notification registration
  on ROOT and rejected it on a memory store with error 120. No Windows
  system certificate store is modified. Tests include signature corruption,
  an untrusted chain and message access after closing a store.

* At 216 imports, 320 outputs matched, including protected-data round trips,
  authentication failures and memory protection. Three library tests check
  the cryptography, including the RFC 7518 and RFC 4231 vectors.
* At 223 imports, 333 outputs matched, including FIFO completion packets,
  timeout, association, notification suppression and positioned file I/O.
  At 232 imports, 354 outputs matched. Pipe tests include both connection
  orders, a partial message, reply, cancellation packets, peer close and
  rejection of a stale client after server reuse.
* At 240 imports, 356 outputs matched. The guest additionally passed 12
  virtual serial checks, including rate readback, purge, timeout and break
  reporting. At 241 imports, 363 outputs matched, including a rename pair
  buffered between directory notification calls and a canceled watch.
* At 244 imports, 372 outputs matched. The probe used its own process for
  both the worker and memory copy. Windows accepted duplicate WER
  registration and returned 0x80070002 on removal with a mismatched context
  or a previously removed entry. No exception handler DLL was loaded.
* At 246 imports, 375 outputs matched. A child detached, attached to its
  parent, wrote one character and detached again. The parent read back
  that character. An initial DirectWrite test incorrectly assumed the
  factory and IUnknown pointers had identical addresses. The corrected
  test checks identity by querying IUnknown twice.
* All 247 imports resolve through the AMD64 provider DLLs. The comparison
  executable imports every recorded pair, including Winsock ordinals 5
  and 14. The verifier rejects cmd.exe as a negative control for probe
  import coverage.
  The final run matched all 399 shared outputs, including 24 DirectWrite
  checks. The guest also passed 12 serial, 11 MIDI and 7 service checks.
  The process exited with status zero and retired its mappings. The
  captured stereo signal passed the 1 kHz check. Rescanning the original
  images found 550 distinct static imports and no unresolved names or
  ordinals. Runtime loading and browser startup remain untested.

See the [provider limits](../../user/CONTRACTS.md) for the subset of each
interface implemented. Tests run on AMD64. The i686 providers were built
and all 1182 declared export names checked separately. No i686 guest behavior
is inferred from the AMD64 comparison.

The workspace and DWM library suites reported 421 passes, 15 ignored
tests and no failures. A separate boot of the production ISO with no disk
opened cmd.exe through Run, displayed
the output of `echo deados 247` and returned to the desktop on exit.
The serial log recorded successful process exit and mapping retirement.

## Reference contracts

Use the published Windows SDK/WDK declarations, including heapapi.h,
tlhelp32.h, psapi.h, winnt.h, winnls.h, winver.h, winsock2.h and ws2tcpip.h.
Relevant references include Microsoft documentation for
[private heaps](https://learn.microsoft.com/windows/win32/api/heapapi/nf-heapapi-heapcreate),
[module snapshots](https://learn.microsoft.com/windows/win32/api/tlhelp32/nf-tlhelp32-createtoolhelp32snapshot),
[mapped file names](https://learn.microsoft.com/windows/win32/api/psapi/nf-psapi-getmappedfilenamew),
[vectored handlers](https://learn.microsoft.com/windows/win32/api/errhandlingapi/nf-errhandlingapi-addvectoredexceptionhandler),
[dynamic function tables](https://learn.microsoft.com/windows/win32/api/winnt/nf-winnt-rtladdfunctiontable),
[number formats](https://learn.microsoft.com/windows/win32/api/winnls/ns-winnls-numberfmtw),
[completion ports](https://learn.microsoft.com/windows/win32/api/ioapiset/nf-ioapiset-createiocompletionport),
[directory notifications](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-readdirectorychangesw),
[named pipes](https://learn.microsoft.com/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew),
[communication settings](https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-dcb),
[console attachment](https://learn.microsoft.com/windows/console/attachconsole),
[exception registration](https://learn.microsoft.com/windows/win32/api/werapi/nf-werapi-werregisterruntimeexceptionmodule),
[DirectWrite factories](https://learn.microsoft.com/windows/win32/api/dwrite/nn-dwrite-idwritefactory)
and the Intel 64 and IA-32 Software Developer's Manual, volume 3A,
interrupt and exception handling and interrupt gate privilege checks.
