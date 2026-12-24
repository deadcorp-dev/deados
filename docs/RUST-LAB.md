# Rust development on DeadOS

The private lab image runs Windows AMD64 rustc, rust-lld and offline
Cargo. The development client is a native console PE. A paired Windows
host runs the Codex app-server and keeps its account credentials. Neither
the Rust distribution nor pairing material belongs in a release ISO.

For Windows-driven development see [deadctl](DEADCTL.md). Its guest
session uses a separate host pairing and writable FAT32 media. The
single-file Codex bridge below can still be used independently.

## Build and test

On the Windows build machine use the installed MSVC Rust toolchain,
WSL Debian with QEMU and mkfs.fat, and Python 3.13 or newer with OpenSSL
3 PSK support. Start at the repository root.

```powershell
python -B scripts/build.py
python -B scripts/rust_dev_image.py target/DeadOS-0.1.842-Rust-Codex.iso --test --dns
```

Use a new output filename. The compiler and reload tests boot two
disposable VMs, each with
a fresh DOSFS system volume and a 64 MiB writable FAT32 work volume on
VirtIO. It checks the receiver and Cargo independently. The optional
DNS test boots a third
guest with user networking and resolves example.com. The unpaired
image does not contain a key, a host address or a signed-in Codex CLI.
Keep at least 2 GiB of RAM available to each guest. The full compiler
tests are slow under TCG. Copying the ISO to the WSL filesystem can
reduce boot time for repeated tests.

To start the unpaired image interactively, run this from the repository
root in WSL Debian. It creates new disks in a unique directory. Keep that
directory to preserve your work after shutdown. For a paired image use
the filename from the host setup below.

```sh
work=$(mktemp -d) || exit 1
echo "$work"
python3 -B scripts/storage_image.py "$work/c.raw" &&
truncate -s 64M "$work/d.raw" &&
mkfs.fat -F 32 -s 1 "$work/d.raw" &&
qemu-system-x86_64 -machine pc -accel tcg -cpu max -smp 2 -m 2048M \
  -cdrom target/DeadOS-0.1.842-Rust-Codex.iso -boot order=d -vga std \
  -drive file="$work/c.raw",format=raw,if=ide,index=0 \
  -drive file="$work/d.raw",format=raw,if=none,id=work \
  -device virtio-blk-pci,drive=work,disable-modern=on \
  -nic user,model=rtl8139
```

From the DeadOS command prompt on a fresh test system, use the following
commands. The -d switch assumes a dedicated scratch disk at D: and the
tools at C:\. Do not select a drive containing valuable files.

| Command | Effect |
| --- | --- |
| `C:\rust\bin\rustc.exe --version` | Identify the installed compiler. |
| `C:\rt.exe -d` | Run an offline release build, run the result, then repeat the build. |
| `C:\reload.exe -d` | Compile, validate, replace and retire two receiver DLLs. |
| `C:\dc.exe dns` | Request an IPv4 address for example.com from the DHCP resolver. |

The combined image includes the core libraries for freestanding programs.
Its Cargo project has a custom entry point and uses kernel32.lib. Use
the separate --std verification mode for the dynamic standard library.
The DOSFS root has only 16 file and directory records. A fresh, ordinary
FAT32 data disk gives the toolchain room for temporary files and outputs.

The reloadable component is the Intel 6300 beacon decoder shared with
the kernel driver. The development host calls it with copied test packets.
There is no arbitrary kernel module loader. The physical controller,
firmware, interrupts, DMA pages and shutdown checks remain in the kernel.
A failed hardware stop still requires recovery or a reboot.

## Connect a private host

Run the bridge only on a trusted development network. Choose the Windows
host's specific private IPv4 address and an unused port. The example uses
192.168.1.10. Replace it with the address reachable from the test machine.
The first command creates a new local pairing file if it is missing.
Leave the host process running and use a second terminal for the image.

```powershell
New-Item -ItemType Directory -Force target/lab-logs
python -B scripts/dev_bridge.py --bind 192.168.1.10 --pair target/link.bin --source scripts/fixtures/rust_hello.rs --inbox target/lab-logs
python -B scripts/rust_dev_image.py target/paired-lab.iso --pair target/link.bin
```

The paired image now contains the random key. Treat the image and the
file as private. The key authenticates both peers. Anyone with a copy
has the access enabled on that bridge. Stop the bridge to disconnect it.
To rotate the key, create a new pairing file and use it in both commands.
There is no public certificate chain or forward secrecy in this TLS 1.3
external-PSK profile. The implementation is experimental. TLS can use
software AES. TCP, DNS and TLS require a random source. On development
media without RDRAND, provision the separate rotating seed described
in [deadctl](DEADCTL.md). Only QEMU has been tested with the guest client.

| DeadOS command | Action |
| --- | --- |
| `dc status` | Show the host app-server identifier. |
| `dc fetch` | Copy the host-selected file into a new work.rs beside dc.exe. |
| `dc build` | Run local rustc on work.rs and write work.obj and a new build.log. |
| `dc log` | Send build.log to a new file in the host inbox. |
| `dc ask <question>` | Ask the paired app-server in its read-only workspace. |

Run these commands from the root of C drive. Review the source before building. The
client never runs a fetched executable. Fetch and log creation refuse
to overwrite existing files. Move earlier work.rs and build.log files
aside before repeating. The client can replace work.obj. Requests and
responses are bounded to 4,095 bytes each, including command text in a
request. The host offers only the selected source file and receives
logs under generated names. Neither operation is enabled by default.

Questions are disabled until the host operator adds --allow-ask.
Enabling it permits the paired guest to submit prompts to the host's
configured Codex provider, with the host repository as the working
directory. This can consume account usage and expose workspace content
in replies. Review that scope before enabling it. An ephemeral thread
lasts for the bridge session. No host command or file path is accepted
from the guest. Source and log exchange do not automatically send data
to a model.

For an isolated development test run the commands below. The first
uses an ephemeral local bridge and a disposable guest. The DNS option
also performs a real DNS lookup. The second runs the Windows client
against a local fixed response through the actual app-server.

```powershell
python -B scripts/verify_devlink.py --full --dns
python -B scripts/verify_codex_bridge.py
```

See [verification evidence](audits/rust-host.md) and
[Ethernet limits](HARDWARE.md).
