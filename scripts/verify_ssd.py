"""Install onto a private SATA disk, save a document, reboot and edit it."""
import argparse
from hashlib import sha256
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import time
import zlib

from storage_image import CAPACITY, RECORD_BYTES, ROOT_BYTES
from verify_usb_write import click, digest, guest, point_at

START = 65 << 20
END = START + 2 * ROOT_BYTES + 60 * CAPACITY


def check_disk(disk, expected):
    with disk.open("rb") as stream:
        prefix = stream.read(START)
        if (prefix[450] != 0xef or prefix[466] != 0xda
                or struct.unpack_from("<II", prefix, 454) != (2048, 131072)
                or struct.unpack_from("<II", prefix, 470) != (START // 512, (END - START) // 512)):
            raise RuntimeError("Unexpected system/data partition boundaries")
        roots = [stream.read(ROOT_BYTES) for _ in range(2)]
        if expected is None and roots[1] != bytes(ROOT_BYTES):
            raise RuntimeError("Setup retained old alternate metadata")
        for root in roots[:1] if expected is None else roots:
            if (root[:8] != b"DOSFS01\0"
                    or zlib.crc32(root[:-4]) != struct.unpack_from("<I", root, ROOT_BYTES - 4)[0]):
                raise RuntimeError("Bad DOSFS root")
        if expected is not None:
            current = max(roots, key=lambda root: struct.unpack_from("<Q", root, 16))
            for i in range(30):
                offset = 64 + i * RECORD_BYTES
                units, = struct.unpack_from("<H", current, offset + 54)
                path = current[offset + 64:offset + 64 + 2 * units].decode("utf-16le")
                if path.lower() == r"\device\bootvolume\ssd.txt":
                    size, = struct.unpack_from("<Q", current, offset + 8)
                    bank = current[offset + 52]
                    stream.seek(START + 2 * ROOT_BYTES + (2 * i + bank) * CAPACITY)
                    if size != len(expected) or stream.read(size) != expected:
                        raise RuntimeError("Wrong saved document")
                    break
            else:
                raise RuntimeError("Missing document")
        stream.seek(END)
        return sha256(prefix).digest(), sha256(stream.read()).digest()


def boot(folder, args, phase):
    log = folder / (phase + ".log")
    command = guest(args.iso.resolve(), log, args.kvm, desktop=True)
    if phase not in ("setup", "live"):
        # Boot only the installed disk. The common helper appends the CD at -boot.
        command = command[:command.index("-boot")]
    command += ["-device", "qemu-xhci,id=hc", "-device", "usb-kbd,bus=hc.0,port=1",
                "-device", "usb-mouse,bus=hc.0,port=2", "-device", "ich9-ahci,id=sata",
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
            elif phase in ("duplicate", "corrupt", "orphan", "live"):
                if phase != "live":
                    wait("duplicate installed DOSFS tag" if phase == "duplicate" else "installed DOSFS unavailable")
                if "mounted installed DOSFS" in log.read_text(errors="replace"):
                    raise RuntimeError("Unsafe boot store selection")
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
            wait("shutdown processes retired")
            print(phase, "shutdown OK", flush=True)
        finally:
            if vm.poll() is None:
                vm.terminate()
                vm.wait(10)


def run(folder, args):
    print(folder, flush=True)
    disk = folder / "test.raw"
    with disk.open("xb") as stream:
        stream.truncate(160 << 20)
        stream.seek(START)
        stream.write(b"\xa5" * (2 * ROOT_BYTES))
        stream.seek(END)
        stream.write(b"sentinel")
    boot(folder, args, "setup")
    guards = check_disk(disk, None)
    for phase, contents in [("first", b"persist"), ("second", b"againpersist")]:
        boot(folder, args, phase)
        if check_disk(disk, contents) != guards:
            raise RuntimeError("Changed bytes outside DOSFS")
    clone = folder / "clone.raw"
    shutil.copyfile(disk, clone)
    before = digest(disk)
    for phase in ("live", "duplicate"):
        boot(folder, args, phase)
        if any(digest(path) != before for path in [disk, clone]):
            raise RuntimeError(f"Unexpected disk modification during {phase}")
    # A checksummed orphan appears after the shorter Users and ssd.txt
    # entries have been imported. Both imports must be safe to unwind.
    with disk.open("r+b") as stream:
        for i in range(2):
            stream.seek(START + i * ROOT_BYTES)
            root = bytearray(stream.read(ROOT_BYTES))
            pos = root.index(r"Users\Default".encode("utf-16le"))
            root[pos:pos + 10] = "Other".encode("utf-16le")
            struct.pack_into("<I", root, ROOT_BYTES - 4, zlib.crc32(root[:-4]))
            stream.seek(START + i * ROOT_BYTES)
            stream.write(root)
    before = digest(disk)
    boot(folder, args, "orphan")
    if digest(disk) != before:
        raise RuntimeError("Modified orphaned directory tree")
    with disk.open("r+b") as stream:
        stream.seek(START)
        stream.write(bytes(2 * ROOT_BYTES))
    before = digest(disk)
    boot(folder, args, "corrupt")
    if digest(disk) != before:
        raise RuntimeError("Modified corrupt disk")
    print("SATA Setup, two-boot Notepad edits, live media isolation and invalid store refusal passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--keep", action="store_true", help="Keep private disks and screenshots")
    args = parser.parse_args()
    if args.keep:
        run(Path(tempfile.mkdtemp(prefix="deados-ssd-")), args)
    else:
        with tempfile.TemporaryDirectory(prefix="deados-ssd-") as directory:
            run(Path(directory), args)
