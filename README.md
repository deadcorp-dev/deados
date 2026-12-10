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

DeadOS **0.1.78** is an early-stage NT 10 compatibility project for x86-64,
written in Rust without third-party Cargo dependencies.

| Area | Supported profile |
| --- | --- |
| Desktop | Explorer, Task Manager, Device Manager, Command Prompt, Notepad, Calculator and Minefield |
| NT/Win32 | PE loading, shared DLL providers, synchronization, private memory, mapped sections and optional paging |
| Hardware | AMD64 SMP, BIOS framebuffer, PS/2 input, PCI/PCIe inventory, AHCI, VirtIO block and legacy ATA |
| Storage | Persistent system disk; bounded FAT, exFAT and NTFS access; read-only MBR/GPT partitions and directory trees |
| Network | RTL8139 and Intel 82574L Ethernet, initial 82579LM support, DHCP IPv4, ARP and local ICMP |

Application, filesystem and physical-hardware support remain limited.
See [hardware and storage](docs/HARDWARE.md) and
[user-mode contracts](user/README.md) for current boundaries.

## Build

Requirements: Windows x64, Python 3, Rust 1.93+ (MSVC host), and Debian 13
under WSL.

In Debian:

```sh
sudo apt install python3 grub-common grub-pc-bin xorriso qemu-system-x86 \
  binutils-mingw-w64-x86-64 cpp
```

In PowerShell, from the repository root:

```powershell
rustup target add x86_64-unknown-none
python scripts/build.py --iso
```

The build produces `target/deados.iso` and creates
`target/deados-data.raw` only if absent.

## Run

From WSL:

```sh
qemu-system-x86_64 -m 256M -cdrom target/deados.iso -boot order=d \
  -drive file=target/deados-data.raw,if=ide,index=0,format=raw,cache=writeback \
  -nic user,model=rtl8139
```

GRUB offers verbose boot, normal boot and a diagnostic checkpoint.
COM1 diagnostics use 115200 baud. Use disposable images for filesystem
experiments; partitioned volumes are read-only.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [CODING_STYLE.md](CODING_STYLE.md).
Keep application-specific behavior out of shared providers and follow the
project's clean-room requirements.

## License

[GPL-3.0-or-later](LICENSE). Third-party code and assets retain their licenses;
see [NOTICE.md](NOTICE.md). When distributing an ISO, include matching DeadOS
and Debian GRUB sources. The image identifies the GRUB source package in
`licenses/grub/SOURCE.txt`.
