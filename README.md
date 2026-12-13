<p align="center">
  <img src="branding/chevron.svg" alt="DeadOS chevron" width="58" height="84">
</p>

<h1 align="center">DeadOS</h1>

DeadOS is an experimental operating system written in Rust. It targets NT 10
and Windows application compatibility on x86-64. The desktop runs on AMD64.
An [experimental ARM64 build](docs/HARDWARE.md#experimental-arm64-boot) boots on QEMU virt.

[Hardware and storage](docs/HARDWARE.md) | [User mode](user/README.md) | [Desktop compositor](user/CONTRACTS.md#desktop-compositor)

## Build

Use Windows x64 with Python 3, Rust 1.93+ (MSVC), and Debian 13 under WSL.
Install the build tools and QEMU in Debian.

```sh
sudo apt install python3 grub-common grub-pc-bin xorriso qemu-system-x86 \
  binutils-mingw-w64-x86-64 cpp
```

Run these commands in PowerShell from the repository root.

```powershell
rustup target add x86_64-unknown-none i686-pc-windows-msvc
python scripts/build.py --iso
```

The build produces `target/deados.iso` and creates
`target/deados-data.raw` only if absent.

## Run

From the repository root in WSL, boot the ISO with QEMU.

```sh
qemu-system-x86_64 -m 256M -cdrom target/deados.iso -boot order=d \
  -drive file=target/deados-data.raw,if=ide,index=0,format=raw,cache=writeback \
  -nic user,model=rtl8139
```

Use a disposable disk image for filesystem experiments.

## Contributing and licensing

Read the [clean-room requirements](CONTRIBUTING.md) and [coding style](CODING_STYLE.md).
DeadOS uses [GPL-3.0-or-later](LICENSE). [Third-party notices](NOTICE.md) cover
other code and assets. When distributing an ISO, include matching DeadOS and
Debian GRUB sources. The ISO lists the GRUB source package in `licenses/grub/SOURCE.txt`.
