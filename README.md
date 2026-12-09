<p align="center">
  <img src="branding/chevron.svg" alt="DeadOS chevron" width="58" height="84">
</p>

<h1 align="center">DeadOS</h1>

<p align="center">
  <strong>An experimental operating system written in Rust.</strong><br>
  Targeting NT 10 and Windows application compatibility on x86-64.
</p>

<p align="center">
  <a href="#overview">Overview</a> &nbsp;&middot;&nbsp;
  <a href="#build">Build</a> &nbsp;&middot;&nbsp;
  <a href="#run">Run</a> &nbsp;&middot;&nbsp;
  <a href="CONTRIBUTING.md">Contributing</a> &nbsp;&middot;&nbsp;
  <a href="LICENSE">License</a>
</p>

---

## Overview

DeadOS targets compatibility with Microsoft's NT 10 kernel and Windows
applications. Version **0.1.53** boots to a desktop and includes:

| Component | Current capabilities |
| --- | --- |
| Desktop | Classic Explorer, Run, About DeadOS, Task Manager, initial Device Manager and Command Prompt |
| Display | Desktop context menu, wallpaper and color preferences, live QEMU Standard VGA resolution switching |
| Accessories | Native Rust Notepad, Calculator and Minefield |
| Executables | Demand-paged PE loader, shared image pages and native SEC_IMAGE views and section metadata queries; shared NT/Win32 providers |
| System services | Basic NT/Win32 services; dispatcher waits, synchronization, dynamic TLS and suspended threads; private virtual-memory protection, sparse dynamically allocated address-space metadata and hardware page tables, region queries, demand-zero and optional disk-backed private commitments with automatic pressure paging, demand-paged shared sections with direct persistent-file page-ins, page-granular dynamically allocated mounted-volume caches, file-backed cache reclamation and automatic clean-page pressure trimming, coherent local file mappings (up to 8 MiB on foreign volumes), private copy-on-write views and ordinary file I/O with streamed range-based durable writeback |
| Processors | Initial AMD64 SMP startup, per-CPU kernel workers and concurrent preemptive user execution, process/thread processor affinity and Task Manager affinity selection; BSP-owned kernel services |
| Storage | Persistent system disk, My Computer, VirtIO block devices, initial native Rust FAT12/16/32, NTFS and exFAT file access (regular files up to 8 MiB); optional dedicated fifth VirtIO paging device up to 256 MiB |
| Networking | QEMU RTL8139 Ethernet, DHCP IPv4 configuration, ARP and local ICMP |

The project uses no third-party Cargo dependencies. The project is at an early
stage; application, hardware and filesystem support are limited.

## Build

### Requirements

- Windows x64
- Python 3
- Rust 1.93 or later with the MSVC host toolchain
- WSL with Debian 13 as its default distribution

### Create the ISO

Install the image and resource tools in Debian:

```sh
sudo apt install python3 grub-common grub-pc-bin xorriso qemu-system-x86 \
  binutils-mingw-w64-x86-64 cpp
```

From the repository directory in PowerShell:

```powershell
rustup target add x86_64-unknown-none
python scripts/build.py --iso
```

| Output | Purpose |
| --- | --- |
| `target/deados.iso` | Bootable BIOS image |
| `target/deados-data.raw` | Persistent data disk, created only if absent |

Existing data disks are preserved.

For physical PC bring-up, the GRUB menu defaults to **verbose boot**. GRUB
reports kernel and module loading; after the kernel validates its BGRX
framebuffer it shows CPU, memory, device and desktop-startup checkpoints and
fatal boot exceptions. **Stop at boot checkpoint** retains the diagnostics
before launching any desktop process. **Normal boot** uses the usual desktop
scanout. The kernel also logs to COM1 at 115200 baud. If no kernel diagnostics
appear, capture the last GRUB message: failures before the framebuffer is
validated cannot yet be displayed by the kernel.

PS/2 keyboard and mouse initialization is independent. An unresponsive or
unsupported channel is reported and inhibited; the other channel can remain
usable. The desktop can start without PS/2 input, but USB HID and advanced
Synaptics touchpad modes are not yet supported.

## Run

Run the BIOS image from the repository directory in WSL:

```sh
qemu-system-x86_64 -m 256M -cdrom target/deados.iso -boot order=d \
  -drive file=target/deados-data.raw,if=ide,index=0,format=raw,cache=writeback \
  -nic user,model=rtl8139
```

The supplied QEMU network uses a private NAT subnet. In Command Prompt,
`ipconfig /all` displays the actual DHCP configuration. Device Manager
lists the RTL8139 only when it is detected. The first network milestone is
IPv4 address acquisition and local connectivity, not Winsock or Internet
application support.

## Contributing

Read the [contribution guide](CONTRIBUTING.md) and
[coding style](CODING_STYLE.md) before making changes. Contributions must follow
the project's clean-room requirements.

For the NT/Win32 provider boundaries and current implementation limits, see the
[user-mode architecture guide](user/README.md).

## License

[GPL-3.0-or-later](LICENSE). Third-party code and assets retain their licenses;
see [NOTICE.md](NOTICE.md).

When distributing an ISO, include matching DeadOS and Debian GRUB sources.
The image identifies the GRUB source package in `licenses/grub/SOURCE.txt`.
