"""Create four disposable whole-device filesystem images; never overwrite.

Run on a Linux build host with dosfstools, ntfs-3g and exfatprogs available.
These are real standard filesystems, not DeadOS data-store containers.
"""
import argparse
from pathlib import Path
import shutil
import subprocess

DISKS = (
    ("fat16.raw", 32, ("mkfs.fat", "-F", "16", "-n", "FAT16_TEST")),
    ("fat32.raw", 64, ("mkfs.fat", "-F", "32", "-s", "1", "-n", "FAT32_TEST")),
    ("ntfs.raw", 64, ("mkntfs", "-F", "-Q", "-L", "NTFS_TEST")),
    ("exfat.raw", 64, ("mkfs.exfat", "-L", "EXFAT_TEST")),
)


def create(directory: Path) -> None:
    for _, _, command in DISKS:
        if shutil.which(command[0]) is None:
            raise RuntimeError(f"required formatter not available: {command[0]}")
    directory.mkdir(parents=True, exist_ok=True)
    if any((directory / name).exists() for name, _, _ in DISKS):
        raise FileExistsError(f"refusing to overwrite an existing disk in {directory}")
    for name, size, command in DISKS:
        path = directory / name
        with path.open("xb") as disk:
            disk.truncate(size * 1024 * 1024)
        subprocess.run([*command, str(path)], check=True)
        print(f"Created {path} ({size} MiB)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    create(parser.parse_args().directory)
