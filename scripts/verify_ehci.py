"""Check EHCI storage, wheel input and standby devices without PS/2 input."""
import argparse
import hashlib
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import time

from verify_xhci import ROOT, check_wheel, guest, storage_fixture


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
                if (vm.poll() is not None or "panic" in data or "EHCI hotplug stopped" in data
                        or "EHCI standby failed" in data):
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

        def shown(process):
            window = wait(r"window geometry hwnd=(\d+) rect=[^ ]+ parent=0 ", process.end())
            wait(rf"window show role=\d+ hwnd={window.group(1)} ", window.end())
            time.sleep(0.5)
            return process.group(1)

        def open_run(offset):
            send("sendkey meta_l-r 85", 1)
            run = wait(r"desktop PE role=1 pid=(\d+) ", offset)
            shown(run)
            return run

        def launch(path, offset):
            run = open_run(offset)
            keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}
            for c in path:
                send(f"sendkey {keys.get(c, c)} 85", 0.28)
            send("sendkey ret 80", 1)
            return shown(wait(r"desktop PE role=[24] pid=(\d+) ", run.end()))

        try:
            wait("EHCI devices=3 keyboard=true mouse=true")
            wait("EHCI mouse ready addr=2 wheel=true")
            wait("disk D: format=Fat16 sectors=14336 mounted=true writable=false partition=true")
            desktop_ready = wait("compositor present pid=")
            # Fill the three free ports. Removing the first waiting keyboard
            # must not leave a stale address ahead of the actual replacement.
            offset = desktop_ready.end()
            for port, kind, name in [(3, "kbd", "unused"), (5, "kbd", "spare"), (6, "mouse", "wheel")]:
                send(f"device_add usb-{kind},id={name},bus=hc.0,port={port}")
                offset = wait("EHCI attached generation=", offset).end()
            send("device_del unused")
            wait("EHCI detached mask=0x8", offset)
            send("device_del keyboard")
            wait("EHCI keyboard ready addr=5", offset)
            send("device_del pointer")
            ready = wait("EHCI mouse ready addr=6 wheel=true", offset)
            pid = launch(r"notepad.exe d:\readme.txt", ready.end())
            # The top-level show precedes the edit control's first paint.
            # Allow the document loaded from USB to reach the compositor.
            time.sleep(2)
            check_wheel(folder, "ehci", lambda name: send(f"screendump {name}.ppm", 0.5),
                        lambda delta: send(f"mouse_move 0 0 {delta}", 1))
            send("sendkey alt-f4 80")
            closed = wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            print("Passed EHCI spare keyboard and mouse takeover", flush=True)
            pid = launch(r"d:\usbtest.exe", closed.end())
            send("sendkey alt-f4 80")
            wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            send("device_del storage")
            removed = wait(r"USB storage removed slot=\d+ letters=0x1")
            # Keyboard and mouse share the controller with the removed disk.
            pid = open_run(removed.end()).group(1)
            for x, y in [(-75, 75), (-75, 75), (-4, 7)]:
                send(f"mouse_move {x} {y}")
            send("mouse_button 1")
            send("mouse_button 0")
            wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            send("device_del spare")
            send("device_del wheel")
            wait("EHCI detached mask=0x10", removed.end())
            wait("EHCI detached mask=0x20", removed.end())
            send("device_add usb-kbd,id=k2,bus=hc.0,port=1", 0.02)
            send("device_add usb-mouse,id=m2,bus=hc.0,port=2", 0.02)
            send("device_add usb-storage,id=replacement,drive=other,bus=hc.0,port=4")
            wait(r"EHCI attached generation=\d+ keyboard=true mouse=true", removed.end())
            mounted = wait("disk D: format=Fat16 sectors=14336 mounted=true writable=false partition=false", removed.end())
            pid = launch(r"d:\newtest.exe", mounted.end())
            send("sendkey alt-f4 80")
            closed = wait(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            pid = open_run(closed.end()).group(1)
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
