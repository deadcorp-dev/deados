"""Private development media provisioning. Never clone or restore a used seed."""
import hmac
import os
from pathlib import Path
import secrets
import struct
import subprocess


def seed_record():
    seed = secrets.token_bytes(48)
    return b"DLSEED01" + seed + hmac.digest(seed, b"DLSEED01", "sha256")


def private_file(path, data):
    with os.fdopen(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY |
                          getattr(os, "O_BINARY", 0), 0o600), "wb") as file:
        file.write(data)
        file.flush()
        os.fsync(file.fileno())


def scratch(work: Path, usb=False):
    """Only for the verifier. Create a new, disposable QEMU volume."""
    volume = work / "lab.raw"
    with volume.open("xb") as file:
        file.truncate(128 * 1024 * 1024)
    subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", *(["-h", "2048"] if usb else []),
                    volume], check=True)
    seed = work / "LAB.SEED"
    private_file(seed, seed_record())
    subprocess.run(["mcopy", "-i", volume, seed, "::LAB.SEED"], check=True)
    if (work / "LAB.PSK").exists():
        subprocess.run(["mcopy", "-i", volume, work / "LAB.PSK", "::LAB.PSK"], check=True)
    if usb:
        # A non-bootable primary FAT32 partition, with guard bytes outside
        # the only extent the filesystem is allowed to modify.
        prefix = bytearray(1024 * 1024)
        prefix[450] = 0x0c
        struct.pack_into("<II", prefix, 454, 2048, volume.stat().st_size // 512)
        prefix[510:512] = bytes.fromhex("55aa")
        prefix[512:] = b"Z" * (len(prefix)-512)
        device = work / "stick.raw"
        with device.open("xb") as file:
            file.write(prefix)
            file.write(volume.read_bytes())
            file.write(b"A" * 4096)
        return ["-drive", f"file={device},format=raw,if=none,id=stick",
                "-device", "usb-ehci,id=hc", "-device", "usb-storage,bus=hc.0,port=4,drive=stick"]
    return ["-drive", f"file={volume},format=raw,if=none,id=work",
            "-device", "virtio-blk-pci,drive=work,disable-modern=on"]


def check_seed(work):
    if (work / "stick.raw").exists():
        raw = (work / "stick.raw").read_bytes()
        if raw[512:1048576] != b"Z" * (1048576 - 512) or raw[-4096:] != b"A" * 4096:
            raise RuntimeError("Write outside USB partition")
        (work / "lab.raw").write_bytes(raw[1048576:-4096])
        print("USB partition guards intact", flush=True)
    current = subprocess.check_output(["mtype", "-i", work / "lab.raw", "::LAB.SEED"])
    old = (work / "LAB.SEED").read_bytes()
    if (len(current) != 88 or current[:8] != b"DLSEED01" or current[8:56] == old[8:56]
            or current[56:] != hmac.digest(current[8:56], current[:8], "sha256")):
        raise RuntimeError("Seed did not advance on disk")
    print("Verified persistent seed rotation", flush=True)
