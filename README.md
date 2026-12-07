# DeadOS

DeadOS is an experimental operating system written in Rust, targeting
compatibility with Microsoft's NT 10 kernel and Windows applications on x86-64.

Version 0.1.0 boots to a desktop with Explorer, Run and About DeadOS. It includes
a PE loader, basic NT/Win32 services and persistent file storage. Application
and hardware support are still limited.

## Build

Requires Windows x64, Python 3, Rust 1.93+ with the MSVC host toolchain, and WSL
with Debian 13 as its default distribution.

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

The build produces `target/deados.iso` and creates `target/deados-data.raw`
if absent. Existing data disks are preserved.

## Run

Run the BIOS image from the repository directory in WSL:

```sh
qemu-system-x86_64 -m 256M -cdrom target/deados.iso -boot order=d \
  -drive file=target/deados-data.raw,if=ide,index=0,format=raw,cache=writeback
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[GPL-3.0-or-later](LICENSE). Third-party code and assets retain their licenses;
see [NOTICE.md](NOTICE.md).

When distributing an ISO, include matching DeadOS and Debian GRUB sources.
The image identifies the GRUB source package in `licenses/grub/SOURCE.txt`.
