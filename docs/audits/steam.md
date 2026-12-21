# Steam bootstrapper on AMD64

## Scope and evidence

This is a local launch test of Valve's unmodified Windows bootstrapper
11.23.65.88. The SHA-256 of steam.exe was
`C97EB13C5A2A0C74AAAC61E461A588DA3BF8A703BE93735A3EFA83E71CF8AABF`.
No Valve binaries or assets are distributed. No sign-in, user profile,
game library, saved configuration or host Steam process was used.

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

The adapter TCP path rejects an already bound socket. The current bind
path reserves a loopback endpoint. Supporting a remote connection here
requires preserving the local bind across adapter connection setup,
failure and close. Keepalive needs transport support as well. The updater
used ordinary connect for this attempt. WinHttpDetectAutoProxyConfigUrl
was also unavailable. No HTTP response, successful download, full client
launch, sign-in or game execution was established.

Both AMD64 and I386 provider builds passed the PE contract check. The
application and desktop probe runs used AMD64 only. The Windows-hosted
workspace library suite passed 906 tests with 18 ignored.

## Interface references

- [MessageBoxW flags](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-messageboxw) and [CreateFontW mapping and quality](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-createfontw)
- [GetDiskFreeSpaceExW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw) and [Windows path prefixes](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file)
- [ConnectEx](https://learn.microsoft.com/en-us/windows/win32/api/mswsock/nc-mswsock-lpfn_connectex) and [DisconnectEx](https://learn.microsoft.com/en-us/windows/win32/api/mswsock/nc-mswsock-lpfn_disconnectex)
- Windows SDK MSWSock.h, MSTcpIP.h, WS2def.h and CommCtrl.h for identifiers. WSOCK32
  ordinal forwarding was observed in the build 26100 export directory.
