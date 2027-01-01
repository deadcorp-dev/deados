# Steam bootstrapper on AMD64

## Scope and evidence

This is a local launch test of Valve's unmodified Windows bootstrapper
11.23.65.88. The SHA-256 of steam.exe was
`C97EB13C5A2A0C74AAAC61E461A588DA3BF8A703BE93735A3EFA83E71CF8AABF`.
No Valve binaries or assets are distributed. No sign-in, user profile,
game library, saved configuration or host Steam process was used.

For the later client display tests and their isolation requirements, see
[Visible Steam login form](#visible-steam-login-form),
[Login form without the occlusion option](#login-form-without-the-occlusion-option)
and [Login form with the browser sandbox](#login-form-with-the-browser-sandbox).

The initial guest rejected KERNEL32.ConvertThreadToFiber with error 127.
After extending the shared providers, inspection against the generated
PE exports resolved 314 normal imports and 33 delay imports, including
WSOCK32 ordinals 1141 and 1142. The companion crashhandler64.dll had
176 normal imports. This checks availability only. Optional dynamic lookup
of SetThreadDpiAwarenessContext still fails.

The next observed failures were a drive-directory update, creation of a
non-inheritable event with a null DACL, socket extension discovery and
construction of the update window. The common controls request combined
the standard and progress classes. The font request was Tahoma at -12
with OUT_OUTLINE_PRECIS and CLEARTYPE_QUALITY. After these changes the
updater created its window and four controls and entered installation
verification. Steam reported insufficient disk space on the initial boot
volume. Its error message used MB_TOPMOST, which the previous MessageBoxW
rejected.

## Reproducing the API checks

Use a fresh private directory and the Windows SDK x64 tools. From the
repository root in a developer PowerShell session run

```powershell
$tree = (New-Item -ItemType Directory "target/desktop-startup-$([guid]::NewGuid())").FullName
python -B -c "import sys; sys.path.insert(0,'scripts'); from pathlib import Path; from verify_gl import compile_fixture; p=Path(sys.argv[1]); (p/'probe.dat').write_bytes(b'preserve'); compile_fixture(p,'user/tests/modules/desktop_startup.rs','probe.exe')" $tree
mt.exe -nologo -manifest user/tests/modules/desktop_startup.manifest "-outputresource:$tree/probe.exe;#1"
& "$tree/probe.exe"
$LASTEXITCODE
```

Embed the manifest before either run. The Windows reference without the
version 6 common-controls dependency failed the mixed registration check
(exit 43). Steam itself requests version 6. DeadOS currently exposes one
set of built-in control classes.

On Windows 11 build 26100 AMD64, non-elevated, and on the DeadOS AMD64
desktop the same probe exited 0. Each check exits at its own failure
code. The probe covers

- NTDLL stack capture, fiber conversion, switching, deletion and conversion back
- DISPLAY capabilities and DC release, module enumeration and truncated names
- failed transacted move and delete with null and invalid-handle sentinels,
  checking that the source remains and the destination is absent
- event auto-reset with an explicit null DACL and drive-directory updates
- ANSI socket creation, ordinal and GUID lookups, bad GUIDs and short output
  buffers, event completion, context update, byte transfer over loopback
  and disconnection
- outline font creation and deletion, repeated control registration, setting
  and reading a progress position, and destroying the child and parent
- GetDiskFreeSpaceExW for ordinary and extended directory paths and
  ERROR_DIRECTORY for a regular file

A separate Windows observation with the arbitrary transaction value
`0x76543210` returned 6714. DeadOS has no transaction manager and
returns ERROR_NOT_SUPPORTED for non-sentinel handles. Neither transacted
API falls back to changing files outside a transaction.

## Guest setup

Build the kernel and both provider sets. Use a new private ISO with
`scripts/image.py`, `--fixture-tree` pointing to the probe directory,
`--fixture-writable probe.dat` and a separate output path. Boot the
desktop with two virtual CPUs, 3 GiB RAM, standard VGA, xHCI input
and no network adapter. Launch `C:\probe.exe` through Run.

For the optional application check, use a fresh disposable 512 MiB FAT32
USB image with a Steam directory containing only steam.exe, crashhandler64.dll,
public/steambootstrapper_english.txt and the public steam_tray, steam_updating
and steam_offline ICO files from the same installation. Create an empty
logs/bootstrap_log.txt. Enable the guest's experimental USB FAT32 write
option with only this virtual disk attached. Launch `D:\Steam\steam.exe`
through Run. Inspect the guest's serial output, screen and updater log.
Read the image on the host only after QEMU exits.

## Results and limitations

Both the default and extended spelling of the same directory returned
the same volume capacity in the reference probe. On the first writable
FAT32 run Steam passed `\\?\D:\Steam\` to GetDiskFreeSpaceExW. The
provider had truncated the prefix to three characters before the volume
lookup. This produced a false space error on the 512 MiB disk. With
the corrected drive lookup Steam proceeded to the update manifest.

In the disconnected guest the updater reported HTTP error 0, then
displayed a centered, readable Steam fatal error dialog asking for a
network connection. Enter dismissed OK and returned to the desktop.
The bootstrapper logged a worker-thread termination assertion during
shutdown and exited with status -2. The guest retired the process mappings.
The main update window was created but remained hidden in this run.

With an RTL8139 on QEMU user networking the guest obtained a DHCP
lease. The updater attempted to fetch the steam_client_win64 manifest
and again displayed its network error. Enter dismissed the dialog.
A separate diagnostic run traced these calls on the same TCP socket
after a successful bind and switch to nonblocking mode.

| Call | Observed result |
| --- | --- |
| WSAIoctl with SIO_KEEPALIVE_VALS | WSAEOPNOTSUPP (10045) |
| setsockopt with SO_KEEPALIVE | WSAENOPROTOOPT (10042) |
| connect | WSAEOPNOTSUPP (10045) |

At the time of this run, bind reserved a loopback endpoint and the adapter
TCP path rejected an already bound socket. The updater used ordinary
connect. WinHttpDetectAutoProxyConfigUrl was also unavailable.

Both AMD64 and I386 provider builds passed the PE contract check. The
application and desktop probe runs used AMD64 only. The Windows-hosted
workspace library suite passed 906 tests with 18 ignored.

## Installed client and ANSI provider checks

The follow-up used the same executable with a two-CPU AMD64 guest, 4 GiB
of RAM, standard VGA, xHCI input and an RTL8139 adapter on QEMU user
networking. A separate bootstrapper run after the socket bind change
showed a DNS reply and TCP data in both directions on port 443. Steam
still reported error 10045 while setting socket options. The exchange
does not establish a successful TLS handshake or HTTP response.

For a private reproduction, stage only the 6,630 program files listed
in the local installed manifest, preserving relative paths under
`Steam`. Check their sizes against the manifest. Include the two package
files `steam_client_win64.installed` and `steam_client_win64.manifest`
under `Steam/package` and an empty `Steam/logs/bootstrap_log.txt`.
Preserve the manifest's empty directories too. In this installation the
two missing from a files-only copy were `Steam/public/html` and
`Steam/resource/streaming_client`.
Keep accounts, configuration, libraries and pending updates out of the
fixture. Use a new private ISO and a new primary IDE data image.

```text
python scripts/storage_image.py --files 320 NEW-DATA.raw
python scripts/image.py . --fixture-tree TREE --output NEW-IMAGE.iso --fixture-nt-build 26100 \
  --fixture-writable-dir Steam --fixture-writable-dir Steam/logs \
  --fixture-writable-dir Steam/public/html --fixture-writable-dir Steam/resource/streaming_client \
  --fixture-writable-dir Steam/package --fixture-writable Steam/logs/bootstrap_log.txt \
  --fixture-writable Steam/package/steam_client_win64.installed \
  --fixture-writable Steam/package/steam_client_win64.manifest
```

Launch `C:\Steam\steam.exe` through Run. The 30-record disk produced
the 250 MB free-space warning. With 320 records the updater reached
the package directory write check. New children use DOSFS and retain the
1 MiB per-file limit. Existing boot files stay immutable unless separately
selected for RAM copies. A separate guest wrote and flushed a file in
a selected nested directory, observed a one-slot decrease in free space
and could not delete a bundled file. A second boot recovered the new
file's contents and deleted it.

On the original profile Steam rejected the local manifest on both C: and writable FAT32.
A separate AMD64 read probe checked all 514,792 bytes, using 4 KiB
ReadFile requests and a one-byte lookahead followed by a relative seek
at two split CRLF pairs. Windows and DeadOS returned the same byte count
and CRC-32 (`972958b0`). The updater logged `http error 0`, two user
exceptions during error handling and exit status 1. In a separate
diagnostic run CertGetCertificateChain rejected a 96-byte parameter
block with flags 0x48000001 and three requested usages. DeadOS returned
ERROR_NOT_SUPPORTED. There is no evidence of a trusted HTTPS session.

Build `user/tests/modules/ansi_startup.rs` with the same compile_fixture
helper as above, as `probe.exe` in a fresh directory without an icon file
or embedded manifest. The same probe exited 0 on non-elevated Windows 11
build 26100 AMD64 and on the DeadOS AMD64 desktop. It checks snapshot
sizes, cursor and exhaustion, live module names, DLL directory changes,
job handle lifetime, US key translation, missing-file icon queries, a
UTF-16 indirect dialog title, same-thread notification and modal teardown.
Before the icon fix DeadOS exited at check 21. The Windows reference
returned zero when counting icons in a missing file and UINT_MAX when
extracting one, both with error 2.

## Installed client UI startup

The client made a version comparison against NT 10 build 22000. In a
separate run with the boot registry set to NT 10 build 26100, Steam read
the local manifest and requested the two missing directories. With those
present it logged `Verification complete` after its quick file size check.
The fixture switch changes the private SOFTWARE hive, including the build
used by the guest version APIs. It leaves the provider file versions and
the normal boot profile unchanged. The client and manifests are unchanged.

The next failures in order were an unresolved DisplayConfigSetDeviceInfo
in SteamUI.dll, Wow64RevertWow64FsRedirection in bin/vgui2_s.dll and
RegDisablePredefinedCache in steamwebhelper.exe. Steam loaded SteamUI,
SDL, its filesystem, VGUI and chromehtml after the provider changes.
The Vulkan GPU topology query exited with -2 on this VGA guest. Steam
continued and started a web helper with libcef.dll. Ordinary import checks
also covered steamclient64.dll. An exported function may still return an
unsupported-operation error at runtime.

Build `user/tests/modules/ui_providers.rs` with the same compile_fixture
helper as `ansi_startup.rs`. This AMD64 probe exited 0 on Windows 11 build
26100 without elevation and on DeadOS. It checks empty raw input, timer
creation and cancellation, the version.dll unload record, SHA-256 size
and short-buffer handling, interface identifiers and rows, a transparent
copy between disjoint areas of a BI_RGB DIB, a small popup, thread
times, underlined text and named dispatcher object access. The first
Windows run failed check 43. The high byte of a copied
pixel was cleared on that Windows build, including with separate memory
DCs. A color-key match retained all four destination bytes.

The 64 by 24 captioned popup had a zero-height client on Windows. The
kernel regression test initially failed with Geometry and passed after
the popup sizing change, including resizing through zero. Both provider
architectures passed the PE checks at that stage.

The client used Tahoma with lfUnderline set to 2. On build 26100
GetObject returned 2 and GetTextMetrics returned 255 in tmUnderlined.
The same probe checks both fields, renders underlined spaces into a DIB
and restores the previous DC selections. The guest no longer reported
the failed font requests. Its access violation in tier0_s64.dll persisted.

The first webhelper.txt reported error 50 while creating the shared
stream mutex. The dispatcher had refused security attributes with an
explicit non-null DACL. The probe creates an event with an empty ACL,
signals and waits on its initial handle, and verifies that changing the
caller's descriptor does not grant another open or create by name.
After final close a mutex with a null DACL can reuse the name and a
second handle can open it. All these checks passed on both systems.

The next launch created the shared stream, mutex and foreground events.
The helper reached the wait for a signal. A private kernel trace showed
the main client's failing worker received a thread attach notification
for tier0_s64.dll. No thread creation or dynamic TLS service errors
were logged. The two observed faults were reads at 0x38 and 0x18 in
that DLL. The public exports nearest the fault PCs were OnFrameCompleted
and ExitScope. Image-relative stack candidates included MarkFrame.
These observations do not establish the cause of the null reads.

In the web helper a separate fault in libcef.dll read address 4 after
GetNamedSecurityInfoW and the descriptor component queries. The probe now
queries its executable's DACL, checks the borrowed pointer and first ACE,
and releases the enclosing descriptor. On the Windows test volume this
passed. The previous DeadOS file policy returned a present null DACL and
the probe exited at check 93. A null DACL is legal. The explicit SYSTEM
grant is a policy of this single-account guest. Windows file DACLs vary
by object. The kernel test checks maximum allowed access on read-only media,
rejection of writes there and refusal of a different principal.

After the file policy change the probe exited 0 on both systems. The
web helper reached "Starting message loop" and remained alive for the
rest of that run. Its log reported unavailable encryption, a GPU process
launch failure, DNS configuration and proxy errors. No sign-in UI appeared.
The client still exited with status 1. Its failing worker was named
"IOCP Thread 0". The last calls on that thread were repeated
GetQueuedCompletionStatusEx waits with WAIT_TIMEOUT. A private runtime
trace recorded Sleep requests totaling 1,467 ms over 7,458 ms in that run.
This motivated using the kernel port wait for non-alertable batch dequeues.

The extended AMD64 probe exited 0 on both systems for an empty batch with
a finite timeout, a delayed packet posted by a second thread, a two-packet
batch in queue order and closure of the thread and port handles.

On the regular build, three fresh 4 GiB KVM guests with 1, 2 and 4 vCPUs,
standard VGA, xHCI input, IDE data and RTL8139 networking reproduced the
same main client fault at tier0_s64.dll + 0x1b0c6 reading address 0x38.
The client exited with status 1 and the kernel reported its mappings
retired. The helper logged a wait for the foreground signal. The 1-vCPU
run logged additional Tahoma creation errors after the exception. There
is no evidence those requests caused it. No client reached sign-in.

Two further two-CPU runs used `-cef-disable-gpu` and `-bigpicture`
separately. The bootstrapper logged both arguments and explicitly
selected the gamepad UI for Big Picture. Both exited at the same RVA.
The former recorded vector 14 and the latter vector 13. The latter
does not identify a faulting data address. The wait and thread traces
do not establish a Win32 contract violation that explains this crash.

`python -B scripts/build.py` completed with AMD64 and I386 provider
checks. The Windows-host workspace library tests reported 1,086 passed
and 18 ignored. Guest coverage above is AMD64 only. These tests do
not cover authentication, store access, downloads or games.

## Private memory and startup timing

On the installed AMD64 fixture, a diagnostic build recorded failed
MEM_RESET requests for one or two pages in the main client. The
requests used PAGE_READWRITE. The worker named `IOCP Thread 0` had
successful allocations and repeated empty 500 ms completion waits.

Build `user/tests/modules/mem_reset.rs` with the compile_fixture helper
as above. This test exited 0 on non-elevated Windows 11 build 26100
AMD64. DeadOS initially exited at check 4 and passed after the change.
Both systems also passed the extended native address and size checks.
The probe covers inward rounding to whole pages, neighboring bytes,
unchanged protection and commitment, reserved holes, reuse, invalid
flags, short and out-of-bounds ranges, and release. It makes no
assumption about the contents of successfully reset pages.

Fresh KVM guests with one CPU and 4 GiB or four CPUs and 6 GiB
used the regular providers. The kernel no longer reported unsupported
resets during client startup. In both runs Steam verified its installation,
started the helper, then faulted at tier0_s64.dll + 0x1b0c6 while reading
0x38. It exited with status 1.
The workspace library tests reported 1,091 passed and 18 ignored.

Three private runtime experiments varied scheduling or timing. Scaling
the performance counter and frequency to 10 MHz did not change the
fault. Delaying the thread that launched a child let the main client
open and map the helper's shared section. The same fault followed.
Pausing the first batch completion wait let the main thread reach
a dialog titled Steam Error. The taskbar showed the title, but the
window was only 6 by 25 pixels. The text passed to USER32 reported
that the Steam registry path was not writable. Once the receiver
resumed, the same instruction faulted again. None of those diagnostic
changes are in the runtime.

The Win32 registry calls returned error 5 for creating
`Software\Valve\Steam` under both HKCU and HKLM and for creating its
`ActiveProcess` subkey under HKCU. Two fresh guests with regular
providers used a small test process to create an empty volatile HKCU
key before launching Steam. One created the parent only, the other
created the nested path. Both setup processes exited 0. Both clients
still faulted at the same offset and exited 1. Both web helpers
logged entry into and exit from the message loop. The machine hive
remained read-only. These checks do not establish that the registry
warning caused the worker fault. No sign-in screen appeared.

## Startup dialog placement

The installed AMD64 client requested a 324 by 134 popup and three child
moves with SWP_NOZORDER alone. USER32 rejected all four calls. The popup
retained its 6 by 25 template dimensions. After allowing the moves,
the registry warning initially showed only one clipped line. The static
control had forced DT_SINGLELINE even for ordinary left-aligned text.

Build `user/tests/modules/hidden_placement.rs` with compile_fixture as
above. The initial AMD64 probe exited 0 on non-elevated Windows 11 build
26100 and 4 on DeadOS. After the placement change both exited 0. The
hidden popup became active and focused on its own queue without becoming
the foreground window. Positioning the child preserved focus. The probe
checks the two rectangles, parent client coordinates, visibility, releasing
focus, destruction and ERROR_INVALID_WINDOW_HANDLE for a stale child.

The next popup used HWND_TOP with flags 0x653. In an intermediate
diagnostic run each show delivered WM_WINDOWPOSCHANGED again. The
client repeated its request in response and exhausted the stack.
On build 26100 the three identical requests delivered one notification.
The extended probe first exited 29 on DeadOS. After checking whether the
window actually moved in its Z-order band, the probe including a nested
repeat from the callback exited 0 on Windows and DeadOS. The kernel test
also checks the order of two windows, focus, ownership and teardown.
The placement_services probe without the optional interactive argument
returned 0 on both systems.

In fresh single-CPU KVM guests with 4 GiB, the private runtime delayed
the first completion receiver to observe the main thread. The full
registry warning and both buttons were visible. Enter and a separate
mouse click on Ignore dismissed the warning in different runs. The
client reported OpenSCManager failure and drew its own Steam Service
Error popup with Install Service and Cancel. A click on Cancel did not
produce a confirmed dismissal before the receiver resumed. The main
client then faulted at tier0_s64.dll + 0x1b0c6 reading 0x38. The helper
logged GPU process launch error 49 and shutdown after repeated restarts.
No service installation or registry repair was attempted.

A fresh guest with the regular build verified the installation and
started the web helper. The same main client fault preceded the dialogs
and the client exited 1. No scheduling delay or client-specific behavior
is part of the changes. The workspace library run reported 1,092 passed
and 18 ignored. The build checked AMD64 and I386 providers. Guest tests
covered AMD64 only.

## Adapter queries and the next startup stage

A private launch with `-cef-disable-gpu` and a longer first completion
wait reached the same service prompt. After Cancel and Alt+F4 the
client destroyed the popup and loaded steamclient64.dll. The helper
confirmed that it disabled GPU acceleration. It still logged repeated
GPU process launch error 49 and quit its message loop. The network
utility and main client both reported GetAdaptersAddresses error 50.
The main client used AF_UNSPEC and GAA_FLAG_INCLUDE_PREFIX. The helper
also used 15,000-byte buffers with flags 0, 0x0f, 0x27 and 0x2e.

The AMD64 `user/tests/modules/adapter_addresses.rs` probe requires a
connected IPv4 adapter. On non-elevated Windows 11 build 26100 it
returned 0. The first DeadOS run stopped at the sizing call with
exit 2. The extended probe with the observed flags and AF_INET returned
0 on both systems after marshaling the network snapshot. Checks include
short buffers, bounds, list termination, unicast and prefix lengths,
optional addresses, a trailing guard and freeing the caller buffer.
Build 26100 returned a friendly name even with GAA_FLAG_SKIP_FRIENDLY_NAME.
The probe only requires one when requested. DeadOS follows the documented
skip flag. The ABI declarations use SDK 10.0.26100.0 iptypes.h.

With the updated regular providers the main client started the helper
and again exited 1 at tier0_s64.dll + 0x1b0c6. The exception was vector
13 in this run, so there is no faulting data address to report.

In the final delayed run, both helper processes succeeded on adapter
queries. Steam's main client received ERROR_BUFFER_OVERFLOW and a
required size of 3,936 bytes for its initial query, then success on
the second call. The adapter assertion disappeared. The earlier failed
CreateFileMapping call persisted. The 1,024-byte pagefile mapping
Steam3Master_SharedMemFile used descriptor control 0x8014 (self-relative
with DACL and SACL present). The section provider rejects this descriptor
with STATUS_NOT_SUPPORTED. Its access checks are unchanged. This run
ended with a read at 0x878 at tier0_s64.dll + 0x2a26 and exit 1.

A separate delayed run before the adapter change also reported a
completion port association failure, socket option error 10042 and a
stalled engine loop. These experiments do not establish which failure
causes the regular startup exception. No run displayed sign-in.

## Shared client objects and restricted helper tokens

The installed AMD64 client requested a 1,024-byte pagefile mapping with
a self-relative revision 1 descriptor. A private provider trace showed no
owner or group, a 28-byte SACL with one untrusted no-write-up label, and
a 48-byte DACL with two GENERIC_ALL allow entries. The trace recorded
the ACE types, flags and masks without collecting account identifiers.

Build the probes with the compile_fixture helper above. The Windows
reference was Windows 11 build 26100 AMD64, non-elevated, medium
integrity. Each DeadOS comparison ran in a fresh single-CPU KVM guest
with 4 GiB, standard VGA, xHCI input, RTL8139 networking and a disposable
IDE data disk.

- The initial AMD64 section_label probe exited 0 on Windows and 1 on
  DeadOS with STATUS_NOT_SUPPORTED. Capturing the descriptor allowed
  creation, but the first read open failed at check 3. The desktop token
  lacked the Everyone group. After adding that enabled group the extended
  mapping probe exited 0 on both systems. It covers shared views, read-only
  and deny-before-allow policies, caller data mutation, duplicate creation,
  final close and name reuse.
- In the delayed client run the section create and map both succeeded.
  Steam then reported error 50 creating Steam3Master_SharedMemLock.
  Adding the event to the probe returned 0 on Windows and 12 on DeadOS.
  After sharing capture and integrity checks with dispatcher objects, the
  probe passed creation, signaling, timed waits, access denial and close.
- Chromium 126.0.6478.183 reported GPU launch error 49. In a separate
  trace CreateRestrictedToken succeeded. Four SetEntriesInAclW edits
  produced three ordinary grants including OWNER RIGHTS with READ_CONTROL.
  SetTokenInformation for TokenDefaultDacl returned error 50. The AMD64
  owner_rights probe exited 0 on Windows and 1 on DeadOS before the fix.
  It checks the explicit owner grant, suppression of implicit READ_CONTROL
  and WRITE_DAC, and copying the default ACL into a private token derived
  from the caller. The extended probe uses READ_CONTROL for the token ACL.

The final section_label and owner_rights probes each returned 0 for
AMD64 and I386 callers on both systems. A DeadOS-only limit check also
rejected 12 unsupported or malformed descriptors. These included unsupported
policy bits, invalid component offsets, overlapping ACLs, a non-label
SACL entry, the wrong SID authority, an oversized DACL and a truncated
ACE list. Subsequent opens all returned ERROR_FILE_NOT_FOUND. The
workspace library run passed 1,094 tests with 18 ignored. The normal
build completed AMD64 and I386 provider checks.

The regular client exited 1 in fresh 1-vCPU, 4 GiB and 4-vCPU, 6 GiB
guests. The fault remained at tier0_s64.dll + 0x1b0c6. The first run
read 0x38 and the second reported vector 13 without a data address.
In a separate diagnostic guest with the first completion receiver
delayed and GPU acceleration disabled, both token default ACL calls
and DuplicateTokenEx succeeded. The GPU launch error changed to 18
(process creation). After the service popup closed, the main client
loaded steamclient64.dll. The completion receiver resumed and faulted
at the same address before the client exited. The mapping still
succeeded on the main thread during that interval.

## Child process creation policy

A diagnostic launch with default graphics settings confirmed success
for the section and two event creations with control 0x8014. Steam
reported socket option error 10042, then faulted at tier0_s64.dll +
0x1a9ea reading 0x8. The trace does not establish a causal link.
The helper attempted CreateProcessAsUserW with extended startup
attributes and creation flags 0x8040c. Validation of the four-byte
PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY returned error 50. An
ordinary child with an explicit handle list started successfully.

The AMD64 child_policy probe on non-elevated Windows 11 build 26100
returned 0. The first DeadOS run exited 150 at the initial creation
attempt (100 plus ERROR_NOT_SUPPORTED). The probe starts two copies
of itself, first with PROCESS_CREATION_CHILD_PROCESS_RESTRICTED and
then with policy zero. Each child queries ProcessChildProcessPolicy and
attempts to launch a grandchild. The first receives
ERROR_CHILD_PROCESS_BLOCKED (367) and no process or thread handles.
The second waits for the grandchild to exit successfully. The parent
waits for each child and closes both handles.

After the kernel change both AMD64 and I386 probes returned 0 on both
systems. The DeadOS kernel logged error 367 for the restricted child.
The final workspace library run passed 1,095 tests with 18 ignored.
The full build completed both provider checks.

A further guest with the default DeadOS build number stopped at an
online update error. OK closed the message. With the NT build 26100
fixture the regular client again exited 1 after the read at 0x38.
A private timing run with default graphics settings confirmed a value
of 1 for the child policy. The helper supplied an explicit handle list
and a job attribute after that. GPU launch still failed with code 18.
Ignore and Cancel dismissed the registry and service dialogs in this
run. The mapping and both events succeeded. The client logged completion
port association assertions and socket option error 10042, then faulted
at tier0_s64.dll + 0x1a9ea reading 0x8. The trace did not establish
the cause of either client exception. No run displayed sign-in.

## Standard handles in extended startup information

A provider trace located the next rejection after attribute validation.
The helper passed flags 0x180 (STARTF_FORCEOFFFEEDBACK and
STARTF_USESTDHANDLES). The provider could not find a standard handle in
the explicit object transfer list. Chromium 126 uses INVALID_HANDLE_VALUE
for the input stream in this path. Windows copies the standard stream
values into the child startup data.

The extended child_policy probe passes an invalid input and a single
inheritable event as both output and error. The child checks the input
through GetStartupInfoW and GetStdHandle and signals the event. The
parent verifies that the event is signaled and closes its handle.
On non-elevated Windows 11 build 26100 AMD64 this returned 0. DeadOS
initially exited 106 (100 plus ERROR_INVALID_HANDLE).

After preserving INVALID_HANDLE_VALUE at the child's pointer width,
the extended probe returned 0 for AMD64 and I386 callers on both
systems. The restricted child received error 367, the unrestricted
child waited for its grandchild and the event transfer and close checks
passed. The normal build completed both provider checks. The workspace
library run passed 1,095 tests with 18 ignored and no failures.

In the private diagnostic run Chromium supplied INVALID_HANDLE_VALUE
for all three streams. The child policy, handle list and job list passed
provider validation. The kernel returned ERROR_ACCESS_DENIED (5) for
restricted launches both with and without a named desktop. An ordinary
utility child started successfully. Chromium still reported GPU launch
error 18. The trace did not identify which access check denied creation.
The final regular single-CPU run with the NT build 26100 fixture faulted
at tier0_s64.dll + 0x1b0c6 reading 0x38 (vector 14). Steam exited 1
before displaying sign-in.

## Executable access and restricted startup

A private kernel trace on the NT build 26100 fixture identified both
helper denials at the initial executable open. Job admission and primary
token selection succeeded. The two filtered tokens had five restricting
SIDs and one restricting SID respectively. The second token also had a
deny-only user SID. Neither passed the volume DACL.

The spawn_image_access probe uses an executable without an allowance
for S-1-0-0. On Windows 11 build 26100 AMD64, non-elevated and at medium
integrity, both AMD64 and I386 callers returned 0. The first AMD64
DeadOS run exited 1005 when creating the suspended child (1000 plus
ERROR_ACCESS_DENIED). After separating the creating thread's executable
open from the child's startup check, the extended probe exited 0 on both
architectures in separate single-CPU KVM guests with 4 GiB, standard
VGA, xHCI input, RTL8139 networking and disposable IDE data. Each run
checked the following outcomes against the same Windows probe.

- The control child with privileges removed could read the image and
  exited 0.
- A primary token restricted to S-1-0-0 allowed creation with and
  without CREATE_SUSPENDED. Both children exited STATUS_ACCESS_DENIED.
- Assigning that restriction to the suspended initial thread also led
  to STATUS_ACCESS_DENIED after resume.
- When the creator impersonated that restriction, opening the image and
  creating a child failed immediately with ERROR_ACCESS_DENIED. No child
  handles were returned. The image opened again after RevertToSelf.
- The parent waited for each admitted child and closed all handles.

The Windows exit codes are observations on this build. They do not
identify a specific dependency or loader step in Windows. In a separate
AMD64 experiment assigning a less restrictive thread token to a child
restricted to S-1-0-0 produced STATUS_BAD_IMPERSONATION_LEVEL on Windows.
That combination remains unresolved.

The regular kernel build and the workspace library tests passed (1,096
passed, 18 ignored). With the unmodified client, the regular guest
created a restricted child. It then rejected a 4,096-byte executable
and writable startup allocation with STATUS_NOT_SUPPORTED. The helper
reported a breakpoint and exited. The main client had already faulted
at tier0_s64.dll + 0x1b0c6 reading 0x38 and exited 1. No sign-in UI
appeared.

Two private checks isolated the earlier client fault. Delaying thread
exit by eight seconds still faulted before teardown at the same offset
reading 0x148. The completion receiver had set both of its observed
dynamic TLS slots. Changing the base for unhinted AMD64 private
reservations in a separate guest also reproduced the fault at that
offset reading 0x38. The last service on that thread was a completion
port dequeue. These observations do not identify the cause. The
diagnostic changes were confined to private builds.

## Socket completion ports

A delayed diagnostic client reported a failed completion port association
in completionportmanager_win32.cpp. CreateIoCompletionPort handled file
and channel handles but could not resolve a Winsock endpoint. Before the
change, socket_port returned 0 on non-elevated Windows 11 build 26100
AMD64 at medium integrity and 1006 on DeadOS (1000 plus
ERROR_INVALID_HANDLE). The probe sends IPv4 UDP datagrams over loopback
and checks delivery before and after the receive is submitted. The
extended test covers the original completion key on a duplicated port,
rejection of a second association, event notification, low-bit
suppression, empty queue timeout and cancellation after closesocket.
It also creates and closes 132 socket and port pairs to exercise
reference retirement. A final receive is cancelled by WSACleanup.

On Windows the final cleanup also posted a cancellation packet.
A separate AMD64 check with both a port and an event observed the event
signaled on this build despite the documented WSACleanup behavior.
The portable test uses no event for that case.

The extended probe returned 0 for AMD64 and I386 callers on both
systems. The Windows reference and the two fresh DeadOS guests used
the same profiles as spawn_image_access. The normal build checked
both sets of providers and the workspace library run passed 1,096 tests
with 18 ignored.

In a private timing run on the NT build 26100 fixture, the first
completion receiver waited while the main thread advanced. Clicking
Ignore on the registry warning and Cancel on the service prompt closed
both dialogs. The client loaded steamclient64.dll. All 17 observed socket
associations succeeded. There were 16 requests for port delivery without
an event. The previous completion port association assertion disappeared.
The trace does not show whether Steam consumed those packets. The client
reported socket option error 10042, then faulted at vstdlib_s64.dll +
0x5530 reading 0x68 and exited 1. No causal link was established.

In the regular single-CPU guest the main process still exited 1 at
tier0_s64.dll + 0x1b0c6 reading 0x38. The web helper again encountered
the unsupported executable and writable startup allocation and then a
breakpoint. Neither run showed sign-in. No client files were modified,
no service was installed and the diagnostic timing changes are absent
from the regular build.

## Thread exit status and browser startup

The regular single-CPU AMD64 guest reproduced the tier0_s64.dll fault
and process exit 1. In a separate provider trace the completion worker
stored a pointer to a 488-byte allocation in dynamic TLS slot 27.
Another thread opened the worker with THREAD_QUERY_INFORMATION.
GetExitCodeThread failed with STATUS_ACCESS_DENIED and that thread
immediately freed the allocation. The worker was still running. Its
slot pointed to the same address, now a four-byte allocation, before
the read fault at 0x38.

The documented query accepts either THREAD_QUERY_INFORMATION or
THREAD_QUERY_LIMITED_INFORMATION. DeadOS had required the limited
bit alone. The thread_exit probe opens separate handles with those
rights and a third with only SYNCHRONIZE. It checks STILL_ACTIVE
while suspended, resumes the worker, closes the original handle,
waits and checks the retained return value 0x12345678. Both status
checks through the wait-only handle must preserve the output and fail
with ERROR_ACCESS_DENIED. The probe also checks a closed handle and
the current-thread pseudo-handle.

On non-elevated Windows 11 build 26100 AMD64 at medium integrity the
AMD64 and I386 probes returned 0. Both initially returned 4 on DeadOS
at the full query check. Sharing the kernel's thread query access check
gave 0 on AMD64 and 14 on I386. After sign-extending the I386
pseudo-handle both returned 0. Each guest used one KVM CPU, 4 GiB,
standard VGA, xHCI input, RTL8139 and fresh IDE storage.

In the NT build 26100 fixture the same worker query now reported 259.
With the regular build and no timing changes, clicking Ignore on the
registry warning and Cancel on the service prompt let the main client
load steamclient64.dll and request a type 12 browser. SteamUI retried
creation while the main process remained alive. No service was installed.

The web helper hit a breakpoint at steamwebhelper.exe + 0x54741.
Steam's debug.log recorded a fatal check for thunk_base in
interception.cc at line 381. Each time, the guest had rejected a
4 KiB executable, writable startup commitment in a suspended child.
Later launches also ran out of file records while opening the Chromium
profile lock. A separate four-CPU, 6 GiB guest with restricted networking
and a private copy of the fixture supplied empty writable appcache and
appcache/httpcache directories, including subdirectories 00 through ff.
Only 59 of 320 data records were in use at shutdown. The same fatal
check still occurred eight times. The desktop never showed sign-in.

## TCP buffer size and socket notification modes

A private provider trace showed the TCP SO_KEEPALIVE request succeeding.
The failing setsockopt request used SOL_SOCKET, SO_SNDBUF and zero,
returning WSAENOPROTOOPT (10042). The separate assertion at
completionportmanager_win32.cpp line 72 followed a failure of
SetFileCompletionNotificationModes with FILE_SKIP_SET_EVENT_ON_HANDLE.
The endpoint was already associated with a completion port, but the
provider passed its socket identity to a file handle lookup.

On the same Windows reference, socket_send_buffer set and queried zero
before and after connect, checked listener inheritance, transferred
three bytes over TCP loopback and restored a positive buffer size.
The extended socket_port probe set mode 2 on an associated UDP socket,
then modes 1 and 2 in succession. It checked explicit event delivery,
low-bit suppression, suppression of packets for immediate success,
pending delivery, cancellation and setting mode 2 before association.
Both returned 0 for AMD64 and I386. The initial AMD64 DeadOS results
were 3 for the zero buffer and 26 for mode 2. After rebuilding, each
probe returned 0 in separate AMD64 and I386 guest runs with the profile
used for thread_exit. These loopback checks do not establish remote TCP
timing or acknowledgement behavior.

The existing socket_keepalive probe also returned 0 on both systems
for both architectures. It checked option width, listener inheritance,
changes on connected streams, invalid lengths and UDP rejection.
The regular build and workspace library run passed (1,097 passed,
18 ignored).

The repeat launch with the regular build, no client flags and the
precreated cache directories loaded steamclient64.dll. The completion
notification assertion and error 10042 disappeared. The default socket
option assertion now reported 10045. The helper still failed its
thunk_base check and the desktop did not show a login window.

## Browser child creation in an isolated guest

For diagnosis only, a disposable guest with QEMU restricted networking
and an empty profile used Steam's -no-cef-sandbox, -cef-disable-gpu and
-cef-disable-hang-timeouts options. The helper command line confirmed
that Chromium's sandbox was disabled in that guest. This is unsuitable
for browsing or entering credentials. No client, host or OS defaults
were changed. Later builds
[run with the sandbox](#login-form-with-the-browser-sandbox).

The helper got past its previous breakpoint but reported four failed
GPU process launches with Chromium result 63 and quit its message loop.
A separate private trace with the first two options showed CreateProcessW
returning ERROR_NOT_SUPPORTED during extended startup validation. The
16-byte PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY contained the two
64-bit values 0 and 0x20000000. Windows SDK 10.0.26100.0 WinBase.h
defines the latter as
PROCESS_CREATION_MITIGATION_POLICY2_CET_USER_SHADOW_STACKS_ALWAYS_OFF.
DeadOS does not provision user shadow stacks. The provider now accepts
that explicit state and reports the inactive policy. Enabling shadow
stacks or requesting strict mode still fails.

The extended child_policy probe combines this attribute with an
inherited event and both settings of the child process restriction.
Creation initially failed on AMD64 DeadOS with exit 150 (100 plus
ERROR_NOT_SUPPORTED). Both children now start, report the enable bit
clear and signal the inherited event. Only the unrestricted child can
start a grandchild. The final probe also compares queries through
full and limited process query handles with the pseudo-handle and
checks access denial and unchanged output with SYNCHRONIZE alone.
Both query grants worked on Windows build 26100 even though Microsoft
documents PROCESS_QUERY_INFORMATION. The final AMD64 and I386 probes
returned 0 on both systems with the thread_exit profiles.

## Browser and client communication

With the regular build and the same isolated launch options, the GPU,
NetworkService and StorageService processes all started. The GPU process
loaded vk_swiftshader.dll. Both utility children logged
ChildThreadImpl::EnsureConnected and exited with status 0. The helper
started another utility process. The client loaded steamclient64.dll,
but steamui_html.txt only reported the initial helper launch.

One four-CPU run exhausted the shared page table while creating
SteamChrome client streams. Each 26,214,416-byte section needs 6,401
page records. The twentieth request found 2,558 free and returned
STATUS_INSUFFICIENT_RESOURCES. The helper reported a failed mapping
and a BCreatedStream assertion at chrome_ipc_server.cpp line 196.
In another run a private provider trace showed the client repeatedly
opening the same master stream and creating new 8,208-byte reply
sections with different names. The first five reply names had already
changed before the helper opened the sixth. It then created two large
sections, one in each direction. This run also stalled with capacity
remaining.

A separate AMD64 test held 24 anonymous sections of that size at
once, wrote their first and last bytes, checked a second view after
closing each handle, unmapped the aliases and verified the retained
views. It then unmapped the originals and repeated the cycle.
Windows build 26100 at medium integrity passed. The regular one-CPU
guest failed creating section 21. A private kernel with 262,144 shared
records and a 16 MiB boot stack completed both cycles and had no live
section objects or backings at the start of the second cycle. In a
ten-minute four-CPU Steam run this kernel only reached three large
sections. The service dialog remained visible after Cancel input.
Neither capacity nor boot stack size was changed in the regular build.

## Shared section first access and browser startup

In a two-CPU run, 2,078 of 2,704 QEMU CPU 0 samples over about
110 seconds fell in the kernel's ATA PIO write_words routine.
Subsequent timing experiments used a private kernel that routed the
fresh 320-file data volume to a dedicated legacy virtio-blk device
on its own I/O thread. No ATA disk was attached. This routing is
specific to the experiment. The tests kept the same DOSFS limits,
restricted network and isolated browser launch options described above.

On four CPUs with that disk the client created reply channel 22066
at 80,933 ms. The helper opened it at 81,299 ms and created the server
section at 81,336 ms. At 81,567 ms the client had already switched to
channel 7130. The helper created the client section at 82,121 ms.
Repeated attempts still exhausted the shared page records. The client
logged an IPC timeout and restarted the helper.

The regular kernel now batches first access to sequential pages of
anonymous shared sections within the existing commitment. The
shared_sequence fixture checks a 6,401-page view in each direction,
including an existing page written through an alias, handle closure,
the partial last page, copy-on-write isolation and unmapping. AMD64
and I386 passed on Windows build 26100 at medium integrity. On a
one-CPU AMD64 guest the forward and reverse passes took 489 and
138 ms before batching and 121 and 14 ms afterward. Both runs
exited 0. Times are observations from individual runs.
The I386 fixture also exited 0 on the updated guest.

With the private storage route and a 64-page batch, the four-CPU
client opened both large sections on its first attempt. The helper
reported BrowserReady for type 12, the hidden JavaScript context.
A separate one-CPU trial with eight-page batches loaded local scripts
from steamloopback.host. Both reached Unexpected Transport Error
0x3008. The transport log recorded the origin https://steamloopback.host,
a loopback TCP connection request and "Connection rejected" on each
retry. Continue Anyway and OK led back to the error. Neither the
hidden browser nor the error dialog is a visible sign-in form.

## TCP keep-alive control

A private provider trace identified WSAIoctl 0x98000004 with 12 input
bytes and no output buffer at the remaining net.cpp line 2401
assertion (WSAEOPNOTSUPP). The 10.0.26100.0 SDK mstcpip.h declares
SIO_KEEPALIVE_VALS and tcp_keepalive. The documentation describes
nonzero onoff as enabled. The AMD64 and I386 socket_keepalive tests
on Windows build 26100 at medium integrity observed that passing 2
disabled the option. Both returned 0. Other checks cover the zero
byte count on failure, short input (WSAEFAULT), UDP rejection,
listener inheritance, timing readback and disable followed by
SO_KEEPALIVE enable. The original AMD64 guest failed at check 27
with the byte count unchanged.

Both guest architectures exited 0 after the change. The adapter test
advances a simulated clock across a 12,345 ms idle period, a 4,567 ms
probe interval, a reply that restarts the idle timer and ten missed
probes. The one-CPU Steam repeat with the private storage route and
regular providers reached BrowserReady and loaded sp.js. The socket
option assertion disappeared. The same loopback connection rejection
and 0x3008 dialog remained.

## Local TCP connection ownership

A trace of the IP Helper provider in a one-CPU repeat recorded 20
GetExtendedTcpTable calls from the client during connection retries.
All used AF_INET, TCP_TABLE_OWNER_PID_CONNECTIONS, no sorting and
zero reserved. DeadOS returned ERROR_NOT_SUPPORTED for every call.

The tcp_owner probe creates a loopback listener, connects a client,
accepts it and checks the caller's own rows in all three IPv4 PID
classes. It checks TCP state, port byte order, address ordering,
the byte count, a short buffer left untouched and listener removal
while the connected pair is still open. On Windows build 26100 at
medium integrity both AMD64 and I386 returned 0. Successful queries
reported four bytes for the count, 24 per row and eight more bytes,
consistent with SIZEOF_TCPTABLE_OWNER_PID in the SDK. Size estimates
on insufficient buffer could include extra space on Windows. DeadOS
reports the space needed by the current snapshot. The original AMD64
guest exited 10 at the null-buffer size query.

After implementing the snapshot, both AMD64 and I386 probes exited 0
in fresh one-CPU guests with the regular build. Kernel tests check
different process owners before and after accept, half-close, process
exit and adapter connection establishment. The workspace library run
passed 1,099 tests with 18 ignored. The regular build completed for
both provider architectures.

On the private virtio-blk route, the same one-CPU Steam fixture then
connected both clientdll and steamUI on their first attempts.
webhelper_js.txt reported both connections ready, WebUITransportStore
connected, LoginStore initialized and OnLoginUsersChanged with an
empty list. No 0x3008 dialog appeared. steamui_html.txt reported one
desired window but only the hidden type 12 browser had a creation
response. No sign-in window was visible two minutes after connection.
The disk contained 320 records out of 320. Chromium reported
FILE_ERROR_NO_SPACE in disk_data_allocator.cc, followed by a failed
temporary index write. The background updater separately reported
insufficient free space for a 250 MB update.

A separate guest with the regular kernel, fresh 320-record IDE disk
and the same diagnostic client options loaded steamclient64.dll
after Ignore and Cancel. It had 175 records in use at shutdown.
Over approximately 13 minutes steamui_html.txt only reported the
helper launch. The later browser and transport results so far require
the faster experimental storage route in these tests.

A private 640-record virtio-blk test volume with the same 1 MiB
per-file limit used 323 records. Both local WebSockets connected,
LoginStore initialized and the last JavaScript entry was again
OnLoginUsersChanged. Three minutes later the desktop still had no
sign-in form. The updater passed its free space check, then failed
to download a manifest with the network restricted. The temporary
index error disappeared. One Chromium disk allocator write still
reported FILE_ERROR_NO_SPACE. The kernel also rejected two distinct
4 MiB file-backed sections with STATUS_INSUFFICIENT_RESOURCES while
more than 100,000 shared page records were free.

With another fresh private volume, 640 records and an 8 MiB per-file
limit, the same two 4 MiB mappings succeeded and the Chromium disk
allocator error disappeared. The test used 334 records. Neither
experimental geometry was added to the regular kernel. The last
observable startup events were unchanged. The two WebSockets were
ready by 17:09:06 guest time, the client processed one desired window
at 17:09:34 and the JavaScript log ended at OnLoginUsersChanged at
17:09:39. The desktop remained empty through 17:13:20. Only the
hidden browser was requested in steamui_html.txt. No second visible
window creation was observed by the window manager.

At this point the client initialized the login state without requesting
a visible browser. The storage and TCP fixes alone did not display a
sign-in form. No credentials were used.

## Overlapped stream sends and the login popup

On the same restricted one-CPU guest with the private 640-record
volume and 8 MiB file limit, both the desktop and gamepad launches
stopped after OnLoginUsersChanged. A private Winsock trace recorded
operation sizes and return values without copying payloads. The
client submitted a 28,852-byte write on the local connection. The
transport accepted 4,096 bytes. The helper received four 1,000-byte
reads and one 96-byte read. No more bytes followed. The provider had
completed the request after the first transport call.

The socket_stream_send probe posts a two-buffer 28,852-byte send
and a second 32,779-byte send to an IPv4 loopback socket with a zero
send buffer, completion port and notification mode 2. It drains in
1,000-byte reads and checks every byte, both completion counts,
request identities, the completion key and absence of duplicate
packets. On non-elevated Windows 11 build 26100 AMD64 at medium
integrity, both AMD64 and I386 exited 0. Both regular DeadOS guests
originally exited 10 on a short inline success. Both passed after
retaining the unsent suffix and ordering pending sends by endpoint.

The extended probe stops reading and closes the sender with a
512 KiB send still pending. On the same Windows build both architectures
reported ERROR_CONNECTION_ABORTED, STATUS_CONNECTION_ABORTED and
a nonzero partial count matching OVERLAPPED.InternalHigh. The probe
does not assume a particular prefix length. The AMD64 guest initially
exited 24 on the error check. After preserving the status and count
on final close, both unchanged Windows probes exited 0 on regular
one-CPU DeadOS guests. The existing socket_port UDP completion tests
also exited 0 on both guest architectures. The workspace library run
passed 1,099 tests with 18 ignored.

With the send fix, the private Steam trace confirmed one overlapped
WSASend with one 28,852-byte buffer, seven 4,096-byte transfers and
a final 180 bytes. The peer received the full message. The helper
logged CreatingPopup for SP DesktopLoginWindow_uid0 and BrowserReady
for handle 131073. A centered 700 by 440 window appeared with the
taskbar title "Sign in to Steam". Its client area stayed blank.
cef_log.txt logged two remote_font_face_source.cc errors in the
renderer before a vector 3 exception in that process. The popup
closed and the helper started loading its shared context again.
With the regular user runtime on the same private storage kernel,
the same popup appeared with an empty client area. The renderer
exited at the same address.

## Installed font discovery

The [WinePS4 run notes](https://github.com/iHaiDeeZ/WinePS4/blob/main/NOTES.md)
suggested checking the installed fallback families after the two
Chromium font errors. A private DirectWrite trace saw lookups for
Sans, Arial, MS UI Gothic, Microsoft Sans Serif, Segoe UI, Calibri,
Times New Roman and Courier New. The original system collection
contained only the Selawik families and Tahoma. The existing GDI
substitutions do not add families to DirectWrite.

In a separate guest an enumerable Sans family with the installed
regular and bold Selawik faces resolved at index 5. The helper
then queried the file loader for IDWriteLocalFontFileLoader 40 times.
All queries failed. The renderer received empty custom collections
and still exited. The interface identifier and vtable come from
the 10.0.26100.0 SDK dwrite.h. The system loader can resolve the
same immutable outlines under the Windows Fonts directory on the
boot volume. Custom file loaders keep their own keys and interfaces.

The dwrite_local probe checks case-insensitive lookup, missing family
outputs, localized names, weights 400 and 700, usable glyphs after
releasing parent references, and the local loader obtained from each
face. Both AMD64 and I386 passed on non-elevated Windows 11 build
26100 AMD64 at medium integrity. The reference selected Segoe UI.
An output buffer one character short returned HRESULT 0x8007007a,
cleared the first character and preserved the guard after the buffer.
The exact fit included a terminator. Both DeadOS guests initially
selected Selawik and exited 18 at the local loader query.

After adding the family and local loader, the same AMD64 and I386
probes selected Sans and returned 0 on fresh regular one-CPU guests.
An extended check opened both files by their returned paths and
compared GetLastWriteTimeFromKey against GetFileTime. It passed on
both architectures on the same Windows reference and DeadOS. The
boot volume publishes zero timestamps for these read-only files.

The next Steam guest reported both Selawik file paths and a custom
family containing both outlines. The renderer stayed alive. The
helper logged LoadEnd and WasHidden 0 for the 700 by 440 login popup
and loaded local login assets. The previous font errors disappeared.
The offline client reported a connection failure. The blank window
persisted after activation.

## Client drawing from a subprocess

The graphics process created a 700 by 440 top-down 32-bit DIB over
a shared section. Three GetDC calls by that process targeted HWND
4025, a child of the login window's browser view, owned by the helper.
All three calls failed. Passing -cef-in-process-gpu to the client in
another trial did not prevent the same failures.

The parent_client_dc probe creates a popup and child window, then
launches another instance with the child HWND. The subprocess acquires
a client DC, checks WindowFromDC, writes a pixel and releases the DC.
The parent reads the pixel after the subprocess exits. On non-elevated
Windows 11 build 26100 AMD64 at medium integrity the AMD64 and I386
probes exited 0. The regular AMD64 guest initially exited 11 at GetDC.
With a separate caller-owned common DC targeting the parent process's
child window, the same probes exited 0 in regular AMD64 and I386 runs.
Kernel tests cover owner checks, selection isolation, clipping, upload
publication, caller exit and window destruction. The workspace library
run passed 1,100 tests with 18 ignored. Later measurements showed that
Windows lets any process on the desktop draw this way. The rule, the probe
and its exit codes changed with the [browser sandbox](chrome-launch.md#browser-sandbox).

Two fresh isolated Steam runs used the experimental virtio-blk scratch
volume described above, one with call tracing and one with the regular
user runtime. Both displayed a black 700 by 440 window with a Sign in
to Steam taskbar button. In the traced run all three initial GetDC
calls succeeded. Two full-window SRCCOPY calls succeeded and one
failed while the popup was still hidden. Minimizing and restoring
through the taskbar produced two more successful copies. Clicking
inside the window did not reveal the form. No credentials were used.

## Visible Steam login form

The display test used Steam build 1794536281 in a fresh AMD64 desktop
guest with NT build 26100 selected for the fixture. The QEMU/KVM
profile had one vCPU, 4 GiB RAM, 1024 by 768 standard VGA, xHCI input
and RTL8139 with restricted user networking. The private kernel used
the first legacy virtio-blk scratch disk on a dedicated I/O thread,
640 records and an 8 MiB file limit. The regular kernel does not use
this routing or geometry. The test tree included the empty writable
appcache and httpcache directories and all 256 two-digit hex buckets.

The following command is exclusively for this offline, disposable
test with an empty profile. It disables Chromium sandboxing. Do not
use it to browse or submit credentials.

```text
C:\Steam\steam.exe -cef-disable-occlusion -no-cef-sandbox -cef-disable-hang-timeouts -cef-disable-gpu
```

Choose Ignore at the registry warning and Cancel at the service
installation prompt. No repair or service installation was performed.
In the first successful run, additional diagnostics enabled the
loopback browser debugger and traced drawing calls. The browser
helper reported --disable-backgrounding-occluded-windows. Three
initial black frames were followed by a full-color upload and smaller
updates. The desktop showed Waiting for network and then the account
name and password boxes, Remember me, Sign in, the QR panel and help
links. The QR panel changed from a spinner to a retry icon. The local
browser capture independently showed the same 700 by 440 form.

The checkbox changed from checked to unchecked and stayed unchecked
after minimizing and restoring from the taskbar. Pointing at the two
empty fields highlighted each in turn and displayed the text cursor.
No text was entered.

A second guest used the regular user runtime with the same private
storage kernel and only the four options above. The helper reported
--disable-backgrounding-occluded-windows without remote debugging.
The desktop showed the full form about 4 minutes 26 seconds after
the client started. Clicking Remember me cleared the check and
displayed its tooltip. The earlier black-window run used the same
runtime and storage profile without -cef-disable-occlusion. This
comparison identifies a working launch option. The cause is described
in [Login form without the occlusion option](#login-form-without-the-occlusion-option).
In a separate run without either the GPU or occlusion option, the helper
restarted repeatedly.

A third fresh guest repeated the four-option launch with the regular
user runtime. A local harness matched each startup dialog before
clicking, then checked the Steam wordmark and Sign in button in the
QEMU framebuffer. The captured desktop showed the full form about
7 minutes 32 seconds after client startup. The same check rejected
the earlier black window, both dialogs and Waiting for network.

The client reported a connection failure in the isolated guest.
These results do not establish authentication, online connectivity
or a successful launch with default settings.

## Login form without the occlusion option

Steam draws its windows with CEF, which contains Chromium's native window
occlusion tracker. The tracker could not observe windows correctly on
DeadOS. It classified the login window as covered and stopped its
drawing. The [Chrome audit](chrome-launch.md#window-occlusion-without-workarounds)
lists the four shared Win32 gaps, the regression probe and its Windows
reference. Steam needed no change of its own.

The test used the 64-bit client build 1797911173 with CEF 126.0.6478.183.
The SHA-256 of steam.exe was
`D6AF931B0289E8C7E818A08C8A0DBBE45C96FC945E9B89A6C13D36D1BCE0266D`.
Every run used a fresh AMD64 guest with one KVM vCPU, 4 GiB RAM, 1024 by
768 standard VGA, RTL8139 with restricted user networking and an empty
profile. No credentials were entered.

Both kernels were private copies. They mounted the first virtio-blk
scratch disk as C: with 640 records and an 8 MiB file limit, accepted the
1,024-entry queue of QEMU 10.0.13 and reserved 16 KiB instead of 4 KiB for
later static TLS modules. The regular kernel had none of these changes at
the time. Without the larger reserve this client reports error 8 when it
loads steamclient64.dll. One copy was unmodified otherwise and the other
added the Win32 fixes. The [next section](#static-tls-for-steamclient64)
covers the queue and TLS changes in the regular kernel.

This command disables Chromium sandboxing. Use it only in an offline,
disposable guest.

```text
C:\Steam\steam.exe -no-cef-sandbox -cef-disable-hang-timeouts -cef-disable-gpu
```

The startup sequence confirms the compatibility mode notice with Enter
and cancels the service installation prompt.

| Kernel | -cef-disable-occlusion | Login window |
| --- | --- | --- |
| Unmodified | No | Stayed at Waiting for network for the 17 minute run |
| Unmodified | Yes | Complete form |
| With the Win32 fixes | No | Complete form |

On the fixed kernel the form appeared within seven minutes of closing the
service prompt. The two complete forms were identical in a pixel
comparison that left out the rows containing the checkbox. In the frozen
window the same clicks and a taskbar minimize and restore changed nothing.
The CEF logs of both kernels reported
the same popup creation and visibility calls, so the page itself had
loaded in both.

On the fixed kernel, clicking Remember me cleared the check. Minimizing
from the taskbar hid the window. Restoring it redrew the form with the
box still clear, and another click set it again.

This client froze on its first frames, while build 1794536281 above stayed
black. That older build was not repeated with the fixes. The results do
not cover default launch settings, GPU composition, sign-in or online use.
The CEF sandbox is covered [below](#login-form-with-the-browser-sandbox).
With the service prompt left open, a CEF helper
stopped on breakpoint 0x80000003 on both kernels. Its cause is unknown.

## Static TLS for steamclient64

A module loaded after startup needs its static TLS block in every running
thread, at an offset that never changes. DeadOS gave each thread one page
for this, so a larger template failed with ERROR_NOT_ENOUGH_MEMORY. Each
thread now reserves address space after its first page and commits more of
it when a module needs the room. The
[TLS contract](../../user/CONTRACTS.md) lists the sizes.

The [growth probe](../../user/tests/modules/late_tls_growth.rs) starts six
threads and loads a small module, then two modules with 24,000-byte
templates. It checks every word in old and new threads, that existing blocks
stay in place, and that a freed block can be used again. The failing
LoadLibrary error is the exit status. The older
[late TLS probe](../../user/tests/modules/late_tls_services.rs) ran next to it.
Build and run the x64 growth probe from the repository root:

```powershell
$tree = (New-Item -ItemType Directory "target/late-tls-$([guid]::NewGuid())/tree").FullName
python -B -c "import sys; sys.path.insert(0,'scripts'); from pathlib import Path; from verify_gl import compile_fixture; compile_fixture(Path(sys.argv[1]),'user/tests/modules/late_tls_growth.rs','growth.exe')" $tree
$flags = '--edition','2024','--target','x86_64-pc-windows-msvc','-Cpanic=abort','-Copt-level=2'
$linker = "$(rustc --print sysroot)/lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe"
rustc @flags --crate-name deados_bindings --crate-type rlib -Cembed-bitcode=yes user/bindings/src/lib.rs -o "$tree/../libdeados_bindings.rlib"
foreach ($dll in 'late','wide','wider') {
    $cfg = @(if ($dll -ne 'late') { '--cfg','wide' })
    rustc @flags @cfg --extern "deados_bindings=$tree/../libdeados_bindings.rlib" -Clto=fat -Ccodegen-units=1 "-Clinker=$linker" -Clink-arg=/nodefaultlib -Clink-arg=/entry:DllMain --crate-type cdylib --crate-name $dll user/tests/modules/late_tls_dll.rs -o "$tree/$dll.dll"
}
& "$tree/growth.exe"
$LASTEXITCODE
```

| System | Growth, x64 and x86 | Late TLS, x64 and x86 |
| --- | --- | --- |
| Windows 11 10.0.26300.10251 AMD64, non-elevated | 0 | 0 |
| DeadOS AMD64 before the change | 8 | 0 |
| DeadOS AMD64 after the change | 0 | 0 |

The client above then started on a copy of the regular kernel with only the
DOSFS changes, which are the C: volume on the scratch disk, 640 records and
the 8 MiB file limit. The kernel log shows one TLS growth directly before
steamclient64.dll loaded. The login form was complete within five minutes
of closing the service prompt. Remember me was cleared, stayed clear after
a minimize and restore, and was set again. Parts of the form sit one pixel
lower than in the previous captures. The cause was not traced.

## Steam on the regular kernel

DOSFS volumes with [640 records and 8 MiB per file](../../boot/storage.md)
hold this client without a private kernel. The offline guest used the
regular kernel and providers, the same client files and launch options, and
an empty profile. Its C: disk came from
`python scripts/storage_image.py --files 640 NEW-DATA.raw` and was the
primary legacy IDE disk.

During the first start, C: held 326 records and a file of 7.1 MB. Both
exceed the previous limits of 320 records and 1 MiB. The sign-in window
opened after about four minutes and still showed its loading animation when
the run ended at 15 minutes. Two more starts used the same disk. Their
windows opened within about four minutes and the complete form was visible
about 12 minutes after launch. Remember me was cleared, stayed clear after
a minimize and restore, and was set again.

These starts wrote C: with programmed I/O, at
[several seconds per MiB](deadboot.md#recorded-verification-for-larger-c-volumes).
After the kernel gained [bus-master DMA](deadboot.md#recorded-verification-for-legacy-ide-dma),
one first start on a new 640-record IDE disk showed the complete form less
than six minutes after launch. The checkbox, minimize and restore steps
passed again. The private kernel above needed less than five minutes with C:
on a VirtIO disk.

## Login form with the browser sandbox

The commands above turn off the sandbox of Steam's browser helper. The
[process, token, job and drawing changes](chrome-launch.md#browser-sandbox)
made for Chrome remove that need, and Steam needed nothing else:

```text
C:\Steam\steam.exe -cef-disable-hang-timeouts -cef-disable-gpu
```

The test used the regular kernel and the client build above on a 640-record
legacy IDE disk kept from an earlier start. The guest had one KVM vCPU and
4 GiB, and its network was restricted. No credentials were entered.

| Build | Result |
| --- | --- |
| Before the change | Helper children stopped with 0x80000003 26 times in five minutes. The window stayed on its loading picture |
| After the change | Complete form within three minutes of launch |

Clicking Remember me set the check. It was still set after a minimize and
restore from the taskbar, and another click cleared it. An earlier run took
about four minutes. A run that shared the host with a compiler still showed
the loading picture at the same point, so compare times only on an idle
host.

Sign-in, online use and GPU composition remain untested. The sandbox has the
limits listed in the Chrome audit, so keep using an offline, disposable guest.

## Startup profile

The guest, client and launch options were those of the previous section. The
host ran QEMU 10.0.13 with KVM inside WSL 2 on a Core i7-1250U. Guest exits
are expensive there because virtualization is nested. One serial port access
took about 15 microseconds.

A host script read the position of the virtual CPU about 100 times a second
through the QEMU monitor. As a check, it assigned 9.9 of 10 seconds of a
user-mode loop to the right process. A first start on a new disk took 237
seconds from launch to the complete form, and the samples covered 213 of
them:

| Where the virtual CPU was | Seconds | Share |
| --- | --- | --- |
| Writing the kernel log to COM1 | 95.5 | 45% |
| Commands to the legacy IDE disk | 33.0 | 16% |
| CPUID, to find the current processor | 20.5 | 10% |
| Unmasking the timer before each return to user mode | 16.6 | 8% |
| Polling the RTL8139 adapter | 8.1 | 4% |
| Other kernel code | 30.0 | 14% |
| User mode, all processes | 8.4 | 4% |

The virtual CPU was idle for half a second. The wait is therefore kernel
overhead and not work of the client.

- The log reached 3.1 MB. Lines for each memory allocation and release made
  up 81% of it. Every boot menu entry wrote them unless the command line had
  `brief-vm`.
- C: read 634 MB and wrote 47 MB in 49,600 commands. Changing a file compares
  the whole file with its previous version on the disk, in steps of up to
  32 KiB. Each command took about 30 port accesses.
- Each system call executes CPUID twice and reads and writes the interrupt
  controller's mask. A loop of SetEvent calls took 20.9 microseconds per call.

Timed starts on copies of a used disk had no sampler. The experimental kernel
was a private copy. It checked the serial port once per eight bytes, skipped
CPUID with one processor and the mask when the timer was already enabled, and
left out the PCI check before each disk command. The last column starts at the
click that closes the service prompt.

| Pair | Kernel | Launch to form | Prompt to form |
| --- | --- | --- | --- |
| 1 | Regular | 201 s | 177 s |
| 1 | Regular with `brief-vm` | 86 s | 62 s |
| 2 | Regular with `brief-vm` | 86 s | 62 s |
| 2 | Experimental with `brief-vm` | 62 s | 41 s |
| 3 | Regular with `brief-vm` | 138 s | 103 s |
| 3 | Experimental with `brief-vm` | 95 s | 59 s |

The host's clock speed varied with its temperature, so compare only runs of
the same pair. Pairs 1 and 2 share a run. A first start with `brief-vm` took
121 seconds. On the experimental kernel a SetEvent call took 1.2 microseconds.

The experiments were timed together, not one by one. Other hosts, several
processors and physical machines were not measured. Exits cost less without
nesting. A physical COM1 at the configured 115,200 baud would need over four
minutes for a log of this size.

### After the fixes

The kernel now avoids most of these exits:

- Lines for successful allocations and releases are off. The boot option
  `trace-vm`, or `scripts/image.py --trace-vm`, turns them on. It replaces
  `brief-vm` and `--brief-vm`, which earlier entries in these audits use.
- The serial driver reads the line status once per 16 bytes when the port has
  working FIFOs, and once per byte otherwise.
- The kernel identifies a processor by its descriptor table and no longer by
  CPUID. This also holds with several processors.
- The timer line stays open after the first return to user mode.
- A disk command takes about 27 port accesses including status polls.

The PCI check before each DMA command stays. It costs two port accesses, and a
command on a controller that lost bus mastering could silently return wrong
data.

A small test program measured the following on one virtual CPU. The older
kernel ran with `brief-vm`.

| Measurement | Before | After |
| --- | --- | --- |
| SetEvent call | 21 to 25 us | 1.2 to 1.5 us |
| VirtualAlloc and VirtualFree pair | 76 us | 16 us |
| Port accesses for 20 small changes to a 4 MiB file | 142,000 to 179,000 | 72,000 to 82,000 |

With `trace-vm` an allocation and release pair still takes 3.2 to 3.5 ms. The
older kernel took 5.3 to 7.1 ms with these lines.

One Steam start per kernel was counted from launch to the complete form. Both
used the default boot command line and a copy of the same used disk.

| Launch to form | Before | After |
| --- | --- | --- |
| Guest exits | 15.0 million | 1.4 million |
| Disk commands | 35,400 | 27,000 |
| Processor time of QEMU | 318 s | 68 s |
| Elapsed time | 359 s | 78 s |
| Log size at the form | 3.1 MB | 0.5 MB |

Compilers of another project shared the host during both starts, so the two
times are approximate. The counts hardly depend on that. With little other
load a start of the new kernel took 63 seconds, 41 of them after the service
prompt. Every attempt to time the older kernel the same way was disturbed. A
first start on a new disk took 83 seconds. At about 27 port accesses per
command, the disk accounts for roughly half of the remaining exits.

These checks ran on the changed kernel:

- The provider checks gave the same 1,382 results as the older kernel. Process,
  completion port and window checks also matched, on one, two or four virtual
  CPUs.
- Threads bound to one processor always read its number, on up to eight
  virtual CPUs.
- `scripts/verify_sleep.py` passed with S0 on two virtual CPUs and with S3 on
  one and four.
- Injected disk errors led to programmed I/O or to a failed write, as before.
  The Setup check passed on the IDE channel.
- `scripts/verify_compositor.py` passed with and without `trace-vm`, and the
  local page check of `scripts/verify_chrome.py` passed.

Physical machines, serial ports without FIFOs and IDE controllers other than
QEMU's were not tested.

### Fewer disk commands

A log of every command to the IDE disk showed what the remaining 27,000 to
31,000 were for. Most came from changes that altered little or nothing. The
client maps index files of 262,512 bytes and writes their pages back with the
same contents. For each such change the kernel read all of the file's other
copy on the disk to compare it. The kernel now works as follows:

- It remembers which pages are the same in both copies of a file, and neither
  reads nor writes them again. The [storage contract](../../boot/storage.md)
  has the details.
- One flush covers a file's data and the file table. There were two before.
- The checksum of the 1.3 MB file table is derived from the sectors that
  changed.
- A DMA command sets up its registers with five fewer port accesses.

Logged starts on copies of the same used disk, from launch to the complete form.
The older kernel's start used `cache=unsafe`, which makes flushes cheap but does
not change which commands the guest sends.

| Disk commands | Before | After |
| --- | --- | --- |
| Reads | 15,853 (305 MB) | 1,552 (7 MB) |
| Writes | 10,633 | 11,253 |
| Flushes | 4,188 | 2,185 |
| Total | 30,674 | 14,990 |

More data is written than before, 48 to 53 MB instead of 34 to 36 MB, because
the first change to a file after each boot writes all of its other copy.

Four starts without the command log alternated between the kernels. The disk
image was on the host's drive with `cache=writeback`, the cache mode of the
README's commands, so each flush reached the drive.

| Pair | Kernel | Launch to form | Disk commands | Port accesses |
| --- | --- | --- | --- | --- |
| 1 | After | 72 s | 13,100 | 1.55 million |
| 1 | Before | 78 s | 27,800 | 1.96 million |
| 2 | After | 61 s | 13,000 | 1.41 million |
| 2 | Before | 67 s | 27,500 | 1.91 million |

These times include about 20 seconds in which the guest waited for pauses in
the test script. The [later runs](#smaller-log) without them show a difference
of 8 to 15 seconds.

A first start on a new disk took 66 seconds and 19,800 commands.

A test program measured single operations with the same cache mode and one
virtual CPU. Each kernel ran twice, alternating. All file contents were correct.

| Operation | Before | After |
| --- | --- | --- |
| Uncached read, per 32 KiB | 0.63 to 0.64 ms | 0.50 to 0.57 ms |
| Append 100 bytes | 7.5 to 7.8 ms | 3.9 ms |
| Write the same 4 KiB again | 7.9 to 8.5 ms | 4.2 to 4.3 ms |
| Create a file with 1,000 bytes | 18 to 20 ms | 13 to 14 ms |
| Delete a file | 4.8 to 4.9 ms | 3.7 to 4.1 ms |
| Change one page of a mapped 4 MiB file | 123 to 164 ms | 6.6 to 7.0 ms |
| Change one byte of a 4 MiB file | 112 to 161 ms | 3.9 to 4.0 ms |

The disk is no longer the main part of a start. Samples from a start of the new
kernel covered 65 of 74 seconds. Commands to the disk took about 17 of them, 8
of which were flushes. Writing the kernel log to COM1 took 13 seconds. About 40%
of that log came from the option `trace-loader`, which `scripts/image.py` adds
only to images with a verification tree.

With a single flush, recovery after a power loss depends on the checksums and
no longer on the order of the writes. QEMU recorded every write and flush of
the test program. A host script rebuilt the disk for 2,133 power losses during
its 449 changes, each with a different part of the unflushed sectors missing.
The newest valid file table always described the complete state before or after
the interrupted change. A control that left out every other flush failed.

These checks also ran on the changed kernel:

- A single injected write error led to programmed I/O and correct data. A
  second error in the same test failed the write, and the previous version of
  the file stayed on the disk. A failed test read selected programmed I/O.
- The test program's file contents were correct on one, two and four virtual
  CPUs.
- The Setup check passed on the IDE channel, including two boots with edits and
  the refusal of a corrupt store.
- Provider, process, completion port and window checks gave the same results as
  before. `scripts/verify_compositor.py` and the local page check of
  `scripts/verify_chrome.py` passed.

All of this ran on one host with nested virtualization. Physical disks and
controllers other than QEMU's PIIX3 IDE were not measured.

### Smaller log

Most of the remaining lines on COM1 reported routine successes. Steam alone hid
two windows that were already hidden about 2,000 times in one start, and each
call had a line. The kernel now writes less:

- Opened files and directory queries have no line. Those lines named neither
  the file nor the directory.
- Stack growth, pages read from mapped files or the paging disk, reclaimed
  cache pages and shared image pages have a line only with `trace-vm`.
- `trace-loader` reports a section call only if it fails.
- A refused GUI call has a line once per process and operation. Hiding a hidden
  window has none.

Failures, processes, windows and loaded modules still have their lines.

The test script now reacts to each prompt and looks for the form all the time.
The times above in this startup profile come from the older script, so compare
them only with each other. The kernels alternated on an otherwise idle host,
with a copy of the same used disk and `cache=writeback`. Private builds of both
kernels mounted the verification tree without `trace-loader`, to match the
options of a regular image.

| Options | Kernel | Launch to form | Log at the form | Port accesses |
| --- | --- | --- | --- | --- |
| Regular | Before | 42, 47 and 41 s | 227 to 238 KB | 1.04 to 1.23 million |
| Regular | Smaller log | 36, 35 and 37 s | 49 to 51 KB | 0.75 to 0.86 million |
| `trace-loader` | Before the disk changes | 58 and 57 s | 441 to 456 KB | 1.82 to 1.86 million |
| `trace-loader` | With the disk changes | 50 and 42 s | 439 to 440 KB | 1.18 to 1.53 million |
| `trace-loader` | Smaller log | 35 and 37 s | 145 to 146 KB | 0.82 to 0.86 million |

In the local page check of Chrome the log from launch on shrank from 131 to 145
KB to 23 KB.

The provider checks gave the same 1,397 values as the older kernel. Process,
completion port and window checks also matched. `scripts/verify_compositor.py`
passed with and without `trace-vm`, `scripts/verify_sleep.py` with S0 and S3,
`scripts/verify_chrome.py` with its local page check, and the Setup check on
the IDE channel. A paging disk was not tested.

### Fewer adapter polls

The RTL8139 driver read two registers on every poll to learn that nothing had
arrived. It now looks for the next packet's header in the receive ring in
memory, as described under
[Initial networking](../HARDWARE.md#initial-networking). Realtek's programming
guide says that the adapter writes this header after the packet. QEMU writes
it first, so a header only makes the driver read the registers as before.

QEMU logged every access to the adapter in one Steam start per kernel:

| Accesses to the adapter | Before | After |
| --- | --- | --- |
| Receive polls | 30,300 | 450 |
| Link status, every 50 ms | 1,000 | 900 |

The start did not become measurably faster. It took 34 to 39 seconds in six
runs of the older kernel and 36 seconds in two runs of the new one, with about
750,000 port accesses in total. An idle guest on two virtual CPUs makes 260
port accesses a second instead of 480 to 500. Polls of the keyboard controller
are now the largest part, about 115 a second.

A test program exchanged data with a server on the host while raw Ethernet
frames of random sizes filled the ring about 120 times. It ran on one, two and
four virtual CPUs:

- All TCP data and all ICMP echo replies were correct, and speed and round
  trip times matched the older kernel's.
- After bursts of 300 frames, more than the ring holds, both kernels lost one
  echo and then answered again.
- The connection came back after the link was down for 1.5 seconds.

The bursts exposed a fault in the first version. After an overflow the driver
enabled the receiver before bus mastering, so a frame could count as received
without reaching memory. The older kernel noticed on its next poll. The first
version needed up to half a second. Bus mastering now comes first.

The provider, process, compositor, sleep and Chrome checks of the previous
section passed again. Physical RTL8139 adapters were not tested.

## Interface references

- [GetDC](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getdc),
  [ReleaseDC](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-releasedc)
  and [WindowFromDC](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-windowfromdc)
- [FindFamilyName](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefontcollection-findfamilyname),
  [GetFamilyNames](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefontfamily-getfamilynames),
  [GetFilePathLengthFromKey](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritelocalfontfileloader-getfilepathlengthfromkey),
  [GetFilePathFromKey](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritelocalfontfileloader-getfilepathfromkey)
  and [GetLastWriteTimeFromKey](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritelocalfontfileloader-getlastwritetimefromkey)
- [WSASend](https://learn.microsoft.com/en-us/windows/win32/api/winsock2/nf-winsock2-wsasend)
  and [Overlapped I/O and event objects](https://learn.microsoft.com/en-us/windows/win32/winsock/overlapped-i-o-and-event-objects-2)
- [GetExtendedTcpTable](https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/nf-iphlpapi-getextendedtcptable),
  [TCP_TABLE_CLASS](https://learn.microsoft.com/en-us/windows/win32/api/iprtrmib/ne-iprtrmib-tcp_table_class)
  and [MIB_TCPROW_OWNER_PID](https://learn.microsoft.com/en-us/windows/win32/api/tcpmib/ns-tcpmib-mib_tcprow_owner_pid)
- [SIO_KEEPALIVE_VALS](https://learn.microsoft.com/en-us/windows/win32/winsock/sio-keepalive-vals)
- [Process creation attributes](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute),
  [GetProcessMitigationPolicy](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocessmitigationpolicy)
  and [user shadow stack policy](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-process_mitigation_user_shadow_stack_policy)
- [OpenThread](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-openthread),
  [thread access rights](https://learn.microsoft.com/en-us/windows/win32/procthread/thread-security-and-access-rights)
  and [GetExitCodeThread](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getexitcodethread)
- [Socket options](https://learn.microsoft.com/en-us/windows/win32/winsock/sol-socket-socket-options)
  and [SetFileCompletionNotificationModes](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-setfilecompletionnotificationmodes)

- [CreateIoCompletionPort](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-createiocompletionport)
  and [GetQueuedCompletionStatus delivery](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getqueuedcompletionstatus)
- [WSARecv](https://learn.microsoft.com/en-us/windows/win32/api/winsock2/nf-winsock2-wsarecv),
  [closesocket](https://learn.microsoft.com/en-us/windows/win32/api/winsock2/nf-winsock2-closesocket)
  and [WSACleanup](https://learn.microsoft.com/en-us/windows/win32/api/winsock2/nf-winsock2-wsacleanup)

- [CreateProcessAsUserW and the caller's security context](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessasuserw)
  and [restricted tokens](https://learn.microsoft.com/en-us/windows/win32/secauthz/restricted-tokens)

- [CreateProcessW startup information](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw)
  and [Chromium 126 startup information](https://github.com/chromium/chromium/blob/126.0.6478.183/sandbox/win/src/startup_information_helper.cc)
- [Child process creation attributes](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)
  and [child process policy](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-process_mitigation_child_process_policy)
- [Absolute and self-relative security descriptors](https://learn.microsoft.com/en-us/windows/win32/secauthz/absolute-and-self-relative-security-descriptors),
  [mandatory labels](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-system_mandatory_label_ace),
  [mandatory integrity control](https://learn.microsoft.com/en-us/windows/win32/secauthz/mandatory-integrity-control)
  and [file mapping access](https://learn.microsoft.com/en-us/windows/win32/memory/file-mapping-security-and-access-rights)
- [Everyone](https://learn.microsoft.com/en-us/windows/security/identity-protection/access-control/special-identities),
  [Owner Rights](https://learn.microsoft.com/en-us/windows/security/identity-protection/access-control/security-identifiers)
  and [Chromium 126 sandbox result codes](https://github.com/chromium/chromium/blob/126.0.6478.183/sandbox/win/src/sandbox_types.h)
- [Security descriptor control](https://learn.microsoft.com/en-us/windows/win32/secauthz/security-descriptor-control)
- [GetAdaptersAddresses](https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/nf-iphlpapi-getadaptersaddresses),
  [IP_ADAPTER_ADDRESSES_LH](https://learn.microsoft.com/en-us/windows/win32/api/iptypes/ns-iptypes-ip_adapter_addresses_lh)
  and [IP_ADAPTER_UNICAST_ADDRESS_LH](https://learn.microsoft.com/en-us/windows/win32/api/iptypes/ns-iptypes-ip_adapter_unicast_address_lh)

- [SetWindowPos](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos),
  [WM_WINDOWPOSCHANGED](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-windowposchanged)
  and [WM_CHILDACTIVATE](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-childactivate)
- [GetActiveWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getactivewindow),
  [GetFocus](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getfocus),
  [WM_ACTIVATE](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-activate)
  and [static control styles](https://learn.microsoft.com/en-us/windows/win32/controls/static-control-styles)

- [VirtualAlloc](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-virtualalloc)
  and [NtAllocateVirtualMemory](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/nf-ntifs-ntallocatevirtualmemory)

- [GetRawInputBuffer](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getrawinputbuffer),
  [SetCoalescableTimer](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setcoalescabletimer)
  and [GetIfEntry2](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getifentry2)
- [CryptHashCertificate2](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-crypthashcertificate2)
  and [NtQueryInformationThread](https://learn.microsoft.com/en-us/windows/win32/api/winternl/nf-winternl-ntqueryinformationthread)
- [CreateEventW](https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createeventw)
  and [Null DACLs and empty DACLs](https://learn.microsoft.com/en-us/windows/win32/secauthz/null-dacls-and-empty-dacls)
- [File security and access rights](https://learn.microsoft.com/en-us/windows/win32/fileio/file-security-and-access-rights),
  [GetNamedSecurityInfoW](https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-getnamedsecurityinfow)
  and [GetSecurityDescriptorDacl](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-getsecuritydescriptordacl)
- [GetQueuedCompletionStatusEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getqueuedcompletionstatusex)
  and [GetQueuedCompletionStatus](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getqueuedcompletionstatus)

- [MODULEENTRY32](https://learn.microsoft.com/en-us/windows/win32/api/tlhelp32/ns-tlhelp32-moduleentry32),
  [Module32First](https://learn.microsoft.com/en-us/windows/win32/api/tlhelp32/nf-tlhelp32-module32first)
  and [Module32Next](https://learn.microsoft.com/en-us/windows/win32/api/tlhelp32/nf-tlhelp32-module32next)
- [DialogBoxIndirectParamA](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-dialogboxindirectparama),
  [VkKeyScanExA](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-vkkeyscanexa)
  and [ExtractIconExW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-extracticonexw)

- [MessageBoxW flags](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-messageboxw) and [CreateFontW mapping and quality](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-createfontw)
- [GetDiskFreeSpaceExW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw) and [Windows path prefixes](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file)
- [ConnectEx](https://learn.microsoft.com/en-us/windows/win32/api/mswsock/nc-mswsock-lpfn_connectex) and [DisconnectEx](https://learn.microsoft.com/en-us/windows/win32/api/mswsock/nc-mswsock-lpfn_disconnectex)
- Windows SDK MSWSock.h, MSTcpIP.h, WS2def.h and CommCtrl.h for identifiers. WSOCK32
  ordinal forwarding was observed in the build 26100 export directory.
