<p align="center">
  <img src="branding/chevron.svg" alt="DeadOS chevron" width="58" height="84">
</p>

<h1 align="center">DeadOS</h1>

DeadOS is an experimental operating system written in Rust. It targets NT 10
and Windows application compatibility on x86-64. The desktop runs on AMD64.
Experimental [ARM64](docs/HARDWARE.md#experimental-arm64-boot) and
[RISC-V](docs/HARDWARE.md#experimental-risc-v-boot) builds boot on QEMU virt.

[Hardware and storage](docs/HARDWARE.md) | [User mode](user/README.md) | [Desktop compositor](user/CONTRACTS.md#desktop-compositor) | [Rust development image](docs/RUST-LAB.md)

<p align="center">
  <img src="docs/screenshots/deados-v0.1.53.webp" alt="DeadOS 0.1.53 desktop with the Start menu, Task Manager, About DeadOS, Device Manager and Minefield open" width="768">
</p>

## Build

Use Windows x64 with Python 3, NASM, Rust 1.93+ (MSVC), and Debian 13 under WSL.
Install the build tools and QEMU in Debian.

```sh
sudo apt install python3 dosfstools mtools xorriso qemu-system-x86 \
  binutils-mingw-w64-x86-64 cpp
```

Run these commands in PowerShell from the repository root.

```powershell
rustup target add x86_64-unknown-none x86_64-unknown-uefi i686-pc-windows-msvc
python scripts/build.py --iso
```

The build produces `target/deados.iso` with [DeadBoot](docs/HARDWARE.md#boot-and-input)
for AMD64 UEFI and legacy BIOS. It creates `target/deados-data.raw` only if
absent. The ISO also boots as a raw USB disk image. Secure Boot signing is
unsupported.

For SSH terminals and file transfers, build the optional
[PuTTY image](docs/PUTTY.md) with PuTTY, Plink, PSCP and PSFTP.

Both Start entries try [Intel Gen6 acceleration](docs/HARDWARE.md#experimental-gen6-application-rendering)
on supported hardware and fall back to software. Choose **Basic display**
to skip the Intel driver if startup hangs.

## Run

From the repository root in WSL, boot the ISO with QEMU.

```sh
qemu-system-x86_64 -m 256M -cdrom target/deados.iso -boot order=d \
  -drive file=target/deados-data.raw,if=ide,index=0,format=raw,cache=writeback \
  -nic user,model=rtl8139
```

The live desktop's **Install** icon opens [DeadOS setup](docs/HARDWARE.md#desktop-installer).
Choose a writable fixed disk of at least 65 MiB. Use 126 MiB or more for
built-in persistent C: user storage. **Erase and install**
replaces all partitions on the selected disk. Back up files first.

## Contributing and licensing

Read the [clean-room requirements](CONTRIBUTING.md) and [coding style](CODING_STYLE.md).
DeadOS uses [GPL-3.0-or-later](LICENSE). [Third-party notices](NOTICE.md) cover
other code and assets. Distribute matching DeadOS sources with the ISO. For legacy
GRUB images, also include the Debian sources listed in `licenses/grub/SOURCE.txt`.
