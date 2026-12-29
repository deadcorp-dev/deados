# SSH client and transfer checks

## Inputs

* [PuTTY 0.85 for Windows x64](https://the.earth.li/~sgtatham/putty/0.85/w64/putty.zip)
  with upstream SHA-256 `e0b36e5381ecc78dd06a291bab25fb9d95bc991d0d864cf2741a5bde82816668`.
  Only PUTTY, PLINK, PSCP and PSFTP are used. The optional image includes
  the unchanged PSCP executable a second time as `scp.exe`. The clients
  supply their own SSH protocol handling.
* DeadOS AMD64 release build, QEMU PC under WSL Debian with KVM, one CPU,
  standard VGA, USB keyboard and mouse, RTL8139 with user networking and DHCP.
  The peer runs on loopback. Each guest gets a newly created data disk.
* API references include the Windows SDK headers, Microsoft's
  [CreateWindowExW child ordering](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-createwindowexw),
  [custom dialog class requirements](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-defdlgproca)
  and [Winsock bind](https://learn.microsoft.com/en-us/windows/win32/api/winsock2/nf-winsock2-bind).

## Reproduce

Build the current sources and obtain the verified ZIP as described in
[the transfer guide](../PUTTY.md). The optional test uses Python 3.11+
and AsyncSSH on the QEMU host. From Debian with access to /dev/kvm, run
the following in the repository root. Omit `--kvm` for software emulation.
Use a new evidence directory on each run.

```sh
python3 -m venv /tmp/deados-putty-test
/tmp/deados-putty-test/bin/pip install asyncssh==2.25.0
/tmp/deados-putty-test/bin/python -B scripts/verify_putty.py target/putty.zip --kvm --evidence target/putty-check
```

The test image contains a generated disposable password for batch commands.
The peer uses a new Ed25519 host key and a temporary directory for SFTP and
SCP. Its test terminal just exchanges fixed text. No login to an external
machine is required. Inspect the captured desktop for password echo and
the terminal response.

## Observations

Before the adapter changes an IPv4 client that bound a wildcard address
before connect failed with WSAEOPNOTSUPP. The original console also printed
a host key prompt and abandoned the connection immediately. With client
input enabled, a manual keyboard test accepted a verified key for one
session, then completed an upload without echoing the password.

The automated guest check covers a different valid fingerprint rejected
before authentication, interactive password entry, PSCP upload, PSFTP
batch download and re-upload, classic SCP download and re-upload, a Plink
command and PuTTY keyboard input. The payload contains every byte value.
The peer compares each returned file with the original 16,390 bytes. The
test checks client exit codes and retirement of process mappings.
Opening the configuration window, clicking the host field, typing an
IPv4 address and pressing Escape also worked. Typing before clicking the
field did not reliably enter the address.

I also booted the separate live ISO with 512 MiB RAM and an empty
data disk. From Command Prompt, `scp` fetched a 65,795-byte file from
the test peer into `C:\sample.bin` and `pscp` sent it back. Both processes
exited with status zero and the peer verified every byte. A second boot
with a fresh data disk repeated the comparison using an interactive
`psftp` session with `get`, `put` and `quit`. It also exited with status zero.

The release build passed `python -B scripts/build.py`. The Windows x64
workspace library run passed 1,080 tests with 18 ignored. Image assembly
rejected an incorrect ZIP digest and the standard ISO output path.

Windows 11 build 26100 x64 at medium integrity supplied the provider
reference. The same probe on DeadOS matched 1,349 outputs, including
numeric GetAddrInfoW success and failure, a combined FD_READ and FD_OOB
mask and NUL overlapped write completion. The existing provider harness
checks the ModifiedId difference and guest-only outputs separately.
The PowerShell wrapper's static import check incorrectly flags 11 native
NTDLL exports because it expects forwarders. All 11 were present with
code addresses. The WSL guest stage ran separately against the unchanged
Windows reference.

## Limits

The [Microsoft Win32-OpenSSH x64 preview](https://github.com/PowerShell/Win32-OpenSSH/releases/tag/10.4.0.0p1-Preview)
was checked separately. Its scp.exe and sftp.exe reached usage output.
A transfer exited with code 255 and reported an unknown user. The desktop
inherits LocalSystem. A Windows build 26100 LookupAccountSidW call for
S-1-5-18 returned SYSTEM with SidTypeWellKnownGroup. The DeadOS account
table uses the same type. The
[portable client's Windows account lookup](https://github.com/PowerShell/openssh-portable/blob/latestw_all/contrib/win32/win32compat/pwd.c)
requires SidTypeUser. No account type override was applied. This test
does not establish compatibility with Windows inbox OpenSSH builds.

The tests cover outbound IPv4 only. They do not establish support for
an inbound server, Pageant, every PuTTY settings panel, persistent host
key caching, physical NICs or arbitrary transfer sizes.
