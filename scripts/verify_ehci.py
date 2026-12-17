"""Check read-only EHCI storage on disposable disks with no PS/2 input."""
import argparse
import hashlib
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import time

from verify_xhci import ROOT, guest, storage_fixture


def devices(disk):
    return [
        "-device", "usb-ehci,id=hc",
        "-device", "usb-kbd,id=keyboard,bus=hc.0,port=1",
        "-device", "usb-mouse,id=pointer,bus=hc.0,port=2",
        "-drive", f"file={disk},format=raw,if=none,id=stick,readonly=on",
        "-device", "usb-storage,id=storage,drive=stick,bus=hc.0,port=4",
    ]


def image(iso, *options):
    subprocess.run([sys.executable, "-B", str(ROOT / "scripts/image.py"), str(ROOT),
                    "--output", str(iso), *options], check=True)


def check_reads(folder, disk, digest, kvm):
    iso = folder / "verification.iso"
    image(iso, "--verify-ehci")
    log = folder / "verification.log"
    cmd = guest(iso, log, kvm, desktop=True) + devices(disk)
    result = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, timeout=120)
    data = log.read_text(errors="replace")
    if (result.returncode != 33 or "panic" in data
            or f"EHCI verified sectors=16384 digest={digest:08x} ejected" not in data
            or "EHCI halted, bus mastering disabled" not in data
            or "EHCI verified disks=1 DMA stopped" not in data):
        raise RuntimeError(data[-2000:])
    print(f"Passed EHCI read digest {digest:08x}, bounds, write rejection, eject and stop", flush=True)


def desktop(folder, disk, kvm):
    tree = folder / "empty"
    tree.mkdir()
    iso = folder / "desktop.iso"
    image(iso, "--fixture-tree", str(tree))
    log = folder / "desktop.log"
    cmd = guest(iso, log, kvm, desktop=True) + devices(disk)
    # Same port, different geometry and filename. An old cached mount
    # cannot satisfy the second launch.
    other = folder / "replacement.raw"
    volume = bytearray(disk.read_bytes()[2048*512:])
    struct.pack_into("<I", volume, 28, 0)
    volume[113*512+32:113*512+43] = b"NEWTEST EXE"
    other.write_bytes(volume)
    cmd += ["-drive", f"file={other},format=raw,if=none,id=other,readonly=on"]
    with subprocess.Popen(cmd, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
        def wait(pattern, offset=0):
            deadline = time.monotonic() + 90
            data = ""
            while time.monotonic() < deadline:
                data = log.read_text(errors="replace") if log.exists() else ""
                if vm.poll() is not None or "panic" in data or "EHCI hotplug stopped" in data:
                    break
                match = re.compile(pattern).search(data, offset)
                if match:
                    return match
                time.sleep(0.1)
            raise RuntimeError(f"Missing {pattern}\n{data[-2000:]}")

        def send(command, delay=0.2):
            vm.stdin.write((command + "\n").encode())
            vm.stdin.flush()
            time.sleep(delay)

        try:
            wait("EHCI devices=3 keyboard=true mouse=true")
            wait("disk D: format=Fat16 sectors=14336 mounted=true writable=false partition=true")
            wait("compositor present pid=")
            time.sleep(1)
            send("sendkey meta_l-r 85", 1)
            run = wait("desktop PE role=1 ")
            keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot"}
            for c in r"d:\usbtest.exe":
                send(f"sendkey {keys.get(c, c)} 60")
            send("sendkey ret 80", 1)
            pid = wait(r"desktop PE role=[24] pid=(\d+) ", run.end()).group(1)
            send("sendkey alt-f4 80")
            wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            send("device_del storage")
            removed = wait(r"USB storage removed slot=\d+ letters=0x1")
            # Keyboard and mouse share the controller with the removed disk.
            send("sendkey meta_l-r 85", 1)
            pid = wait(r"desktop PE role=1 pid=(\d+) ", removed.end()).group(1)
            for x, y in [(-75, 75), (-75, 75), (-4, 7)]:
                send(f"mouse_move {x} {y}")
            send("mouse_button 1")
            send("mouse_button 0")
            wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            send("device_del keyboard")
            send("device_del pointer")
            wait("EHCI detached mask=0x1", removed.end())
            wait("EHCI detached mask=0x2", removed.end())
            send("device_add usb-kbd,id=k2,bus=hc.0,port=1", 0.02)
            send("device_add usb-mouse,id=m2,bus=hc.0,port=2", 0.02)
            send("device_add usb-storage,id=replacement,drive=other,bus=hc.0,port=4")
            wait(r"EHCI attached generation=\d+ keyboard=true mouse=true", removed.end())
            mounted = wait("disk D: format=Fat16 sectors=14336 mounted=true writable=false partition=false", removed.end())
            send("sendkey meta_l-r 85", 1)
            run = wait("desktop PE role=1 ", mounted.end())
            for c in r"d:\newtest.exe":
                send(f"sendkey {keys.get(c, c)} 60")
            send("sendkey ret 80", 1)
            pid = wait(r"desktop PE role=[24] pid=(\d+) ", run.end()).group(1)
            send("sendkey alt-f4 80")
            closed = wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            send("sendkey meta_l-r 85", 1)
            pid = wait(r"desktop PE role=1 pid=(\d+) ", closed.end()).group(1)
            # Pointer stayed on Cancel when the previous mouse disconnected.
            send("mouse_button 1")
            send("mouse_button 0")
            wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            if other.read_bytes() != volume:
                raise RuntimeError("The replacement disk changed")
            print("Passed EHCI FAT16 launch, unplug, HID reconnection and disk replacement", flush=True)
        finally:
            vm.terminate()
            try:
                vm.wait(5)
            except subprocess.TimeoutExpired:
                vm.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kvm", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ehci-", dir=ROOT / "target") as work:
        folder = Path(work)
        disk = folder / "usb.raw"
        digest, original = storage_fixture(disk)
        check_reads(folder, disk, digest, args.kvm)
        desktop(folder, disk, args.kvm)
        if hashlib.sha256(disk.read_bytes()).digest() != original:
            raise RuntimeError("The read-only USB fixture changed")
