# Transfer files with PuTTY

The optional x64 image puts PuTTY, Plink, PSCP and PSFTP in
`C:\Windows\System32`. The `scp` command is a second copy of PSCP and
accepts [PSCP options](https://the.earth.li/~sgtatham/putty/0.85/htmldoc/Chapter5.html).
Microsoft's OpenSSH client still cannot transfer files under the DeadOS
desktop account.

## Build and boot

Use the [normal build prerequisites](../README.md#build). Run in PowerShell
from the repository root. If you have already built the current sources,
skip the first command.

```powershell
python scripts/build.py
curl.exe -fL https://the.earth.li/~sgtatham/putty/0.85/w64/putty.zip -o target/putty.zip
wsl.exe -u root -- python3 -B scripts/image.py . --putty target/putty.zip --output target/deados-putty.iso
```

The image builder checks the archive against the published
[PuTTY 0.85 SHA-256 digest](https://the.earth.li/~sgtatham/putty/0.85/sha256sums)
and includes the [PuTTY licence](../licenses/putty/LICENCE). It requires a
new output filename. The standard build stays offline and contains no PuTTY
binaries. Never replace a mounted image or share a writable disk between VMs.

Boot `target/deados-putty.iso` with the [QEMU command](../README.md#run)
using the RTL8139 adapter and a writable data disk. Allow time for DHCP.

## Copy a file

Use an account on a computer running an SSH server with SFTP enabled.
Open **Command Prompt** on DeadOS. Replace `alice` and `192.168.1.20`
with the remote login and IPv4 address. With QEMU user networking,
`10.0.2.2` reaches the machine running QEMU, which may be the WSL
environment. On first connection, compare the fingerprint with the one
provided independently by the server administrator. Cancel if it differs.
Enter the password at the prompt.

Send an existing local file, then download it under another name.

```bat
scp C:\notes.txt alice@192.168.1.20:notes.txt
pscp alice@192.168.1.20:notes.txt C:\copy.txt
```

Use `-P 2222` before the file paths for an alternate port. PSCP normally
tries SFTP first. Use `-sftp` to require SFTP or `-scp` for a server
that requires classic SCP. For a transfer session, run the following
commands one line at a time.

```bat
psftp alice@192.168.1.20
put C:\notes.txt notes.txt
get notes.txt C:\copy.txt
quit
```

For a terminal, run `putty -ssh alice@192.168.1.20`. You can also launch
`putty` alone. Click **Host Name (or IP address)** before typing, since
the field may not initially have keyboard focus. Use
`plink -ssh alice@192.168.1.20 hostname` to run a single remote command
if the server provides it.

DeadOS initiates the connection. Uploads and downloads both work in that
connection. This image adds no listening SSH service. Storage limits still
apply, including the [1 MiB per file limit on installed DOSFS](HARDWARE.md#desktop-installer).
Start with small files. See [guest verification and limits](audits/putty.md).
