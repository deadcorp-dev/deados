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

DeadOS is an experimental Rust operating system targeting NT 10 and Windows
application compatibility on x86-64. The desktop runs on the AMD64 target.
An experimental ARM64 target boots on QEMU virt.

See [hardware and storage](docs/HARDWARE.md) and [user-mode contracts](user/README.md)
for supported devices, applications and interfaces.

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
rustup target add x86_64-unknown-none i686-pc-windows-msvc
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
