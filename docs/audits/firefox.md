# Firefox startup on AMD64

## Observed result

Firefox 162.0.2 (en-US, build 20261218144139) ran its Windows launcher
in DeadOS and loaded mozglue.dll, nss3.dll, gkcodecs.dll, lgpllibs.dll and
xul.dll. All 1,796 normal XUL imports and all 158 normal imports of
crashhelper.exe resolved. The browser window did not appear.

On an offline KVM boot with a temporary DOSFS volume and an explicit
profile argument, the Firefox process remained present for 45 seconds
after loading XUL. Five windows were created, including message-only
windows. No show requests were logged for them. The desktop capture
showed only the shell. There was no recorded Firefox exception or exit.
The disposable volume contained a parent.lock under the Default user's
firefox directory. The requested C:\profile location was not confirmed.
A second boot with no data disk or profile arguments and `--observe 60`
also created five windows and showed none. The initial Firefox process
did not exit or raise a recorded exception during that period. The
window activity counter was checked by replaying the two logs and a
prior error-dialog log with three created and three shown windows.

The trace includes unsuccessful geometry requests for a null window,
unsupported virtual memory operations and an unresolved dynamic lookup
of CreateDXGIFactory2. These observations do not establish which
operation, if any, prevents a visible window. Profile initialization,
browser input, page loading and networking remain unverified.

## Earlier failures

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
    --probe target/firefox/probe/probe.exe --kvm
```

The check boots an offline QEMU guest with two CPUs, 4 GiB RAM, standard
VGA and xHCI input. It uses a fresh ISO and no host profile. Add
`--profile` to attach a temporary 30-record DOSFS disk and pass
`-profile C:\profile`. The default run has no data disk.
It launches both programs through Run. The load check requires the
optional probe to exit zero when supplied and Firefox to load NSS and
XUL. The default observation period is 45 seconds after XUL loads or
until process exit. Use `--observe` to change the duration. Inspect the exception report, serial log and desktop capture under
`target/firefox-start` for the actual browser outcome.

## Provider evidence

The unchanged probe exited zero on non-elevated Windows 11 build 26100
AMD64 and in the DeadOS guest. The tested probe SHA-256 was
`05731EAABE3735199CF7BA4871DF2FF50B8AA768B3DCB61CEFA256EBE5E5E97A`.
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

The Windows-hosted library suite passed 907 tests with 18 ignored.
The AMD64 and I386 providers passed the PE contract check. Firefox itself
was tested only on AMD64.

References include the Windows SDK declarations and Microsoft documentation
for [counted string conversion](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-rtlansistringtounicodestring),
[run-once initialization](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddk/nf-ntddk-rtlrunonceexecuteonce),
[well-known SIDs](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-createwellknownsid)
and [protocol lookup](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-getprotobyname).
The tested protocol catalogue and ordinal assignments are build observations.
