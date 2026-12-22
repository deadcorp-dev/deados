# Firefox startup on AMD64

## Observed result

Firefox 162.0.2 (en-US, build 20261218144139) ran its Windows launcher
in DeadOS. It loaded mozglue.dll, nss3.dll, gkcodecs.dll and lgpllibs.dll.
The browser window did not appear. Loading xul.dll failed with error 126
at the dependency ktmw32.dll. The loader reported 31 of 96 module slots
occupied. The launcher unloaded the libraries and exited with status 255.
The guest retired its process mappings.

The first run failed to create the process with error 127 at
NTDLL.NtDuplicateObject. After adding native exports, API set resolution,
timer and SID support, and a private copy of the SDK redistributable, the
launcher ran and reached WSOCK32 ordinal 53 in nss3.dll. Windows build
26100 exports getprotobyname and getprotobynumber at 53 and 54 in both
WSOCK32 and WS2_32. Adding those lookups allowed NSS to load.

Optional lookups also failed for QueryInterruptTime, BaseThreadInitThunk,
LdrLoadDll, CoInitializeEx in COMBASE, and cryptbase.dll. The launcher
continued past those failures. Rendering, input, profiles, networking and
child processes remain unverified.

## Remaining engine imports

Inspection of the 1,796 normal xul.dll imports against the tested PE
exports and resolved API set hosts identified 37 missing imports. This
count excludes delay imports and dynamically requested functions.
Only the first missing dependency was reached during XUL loading.

| Library | Missing imports |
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
VGA and xHCI input. It uses a fresh ISO, no data disk and no host profile.
It launches both programs through Run. Success requires the optional
probe to exit zero when supplied and Firefox to load NSS. Inspect the
separate XUL report, serial log and desktop capture under
`target/firefox-start` for the actual browser outcome.

## Provider evidence

The unchanged probe exited zero on non-elevated Windows 11 build 26100
AMD64 and in the DeadOS guest. Failure codes cover individual checks.

| Exit codes | Checks |
| --- | --- |
| 1-9 | Counted ANSI and Unicode strings, short buffer, case handling, duplicate flags, allocation and release |
| 10-15 | Duplicate an event, close the original, wait and close the copy, read process memory, compare a prefix, grow and release a zeroed heap allocation |
| 16-19 | Required and actual Administrators SID bytes, arm a one-shot timer and observe signaling |
| 20-27 | Win32 last error sharing, performance counter, retry and reuse of once initialization, exclusive and shared SRW condition timeouts |
| 28-35 | WSOCK32 ordinal lookup, mixed case TCP name and alias, UDP number, unknown protocol errors and cleanup |

The Windows-hosted library suite passed 907 tests with 18 ignored.
The AMD64 and I386 providers passed the PE contract check. Firefox itself
was tested only on AMD64.

References include the Windows SDK declarations and Microsoft documentation
for [counted string conversion](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-rtlansistringtounicodestring),
[run-once initialization](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddk/nf-ntddk-rtlrunonceexecuteonce),
[well-known SIDs](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-createwellknownsid)
and [protocol lookup](https://learn.microsoft.com/en-us/windows/win32/api/winsock/nf-winsock-getprotobyname).
The tested protocol catalogue and ordinal assignments are build observations.
