# Firefox startup on AMD64

## Observed result

Firefox 162.0.2 (en-US, build 20261218144139) ran its Windows launcher
in DeadOS and loaded mozglue.dll, nss3.dll, gkcodecs.dll, lgpllibs.dll and
xul.dll. All 1,796 normal XUL imports and all 158 normal imports of
crashhelper.exe resolved. The browser opened a maximized window and
painted the tab strip, New Tab title, toolbar and address bar.

The offline KVM guest created a profile on a disposable FAT32 volume.
After shutdown, the volume contained compatibility.ini, prefs.js,
cookies.sqlite, permissions.sqlite, storage.sqlite, cert9.db and key4.db.
Firefox created seven windows and requested display of one. The
maximized toolbar spanned the 1024-pixel desktop. The content area
remained empty. The window control glyphs appeared as boxes. At 75
seconds after XUL loaded, the guest received Ctrl+L, about:about,
Enter and Alt+F4. All four captures were identical. The initial process
remained present with no logged exception. The run did not demonstrate
navigation or closing the window. Networking was disabled in the guest.

In a separate run, 55 seconds after XUL loaded, the test moved the
pointer to (416, 88) inside the address bar and clicked before repeating
the keyboard sequence. The pointer moved, but no caret or text appeared.
The captures after typing, Enter and Alt+F4 matched the post-click
capture byte for byte. The cause of the stalled UI remains unresolved.

## Earlier failures

An earlier run with an explicit profile on C: appeared to hang after
five hidden windows. Temporary guest diagnostics and Mozilla's published
symbols identified stack candidates in ProfileMissingDialog and
AppWindow::ShowModal. Firefox requested AppData with KF_FLAG_NO_ALIAS,
KF_FLAG_SIMPLE_IDLIST and KF_FLAG_DONT_VERIFY. The Shell provider
rejected the first two flags. Accepting them for filesystem paths let
Firefox create the requested C:\profile, open its cookies database
and write preferences. The 30-record DOSFS volume reached capacity,
so subsequent runs used a separate D: volume for the profile.

The next failures included delay-load exceptions for
InternetGetConnectedStateExW, InternetQueryOptionW and GetGUIThreadInfo.
All three calls resolved on the subsequent FAT32 run.

The next reproducible exception was an instruction fetch at
0xffffffffffffffff. The first return address in firefox.exe was RVA
0x2a2fe. Mozilla's public symbols placed it in QueryObjectInformation
at the NtQueryObject call. The launcher reads the native PE export
table directly. DeadOS had supplied a forwarding string. With callable
NTDLL entries the same guest reached a maximized Mozilla Firefox window
and the exception stopped. The PE check now verifies executable entry
points and the corresponding runtime imports.

Initially the maximized window was white. A temporary trace showed
the software renderer copying from a window DC to a memory bitmap on
another thread. The pixel-at-a-time path could not read the source on
that thread. A bounded read of the owning process's DC restored the
browser controls. The session test covers row layout, bad bounds,
foreign ownership and released DCs. The next run drew only the top
left of the maximized client. The Windows comparison showed that the
owning thread receives WM_WINDOWPOSCHANGED on maximize and restore.
Delivering it synchronously restored the full-width toolbar.

The first run failed to create the process with error 127 at
NTDLL.NtDuplicateObject. After adding native exports, API set resolution,
timer and SID support, and a private copy of the SDK redistributable, the
launcher ran and reached WSOCK32 ordinal 53 in nss3.dll. Windows build
26100 exports getprotobyname and getprotobynumber at 53 and 54 in both
WSOCK32 and WS2_32. Adding those lookups allowed NSS to load.

Optional lookups also failed for QueryInterruptTime, BaseThreadInitThunk,
LdrLoadDll, CoInitializeEx in COMBASE, and cryptbase.dll. The launcher
continued past those failures. COMBASE now shares apartment initialization
and queries with OLE32.

Initially the XUL load stopped at ktmw32.dll with error 126. With those
dependencies present, the next fault was GetLengthSid reading address
0x44c. A diagnostic provider run showed TokenOwner and TokenPrimaryGroup
queries followed by GetLengthSid and CopySid. Returning these records
inside caller storage cleared the access violation. The next imports
observed were K32GetModuleBaseNameW from crashhelper.exe and the delayed
NotifyIpInterfaceChange from XUL. The latter reports ERROR_NOT_SUPPORTED
on the snapshot-only IP Helper provider.

A subsequent breakpoint at XUL RVA 0xceda4c mapped to InitJSEngine in the
[matching Mozilla symbols](https://symbols.mozilla.org/xul.pdb/AA6BFFB0177773994C4C44205044422E1/xul.sym).
It occurred after reserving 2,143,293,440 bytes, committing one page and
releasing the reservation. The [Mozilla registration call](https://github.com/mozilla-firefox/firefox/blob/240969af5975604545e2a230c17bcb3868808f45/js/src/jit/ProcessExecutableMemory.cpp)
uses a final function end beyond RangeEnd. The standalone probe reproduced
the difference at check 64. Windows accepted the registration and bounded
lookup to the registered range. DeadOS initially rejected the registration.
The [documented interface](https://learn.microsoft.com/en-us/windows/win32/api/winnt/nf-winnt-rtladdgrowablefunctiontable)
requires sorted entries. The range behavior is a build observation.

The next boots created hidden windows, hitting delayed imports for
ImmGetDescriptionW and SetClassLongPtrW. After providing those entry
points, Firefox reached WebRender. A breakpoint at XUL RVA 0x67ca220
had stack candidates in RustMozCrash and the Windows glyph rasterizer's
get_font_face and rasterize_glyph paths. The original factory returned
E_NOTIMPL for all file-based font face creation. The new
[CreateFontFace](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritefactory-createfontface)
path reads a single TrueType file through its stream. The same run
now passes the breakpoint. These stack candidates come from diagnostic
stack scanning and may include stale addresses.

## Initial XUL import gaps

These 37 symbols now resolve. This list excludes delay imports and
dynamic lookups. Resolution does not imply full service availability.
KTM, private security descriptor inheritance, credential storage, logon,
device notification subscriptions, trace sessions, ideal CPU hints,
full working set enumeration and NT directory objects return failures.
The WIC provider handles matching pixel formats only.

| Library | Previously missing imports |
| --- | --- |
| KTMW32 | CommitTransaction, CreateTransaction |
| KERNEL32 | CreateNamedPipeA, GetOverlappedResultEx, GetProcessIdOfThread, GetSystemCpuSetInformation, GetSystemWindowsDirectoryW, K32GetProcessImageFileNameW, K32QueryWorkingSet, QueueUserWorkItem, ReplaceFileA, SetThreadIdealProcessor, TrySubmitThreadpoolCallback |
| ADVAPI32 | AllocateLocallyUniqueId, CreatePrivateObjectSecurityEx, CredDeleteA, CredReadA, CredWriteA, DestroyPrivateObjectSecurity, GetTraceLoggerHandle, LogonUserW, LsaNtStatusToWinError, RegCreateKeyTransactedW, RegDeleteKeyValueW, RegRenameKey, RegSetKeyValueW, TraceEvent |
| NTDLL | NtOpenDirectoryObject, NtQueryDirectoryObject, RtlDosPathNameToNtPathName_U_WithStatus |
| WS2_32 | WSASendMsg, WSCGetProviderInfo |
| CFGMGR32 | CM_Register_Notification, CM_Unregister_Notification |
| PROPSYS | PropVariantToString |
| api-ms-win-core-path-l1-1-0 | PathCchCanonicalize |
| WindowsCodecs | WICConvertBitmapSource |

## Reproducing the launch

Build the kernel and both provider sets. Extract the core directory of a
signed Mozilla Windows x64 installer to a private location. The tested
[Mozilla release](https://download-installer.cdn.mozilla.net/pub/firefox/releases/162.0.2/win64/en-US/)
had installer SHA-256
`5C5920BC40F1BC130ADFEFA1A97CCF39153F9FAC7EBCACBB40788F605A7D7B93`.
The firefox.exe SHA-256 was
`7ED19F3F8F3A35B52E849B16DB172F15A2BAE0B858CFF7511DB2143B0BF3122E`.
The guest used the x64 ucrtbase.dll from Windows SDK 10.0.26100.0
Redist. No external binaries are included in the repository or the
distribution ISO.

Build the standalone probe from the repository root in PowerShell.

```powershell
python -B -c "import sys; sys.path.insert(0,'scripts'); from pathlib import Path; from verify_gl import compile_fixture; p=Path('target/firefox/probe').resolve(); p.mkdir(parents=True,exist_ok=True); compile_fixture(p,'user/tests/modules/native_startup.rs','probe.exe')"
& .\target\firefox\probe\probe.exe
$LASTEXITCODE
```

From Linux or WSL with the extracted core folder at the indicated path,
run the following command. The temporary directory must have space for
the application, staging files and ISO.

```sh
TMPDIR=/dev/shm python3 -B scripts/verify_firefox.py \
    target/firefox/extracted/core \
    "/mnt/c/Program Files (x86)/Windows Kits/10/Redist/10.0.26100.0/ucrt/DLLs/x64/ucrtbase.dll" \
    --probe target/firefox/probe/probe.exe --kvm --fat-profile --observe 75 --interact
```

The check boots an offline QEMU guest with two CPUs, 4 GiB RAM, standard
VGA and xHCI input. It uses a fresh ISO and no host profile. The
`--fat-profile` option requires mkfs.fat and mdir. It attaches a 30-record
DOSFS disk on C: and a disposable 512 MiB VirtIO FAT32 volume on D:,
passes `-profile D:\profile` and checks for prefs.js and compatibility.ini
after QEMU stops. The file listing is saved as profile.txt. The smaller
`--profile` configuration keeps the profile on C: and omits the FAT32
disk. Omitting both options boots without a data disk.

It launches both programs through Run. The load check requires the
optional probe to exit zero when supplied and Firefox to load NSS and
XUL. The default observation period is 45 seconds after XUL loads or
until process exit. Use `--observe` to change the duration. Inspect the
exception report, serial log and desktop capture under
`target/firefox-start` for the actual browser outcome. When a show
request was observed, the optional `--interact` check sends Ctrl+L,
types about:about, presses Enter and then tries Alt+F4. Compare the
address, navigation and close captures manually. Sending keys alone
does not demonstrate that Firefox acted on them. The interaction
check now fails when both address and navigation captures match the
initial work area exactly. It excludes the taskbar so a clock change
cannot count as a response. Replaying the 75-second run reproduced
this failure. Changed pixels still require visual review.

## Provider evidence

The unchanged probe exited zero on non-elevated Windows 11 build 26100
AMD64 and in the DeadOS guest. The tested probe SHA-256 was
`352769D3D14081192908C0BD50968B8A40A877871E6B79901A4A00495D1DADE9`.
Failure codes cover individual checks.

| Exit codes | Checks |
| --- | --- |
| 1-9 | Counted ANSI and Unicode strings, short buffer, case handling, duplicate flags, allocation and release |
| 10-15 | Duplicate an event, close the original, wait and close the copy, read process memory, compare a prefix, grow and release a zeroed heap allocation |
| 16-19 | Required and actual Administrators SID bytes, arm a one-shot timer and observe signaling |
| 20-27 | Win32 last error sharing, performance counter, retry and reuse of once initialization, exclusive and shared SRW condition timeouts |
| 28-35 | WSOCK32 ordinal lookup, mixed case TCP name and alias, UDP number, unknown protocol errors and cleanup |
| 36-42 | Thread ownership, invalid handle, unique IDs, Windows and image paths, CPU set sizing and records |
| 43-46 | Queue both callback types, wait for their event and close it |
| 47-52 | Path canonicalization, short buffer, NT path and file part, property text and truncation |
| 53-62 | Token owner and primary group sizing, in-buffer SID validity, length, copying and handle release |
| 63-68 | Growable table range boundary, lookup, removal and memory release |
| 69-77 | ANSI named pipe, pending connection, zero and alertable finite waits, cancellation, close and empty IME description |
| 78-83 | Class registration, atom, GUI thread, message state, cursor exchange, restoration and class removal |
| 84-94 | Obtain Tahoma through the system catalog, create a face from its file and check glyph count, returned file and reference key after releasing the original objects |
| 95-100 | Compare local and roaming AppData with SHGetFolderPathW, then free the returned paths |
| 101-106 | GUI thread size and null errors, active, focus and capture handles, caret creation, position and teardown |
| 107-110 | Reserved argument, short connection name, consistency with basic query and optional outputs |
| 111-115 | Connected state, direct proxy sizing and output, short buffer clearing and invalid option |
| 116-119 | Resolve NtQueryObject to an executable page in NTDLL, query a live event through that address and release it |
| 120-121 | Maximize and restore, checking synchronous window position, visibility, size state and client dimensions |

The network checks assume a direct connection or an offline desktop.
The reference host reported LAN and RAS installed, and a three-character
name buffer received LA and a terminator. The guest has no network
adapter. On Windows build 26100 a short 23-byte proxy query cleared all
23 bytes, preserved the following byte and reported 24 required. The
initial probe incorrectly expected unchanged bytes.

The Windows-hosted library suite passed 908 tests with 18 ignored.
The AMD64 PE contract check passed. The I386 runtime also built with
the updated providers. Firefox itself was tested only on AMD64.

References include the Windows SDK declarations, the
[PE export address table](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#export-address-table),
[WM_WINDOWPOSCHANGED](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-windowposchanged)
and Microsoft documentation
for [counted string conversion](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-rtlansistringtounicodestring),
[run-once initialization](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddk/nf-ntddk-rtlrunonceexecuteonce),
[well-known SIDs](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-createwellknownsid),
[known folder flags](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/ne-shlobj_core-known_folder_flag),
[GUI thread information](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguithreadinfo),
[connection state](https://learn.microsoft.com/en-us/windows/win32/api/wininet/nf-wininet-internetgetconnectedstateexw),
[Internet options](https://learn.microsoft.com/en-us/windows/win32/api/wininet/nf-wininet-internetqueryoptionw)
and [protocol lookup](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-getprotobyname).
The tested protocol catalogue and ordinal assignments are build observations.
