"""Install onto a private SATA disk, save a document, reboot and edit it."""
import argparse
from hashlib import sha256
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import time
import zlib

from storage_image import RECORD_BYTES, create, geometry, sparse
from verify_usb_write import click, digest, guest, point_at

START = 65 << 20
CHUNK = 1 << 20


def copy_disk(source, target):
    """Keep the unwritten parts of a large disk unallocated in its copy."""
    with source.open("rb") as stream, target.open("xb") as copy:
        sparse(copy)
        while chunk := stream.read(CHUNK):
            if any(chunk):
                copy.write(chunk)
            else:
                copy.seek(len(chunk) - 1, 1)
                copy.write(b"\0")


def check_disk(disk, files, expected):
    root_bytes, capacity, sectors = geometry(files)
    end = START + sectors * 512
    with disk.open("rb") as stream:
        prefix = stream.read(START)
        if (prefix[450] != 0xef or prefix[466] != 0xda
                or struct.unpack_from("<II", prefix, 454) != (2048, 131072)
                or struct.unpack_from("<II", prefix, 470) != (START // 512, sectors)):
            raise RuntimeError("Unexpected system/data partition boundaries")
        roots = [stream.read(root_bytes) for _ in range(2)]
        if expected is None and roots[1] != bytes(root_bytes):
            raise RuntimeError("Setup retained old alternate metadata")
        for root in roots[:1] if expected is None else roots:
            if (root[:8] != b"DOSFS01\0"
                    or zlib.crc32(root[:-4]) != struct.unpack_from("<I", root, root_bytes - 4)[0]):
                raise RuntimeError("Bad DOSFS root")
        if expected is not None:
            current = max(roots, key=lambda root: struct.unpack_from("<Q", root, 16))
            for i in range(files):
                offset = 64 + i * RECORD_BYTES
                units, = struct.unpack_from("<H", current, offset + 54)
                path = current[offset + 64:offset + 64 + 2 * units].decode("utf-16le")
                if path.lower() == r"\device\bootvolume\ssd.txt":
                    size, = struct.unpack_from("<Q", current, offset + 8)
                    bank = current[offset + 52]
                    stream.seek(START + 2 * root_bytes + (2 * i + bank) * capacity)
                    if size != len(expected) or stream.read(size) != expected:
                        raise RuntimeError("Wrong saved document")
                    break
            else:
                raise RuntimeError("Missing document")
        stream.seek(end)
        return sha256(prefix).digest(), sha256(stream.read()).digest()


def boot(folder, args, phase):
    log = folder / (phase + ".log")
    command = guest(args.iso.resolve(), log, args.kvm, desktop=True)
    if phase not in ("setup", "live", "whole"):
        # Boot only the installed disk. The common helper appends the CD at -boot.
        command = command[:command.index("-boot")]
    command += ["-device", "qemu-xhci,id=hc", "-device", "usb-kbd,bus=hc.0,port=1",
                "-device", "usb-mouse,bus=hc.0,port=2"]
    if phase == "whole":
        command += ["-drive", "if=ide,index=0,file=whole.raw,format=raw"]
    else:
        command += ["-device", "ich9-ahci,id=sata",
                    "-drive", "if=none,file=test.raw,id=ssd,format=raw",
                    "-device", "ide-hd,drive=ssd,bus=sata.0"]
    if phase == "duplicate":
        command += ["-drive", "if=none,file=clone.raw,id=clone,format=raw",
                    "-device", "ide-hd,drive=clone,bus=sata.1"]

    with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
        def send(key, pause=0.16):
            vm.stdin.write((key + "\n").encode())
            vm.stdin.flush()
            time.sleep(pause)

        def wait(pattern, timeout=30):
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                text = log.read_text(errors="replace") if log.exists() else ""
                if "panic" in text or "disk stop failed" in text:
                    break
                if re.search(pattern, text):
                    return
                if vm.poll() is not None:
                    break
                time.sleep(0.1)
            raise RuntimeError(f"Missing {pattern} in {log}\n{text[-1000:]}")

        def select(x, y):
            point_at(send, x, y)
            click(send)

        def type_text(text):
            keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}
            for c in text:
                send(f"sendkey {keys.get(c, c)} 60")

        try:
            wait("compositor present pid=", 120)
            time.sleep(1)
            if phase == "setup":
                point_at(send, 48, 408)
                for _ in range(2):
                    send("mouse_button 1", 0.06)
                    send("mouse_button 0", 0.1)
                time.sleep(1)
                select(682, 308)
                select(440, 332)
                send("screendump layout.ppm")
                select(540, 477)
                send("screendump confirm.ppm")
                select(400, 448)
                wait(r"system install disk=1 FAT32 result=Ok\(100\)", 180)
                time.sleep(0.6)
                send("screendump complete.ppm")
                select(648, 480)
            elif phase in ("duplicate", "corrupt", "orphan", "live", "whole"):
                if phase != "live":
                    wait({"duplicate": "duplicate installed DOSFS tag",
                          "whole": "whole-disk DOSFS unavailable"}.get(phase, "installed DOSFS unavailable"))
                if "mounted installed DOSFS" in log.read_text(errors="replace"):
                    raise RuntimeError("Unsafe boot store selection")
            elif phase == "removed":
                wait("mounted installed DOSFS on C:")
                send("drive_del ssd", 0.5)
            else:
                wait("mounted installed DOSFS on C:")
                send("sendkey meta_l-r 85", 1.2)
                type_text("notepad" if phase == "first" else r"notepad c:\ssd.txt")
                send("sendkey ret 80", 1.5)
                wait("window show role=4 ")
                if phase == "first":
                    type_text("persist")
                    send("sendkey ctrl-s 85", 1)
                    type_text(r"c:\ssd.txt")
                    send("sendkey ret 80", 1)
                else:
                    send("screendump reopened.ppm")
                    send("sendkey ctrl-home 80")
                    type_text("again")
                    send("sendkey ctrl-s 85", 1)
                send(f"screendump {phase}.ppm")
                send("sendkey alt-f4 80", 0.8)
            select(16, 752)
            select(136, 720)
            send("sendkey ret 80", 1)
            if phase == "removed":
                wait("C: shutdown flush failed")
            wait("shutdown processes retired")
            print(phase, "shutdown OK", flush=True)
        finally:
            if vm.poll() is None:
                vm.terminate()
                vm.wait(10)


def run(folder, args):
    print(folder, flush=True)
    # A whole-disk C: image whose only root fails its checksum.
    whole = create(folder / "whole.raw", files=30)
    with whole.open("r+b") as stream:
        stream.seek(geometry(30)[0] - 4)
        stream.write(bytes(4))
    before = digest(whole)
    boot(folder, args, "whole")
    if digest(whole) != before:
        raise RuntimeError("Modified damaged whole-disk image")
    disk = folder / "test.raw"
    root_bytes, _, sectors = geometry(args.files)
    with disk.open("xb") as stream:
        sparse(stream)
        stream.seek(START)
        stream.write(b"\xa5" * (2 * root_bytes))
        stream.seek(START + sectors * 512)
        stream.write(b"sentinel")
        stream.seek(START + sectors * 512 + CHUNK - 1)
        stream.write(b"\0")
    boot(folder, args, "setup")
    guards = check_disk(disk, args.files, None)
    for phase, contents in [("first", b"persist"), ("second", b"againpersist")]:
        boot(folder, args, phase)
        if check_disk(disk, args.files, contents) != guards:
            raise RuntimeError("Changed bytes outside DOSFS")
    # Every request fails once QEMU has dropped the disk behind C:.
    before = digest(disk)
    boot(folder, args, "removed")
    if digest(disk) != before:
        raise RuntimeError("Modified the removed disk")
    clone = folder / "clone.raw"
    copy_disk(disk, clone)
    before = digest(disk)
    for phase in ("live", "duplicate"):
        boot(folder, args, phase)
        if any(digest(path) != before for path in [disk, clone]):
            raise RuntimeError(f"Unexpected disk modification during {phase}")
    # A checksummed orphan appears after the shorter Users and ssd.txt
    # entries have been imported. Both imports must be safe to unwind.
    with disk.open("r+b") as stream:
        for i in range(2):
            stream.seek(START + i * root_bytes)
            root = bytearray(stream.read(root_bytes))
            pos = root.index(r"Users\Default".encode("utf-16le"))
            root[pos:pos + 10] = "Other".encode("utf-16le")
            struct.pack_into("<I", root, root_bytes - 4, zlib.crc32(root[:-4]))
            stream.seek(START + i * root_bytes)
            stream.write(root)
    before = digest(disk)
    boot(folder, args, "orphan")
    if digest(disk) != before:
        raise RuntimeError("Modified orphaned directory tree")
    with disk.open("r+b") as stream:
        stream.seek(START)
        stream.write(bytes(2 * root_bytes))
    before = digest(disk)
    boot(folder, args, "corrupt")
    if digest(disk) != before:
        raise RuntimeError("Modified corrupt disk")
    print("SATA Setup, two-boot Notepad edits, live media isolation and invalid store refusal passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--files", type=int, choices=(30, 320, 640), default=30,
                        help="Size the disk so that Setup creates this many DOSFS records")
    parser.add_argument("--keep", action="store_true", help="Keep private disks and screenshots")
    args = parser.parse_args()
    if args.keep:
        run(Path(tempfile.mkdtemp(prefix="deados-ssd-")), args)
    else:
        with tempfile.TemporaryDirectory(prefix="deados-ssd-") as directory:
            run(Path(directory), args)
