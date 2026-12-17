"""Boot disposable QEMU guests with root-port and hub USB fixtures and check shutdown."""
import argparse
import hashlib
import struct
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def guest(iso, log, kvm, desktop=False):
    accel = ["-accel", "kvm", "-cpu", "host"] if kvm else ["-cpu", "max"]
    return [
        "qemu-system-x86_64", "-machine", "pc,i8042=off" if desktop else "pc", *accel, "-m", "1G", "-smp", "1",
        "-vga", "std", "-global", "VGA.xres=1024", "-global", "VGA.yres=768", "-display", "none", "-monitor", "stdio" if desktop else "none", "-no-reboot",
        "-nic", "none", "-serial", f"file:{log}", "-boot", "order=d",
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
        "-device", "virtio-scsi-pci,id=scsi0",
        "-drive", f"file={iso},if=none,id=bootcd,media=cdrom,format=raw,readonly=on",
        "-device", "scsi-cd,drive=bootcd,bus=scsi0.0",
    ]


def run(folder, iso, kvm, name, extra, expected):
    log = folder / (name + ".log")
    command = guest(iso, log, kvm)
    if expected is not None:
        command += ["-device", "qemu-xhci,id=hc"]
    result = subprocess.run(command + extra, timeout=120)
    data = log.read_text(errors="replace")
    if "panic" in data:
        raise RuntimeError(data[-1800:])
    if expected is None:
        if result.returncode != 35 or "xHCI verification unavailable" not in data:
            raise RuntimeError(data[-1800:])
        print("No xHCI controller: verification correctly unavailable", flush=True)
        return
    devices = re.findall(r"USB port=(\d+) slot=(\d+) address=(\d+) speed=(\d+) id=([0-9a-f:]+)", data)
    interfaces = re.findall(r"USB slot=(\d+) interface=0 class=(\S+) interrupt_in=(\S+)", data)
    count = len(expected)
    if (result.returncode != 33 or f"xHCI devices={count} DMA stopped" not in data
            or "service=usbxhci state=Started" not in data or len(devices) != count
            or any(len({d[i] for d in devices}) != count for i in range(3))):
        raise RuntimeError(data[-1800:])
    for speed, protocol in expected:
        slots = {slot for _, slot, _, s, _ in devices if int(s) == speed}
        if not any(slot in slots and kind == protocol
                   and (not kind.startswith("03/") or endpoint == "Some(129)")
                   for slot, kind, endpoint in interfaces):
            raise RuntimeError(f"Missing {speed=} {protocol=}: {devices=} {interfaces=}")
    print(f"{name}: {devices} {interfaces}, DMA stopped", flush=True)
    return data


def storage_fixture(path):
    # 8 MiB disk with one FAT16 partition. Read through ring wrap and
    # compare a final contiguous read ending at the last LBA.
    image = bytearray(16384 * 512)
    image[450] = 6
    struct.pack_into("<II", image, 454, 2048, 14336)
    image[510:512] = b"\x55\xaa"
    start = 2048 * 512
    boot = memoryview(image)[start:start+512]
    boot[:11] = b"\xeb\x3c\x90DEADOS  "
    struct.pack_into("<HBHBHHBHHHII", boot, 11, 512, 1, 1, 2, 512, 14336, 0xf8, 56, 63, 255, 2048, 0)
    boot[36:62] = b"\x80\0\x29\x78\x56\x34\x12DEADOS USB FAT16   "
    boot[510:] = b"\x55\xaa"
    content = b"".join(f"Line {n:03d}    Read from USB mass storage.\r\n".encode() for n in range(1, 51))
    root = start + 113 * 512
    cluster = 2
    files = [(b"README  TXT", content), (b"USBTEST EXE", (ROOT / "target/user/winver.exe").read_bytes())]
    for sector in (1, 57):
        at = start + sector * 512
        image[at:at+4] = b"\xf8\xff\xff\xff"
    for index, (name, data) in enumerate(files):
        entry = root + 32 * index
        image[entry:entry+12] = name + b"\x20"
        struct.pack_into("<HI", image, entry+26, cluster, len(data))
        count = (len(data) + 511) // 512
        pos = root + 16384 + (cluster-2)*512
        if not count or pos + len(data) > len(image) - 65 * 512:
            raise RuntimeError("Bad USB test file size")
        image[pos:pos+len(data)] = data
        for sector in (1, 57):
            at = start + sector * 512
            for i in range(cluster, cluster+count):
                link = i+1 if i+1 < cluster+count else 0xffff
                struct.pack_into("<H", image, at+2*i, link)
        cluster += count
    for sector in [*range(1, 40), *range(16384 - 65, 16384)]:
        image[sector*512:(sector+1)*512] = hashlib.shake_128(struct.pack("<I", sector)).digest(512)
    with path.open("xb") as stream:
        stream.write(image)
    digest = 2166136261
    for byte in image[:40*512] + image[-65*512:]:
        digest = ((digest ^ byte) * 16777619) & 0xffffffff
    return digest, hashlib.sha256(image).digest()


def desktop(folder, kvm, receiver):
    tree = folder / "files"
    tree.mkdir()
    lines = (f"Line {i:03d}    DeadOS USB wheel test\r\n" for i in range(1, 151))
    (tree / "wheel.txt").write_bytes("".join(lines).encode("ascii"))
    iso = folder / "desktop.iso"
    subprocess.run([sys.executable, str(ROOT / "scripts/image.py"), str(ROOT),
                    "--output", str(iso), "--fixture-tree", str(tree)], check=True)
    exercise_desktop(folder, iso, kvm, hub=False)
    exercise_desktop(folder, iso, kvm, hub=True)
    exercise_storage_hotplug(folder, iso, kvm)
    if receiver:
        from usb_bot import run_storage
        from usb_receiver import run_receiver

        for failure in ("persistent", "reset stall", "command failed"):
            log = folder / ("bot-" + failure.replace(" ", "-") + ".log")
            run_storage(folder, guest(iso, log, kvm, desktop=True), log, failure=failure)
        cases = [(False, "padding"), (True, "padding"), (False, "stall"), (False, "short"), (False, "wide")]
        for standby, probe in cases:
            log = folder / ("standby.log" if standby else f"receiver-{probe}.log")
            run_receiver(folder, guest(iso, log, kvm, desktop=True), log, standby, probe)


def exercise_storage_hotplug(folder, iso, kvm):
    log = folder / "storage-hotplug.log"
    command = guest(iso, log, kvm, desktop=True) + [
        "-device", "qemu-xhci,id=hc",
        "-device", "usb-kbd,bus=hc.0,port=1",
        "-device", "usb-mouse,bus=hc.0,port=2",
    ]
    first = folder / "usb.raw"
    second = folder / "replacement.raw"
    # Same capacity, FAT serial, file IDs and lengths, different bytes.
    replacement = first.read_bytes().replace(b"Read from USB mass storage.", b"Data from replacement disk.")
    with second.open("xb") as stream:
        stream.write(replacement)
    disks = {"first": first, "second": second}
    hashes = [hashlib.sha256(p.read_bytes()).digest() for p in disks.values()]
    for name, path in disks.items():
        command += ["-drive", f"if=none,id={name},file={path},format=raw,readonly=on"]
    with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
        def send(key, pause=0.15):
            vm.stdin.write((key + "\n").encode())
            vm.stdin.flush()
            time.sleep(pause)

        def wait(pattern, offset=0, timeout=15):
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                text = log.read_text(errors="replace") if log.exists() else ""
                if vm.poll() is not None or "panic" in text or "USB hotplug stopped" in text:
                    break
                match = re.compile(pattern).search(text, offset)
                if match:
                    return match
                time.sleep(0.1)
            raise RuntimeError(f"Missing {pattern} in {log}\n{text[-1100:]}")

        def shot(name):
            send(f"screendump {name}.ppm", 0.4)
            return (folder / f"{name}.ppm").read_bytes().split(b"\n", 3)[3]

        try:
            wait("compositor present pid=", timeout=120)
            time.sleep(1)

            def activate():
                for _ in range(2):
                    send("mouse_button 1", 0.06)
                    send("mouse_button 0", 0.08)
                time.sleep(0.7)

            def second_icon(name):
                pixels = shot(name)
                return [pixels[(y*1024+356)*3:(y*1024+456)*3] for y in range(192, 257)]

            for _ in range(6):
                send("mouse_move -90 -90", 0.08)
            send("mouse_move 24 13", 0.1)
            activate()
            empty = second_icon("usb-empty")
            images = []
            for name in disks:
                start = len(log.read_text(errors="replace"))
                send(f"device_add usb-storage,id={name}stick,drive={name},bus=hc.0,port=4")
                wait("disk D: format=Fat16 sectors=14336 mounted=true writable=false", start)
                time.sleep(0.8)
                mounted = second_icon("usb-mounted-" + name)
                if mounted == empty:
                    raise RuntimeError("My Computer did not show the inserted drive")
                for _ in range(3):
                    send("mouse_move 60 30", 0.1)
                activate()
                for _ in range(3):
                    send("mouse_move -60 -30", 0.1)
                if second_icon("usb-directory-" + name) in (empty, mounted):
                    raise RuntimeError("My Computer did not open the USB directory")
                send("sendkey meta_l-r 85", 1.2)
                keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}
                for c in r"notepad.exe d:\readme.txt":
                    send(f"sendkey {keys.get(c, c)} 60", 0.17)
                send("sendkey ret 80", 2)
                editor = wait(r"desktop PE role=4 pid=(\d+) ", start).group(1)
                pixels = shot("usb-" + name)
                images.append([pixels[(y*1024+330)*3:(y*1024+480)*3] for y in range(215, 306)])
                send("sendkey alt-f4 80", 0.6)
                wait(f"desktop process exited pid={editor} status=0", start)
                if name == "first":
                    # Unplug with a live image on the volume, then retire it.
                    launch = len(log.read_text(errors="replace"))
                    send("sendkey meta_l-r 85", 1.2)
                    for c in r"d:\usbtest.exe":
                        send(f"sendkey {keys.get(c, c)} 60", 0.17)
                    send("sendkey ret 80", 1)
                    app = wait(r"desktop PE role=4 pid=(\d+) ", launch).group(1)
                send(f"device_del {name}stick", 0.6)
                if name == "first":
                    wait("USB released slot=", launch)
                    shot("usb-unplug-running")
                    if "USB storage removed" in log.read_text(errors="replace")[launch:]:
                        raise RuntimeError("Drive letter released with an image still running")
                    send("sendkey ret 80", 0.7)
                    retired = wait(f"desktop process exited pid={app} status=0 mappings_retired=true", launch)
                    start = retired.end()
                wait("USB storage removed", start)
                time.sleep(0.7)
                if second_icon("usb-removed-" + name) != empty:
                    raise RuntimeError("My Computer retained the removed drive")
            if images[0] == images[1] or any(not any(b"\0\0\0" in row for row in img) for img in images):
                raise RuntimeError("Missing or stale replacement text")
            if hashes != [hashlib.sha256(p.read_bytes()).digest() for p in disks.values()]:
                raise RuntimeError("USB fixture changed")
            print("USB storage hotplug: two independent disks reused D: with distinct file contents", flush=True)
        finally:
            vm.terminate()
            try:
                vm.wait(5)
            except subprocess.TimeoutExpired:
                vm.kill()


def exercise_wheel(folder, send):
    send("sendkey meta_l-r 85", 1.2)
    keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}
    for c in r"notepad.exe d:\readme.txt":
        send(f"sendkey {keys.get(c, c)} 60", 0.18)
    send("sendkey ret 80", 2)

    check_wheel(folder, "wheel", lambda name: send(f"screendump {name}.ppm", 0.5),
                lambda delta: send(f"mouse_move 0 0 {delta}", 0.6))


def check_wheel(folder, prefix, screenshot, scroll):
    def capture(stage):
        name = f"{prefix}-{stage}"
        screenshot(name)
        data = (folder / f"{name}.ppm").read_bytes()
        header = b"P6\n1024 768\n255\n"
        if not data.startswith(header) or len(data) != len(header) + 1024 * 768 * 3:
            raise RuntimeError(f"Unexpected screen format for {name}")
        # Compare the numbered text, avoiding the blinking caret, cursor
        # and clock. The default Notepad font has a 13-pixel row height.
        pixels = data[len(header):]
        return [pixels[(y * 1024 + 288) * 3:(y * 1024 + 400) * 3] for y in range(215, 306)]

    top = capture("top")
    scroll(-1)
    down = capture("down")
    scroll(1)
    back = capture("back")
    if top == down or down[:-39] != top[39:] or back != top:
        raise RuntimeError("Notepad did not scroll three rows down and back")
    print(f"USB {prefix}: Notepad scrolled three rows down and back", flush=True)


def exercise_browser(send, wait_for, log):
    def activate(name):
        for _ in range(2):
            send("mouse_button 1", 0.06)
            send("mouse_button 0", 0.08)
        time.sleep(0.8)
        send(f"screendump {name}.ppm", 0.3)

    send("sendkey alt-f4 80", 1)  # close Notepad
    for _ in range(6):
        send("mouse_move -90 -90", 0.08)
    send("mouse_move 24 13", 0.1)
    activate("drives")
    for _ in range(3):
        send("mouse_move 60 30", 0.1)
    activate("usb-folder")  # second drive, D:
    start = len(log.read_text(errors="replace"))
    activate("usb-exe")  # second file, USBTEST.EXE
    pid = wait_for(r"desktop PE role=4 pid=(\d+) ", start).group(1)
    send("sendkey ret 80", 0.6)
    wait_for(f"desktop process exited pid={pid} status=0 mappings_retired=true")
    send("sendkey alt-f4 80", 0.6)
    slot = wait_for(r"USB storage slot=(\d+) LUN=0").group(1)
    start = len(log.read_text(errors="replace"))
    send("device_del storage", 0.5)
    wait_for(rf"USB released slot={slot}\b", start)
    send("sendkey meta_l-r 85", 1)
    wait_for("desktop PE role=1 ", start)
    send("sendkey esc 85", 0.5)
    print("USB desktop: opened D: in My Computer, ran USBTEST.EXE and removed the disk", flush=True)


def exercise_spares(send, wait_for, about_pid, keyboard, mouse):
    # Keep both direct devices active while plugging in spares on a hub.
    send("device_add usb-hub,id=spares,bus=hc.0,port=2,ports=8,port-power=on", 0.6)
    hub = wait_for(r"USB hub slot=(\d+) ports=8 ")
    slots = {}
    for name, kind, port in [("unused", "kbd", 1), ("key2", "kbd", 8), ("mouse2", "mouse", 4)]:
        send(f"device_add usb-{kind},id={name},bus=hc.0,port=2.{port},usb_version=1", 0.4)
        match = wait_for(rf"USB port=\d+ slot=(\d+) .* downstream={port}\b", hub.end())
        slots[name] = match.group(1)
    # Discard one waiting keyboard just before the active one disappears.
    # A stale slot must never be selected for an EP0 request.
    send("device_del unused", 0)
    send("device_del kbd", 0.4)
    wait_for(rf"USB released slot={slots['unused']}\b", hub.end())
    wait_for(rf"(?s)USB HID Keyboard stopped.*USB HID keyboard ready slot={slots['key2']}\b", hub.end())
    send("device_del pointer", 0.4)
    wait_for(rf"(?s)USB HID Mouse stopped.*USB HID mouse ready slot={slots['mouse2']}\b", hub.end())
    # From About (240,608) to OK (409,322), ending with a one-count move.
    for dx, dy in [(30, -54), (30, -45), (24, -44), (1, 0)]:
        send(f"mouse_move {dx} {dy}", 0.15)
    send("screendump spare-pointer.ppm", 0.3)
    send("mouse_button 1", 0.15)
    send("mouse_button 0", 0.4)
    wait_for(f"desktop process exited pid={about_pid} status=0 ", hub.end())
    send("sendkey meta_l-r 85", 1)
    pid = wait_for(r"desktop PE role=1 pid=(\d+) ", hub.end()).group(1)

    # Reconnect the originals as spares. Removing the entire hub must
    # hand both channels back without a second physical reconnect.
    send("device_add " + keyboard, 0.5)
    send("device_add " + mouse, 0.5)
    wait_for(r"(?s)downstream=0.*downstream=0", hub.end())
    send("device_del spares", 0.4)
    removed = wait_for("USB hub disconnected root=", hub.end())
    for kind in ("keyboard", "mouse"):
        wait_for(f"USB HID {kind} ready", removed.end())
    send("sendkey esc 85", 0.7)
    wait_for(f"desktop process exited pid={pid} ", removed.end())
    print("USB standby: removed unused keyboard, handed both channels to hub and back", flush=True)


def exercise_desktop(folder, iso, kvm, hub):
    prefix = "hub-" if hub else ""
    log = folder / (prefix + "desktop.log")
    devices = [
        "-device", "qemu-xhci,id=hc",
        "-device", "usb-hub,id=hub,bus=hc.0,port=1,ports=8,port-power=on",
        "-device", "usb-kbd,id=kbd,bus=hc.0,port=1.8,usb_version=1",
        "-device", "usb-mouse,id=pointer,bus=hc.0,port=1.1,usb_version=1",
    ] if hub else [
        # Put the keyboard at the far end of the expanded USB 2 range.
        "-device", "qemu-xhci,id=hc,p2=8,p3=8",
        "-device", "usb-kbd,id=kbd,bus=hc.0,port=8",
        "-device", "usb-mouse,id=pointer,bus=hc.0,port=1",
    ]
    disk = folder / "usb.raw"
    if hub:
        # Exercise an unpartitioned FAT volume as well.
        volume = bytearray(disk.read_bytes()[2048*512:])
        struct.pack_into("<I", volume, 28, 0)
        disk = folder / "whole.raw"
        with disk.open("xb") as stream:
            stream.write(volume)
    original = hashlib.sha256(disk.read_bytes()).digest()
    command = guest(iso, log, kvm, desktop=True) + devices + [
        "-drive", f"if=none,id=stick,file={disk},format=raw,readonly=on",
        "-device", "usb-storage,id=storage,drive=stick,bus=hc.0,port=4",
    ]
    with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
        def wait_for(pattern, start=0):
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                data = log.read_text(errors="replace") if log.exists() else ""
                if (vm.poll() is not None or "panic" in data or "input refused" in data
                        or "USB hotplug stopped" in data or "USB hub stopped" in data
                        or "USB standby failed" in data or "USB attach failed" in data):
                    break
                match = re.compile(pattern).search(data, start)
                if match:
                    return match
                time.sleep(0.1)
            raise RuntimeError(f"Missing {pattern!r} in {log}\n{data[-1200:]}")

        def send(command, delay):
            vm.stdin.write((command + "\n").encode())
            vm.stdin.flush()
            time.sleep(delay)

        try:
            wait_for("input ready keyboard=usb mouse=usb polling=true")
            if hub:
                hub_slot = wait_for(r"USB hub slot=(\d+) ports=8 ").group(1)
                for port, kind in [(8, "keyboard"), (1, "mouse")]:
                    slot = wait_for(rf"USB port=\d+ slot=(\d+) .* downstream={port}").group(1)
                    wait_for(f"USB HID {kind} ready slot={slot} ")
            wait_for("compositor present pid=")
            wait_for("service=usbstor state=Started")
            wait_for(f"disk D: format=Fat16 sectors=14336 mounted=true writable=false partition={str(not hub).lower()}")
            time.sleep(2)
            send("sendkey meta_l-r 85", 1)
            run = wait_for("desktop PE role=1 ")
            time.sleep(1)
            # Exercise several keyboard ring wraps, including shifted input.
            keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot"}
            program = r"c:\windows\system32\winver.exe" if hub else r"d:\usbtest.exe"
            for c in program:
                send(f"sendkey {keys.get(c, c)} 60", 0.18)
            send(f"screendump {prefix}typing.ppm", 0.3)
            send("sendkey ret 80", 1)
            pid = wait_for(r"desktop PE role=[24] pid=(\d+) ", run.end()).group(1)
            time.sleep(1)
            # Remove the keyboard first. The mouse must still be able to
            # close Winver, even when both devices share one root port.
            send("device_del kbd", 0.3)
            wait_for("USB HID Keyboard stopped")
            # Cross a mouse ring wrap moving from the 1024x768 screen
            # center to Winver's OK button at (409, 322).
            for _ in range(17):
                send("mouse_move -6 -3", 0.1)
            send("mouse_move -1 -6", 0.1)
            send("mouse_move 0 -5", 0.3)
            send(f"screendump {prefix}pointer.ppm", 0.3)
            send("mouse_button 1", 0.3)
            send("mouse_button 0", 0.3)
            wait_for(f"desktop process exited pid={pid} status=0 mappings_retired=true")
            send(f"screendump {prefix}closed.ppm", 0.3)
            send("device_del pointer", 0.3)
            wait_for("USB HID Mouse stopped")
            # Reuse the two ports. Require fresh completions, then exercise
            # both devices. A ready marker alone does not prove input works.
            send("device_add " + devices[-3], 0.4)
            send("device_add " + devices[-1], 0.4)
            for channel in ("Keyboard", "Mouse"):
                wait_for(rf"(?s)USB HID {channel} stopped.*USB released slot=.*USB HID {channel.lower()} ready")
            send("sendkey meta_l-r 85", 1)
            run_pid = wait_for(r"(?s)USB HID Keyboard stopped.*desktop PE role=1 pid=(\d+) ").group(1)
            send("sendkey esc 85", 0.7)
            wait_for(f"desktop process exited pid={run_pid} ")
            # From Winver's former OK button to Start. Visit three sibling
            # menus without reopening Start, then enter Programs diagonally.
            # Larger relative reports have 2x gain, small ones stay 1:1.
            for _ in range(4):
                send("mouse_move -45 50", 0.1)
            send("mouse_move -11 16", 0.1)
            send("mouse_move -1 0", 0.1)
            send("mouse_button 1", 0.15)
            send("mouse_button 0", 0.6)
            send("mouse_move 31 -50", 0.1)
            send("mouse_move 0 -50", 0.1)
            send("mouse_move 0 -33", 0.15)

            def check_row(name, y):
                # Sample the unobstructed highlight just left of the icon.
                path = folder / f"{prefix}{name}.ppm"
                send(f"screendump {path.name}", 0.2)
                data = path.read_bytes()
                header = b"P6\n1024 768\n255\n"
                at = len(header) + (y * 1024 + 32) * 3
                if not data.startswith(header) or data[at:at+3] != bytes([10, 36, 106]):
                    raise RuntimeError(f"Slow or incorrect menu selection in {path}")

            check_row("programs", 488)
            send("mouse_move 0 16", 0.15)
            check_row("documents", 520)
            # Ongoing small movements must not restart a hover timer.
            for _ in range(8):
                send("mouse_move 1 4", 0.05)
            time.sleep(0.1)
            check_row("settings", 552)
            send("mouse_move -4 -32", 0.15)
            check_row("programs-again", 488)
            # About DeadOS follows the Gears entry in Programs.
            send("mouse_move 50 50", 0.04)
            send("mouse_move 26 10", 0.3)
            send("mouse_button 1", 0.15)
            send("mouse_button 0", 0.6)
            about_pid = wait_for(r"(?s)USB HID Mouse stopped.*desktop PE role=2 pid=(\d+) ").group(1)
            if hub:
                send("device_del hub", 0.3)
                wait_for("USB hub disconnected root=")
                wait_for(rf"(?s)USB hub disconnected root=.*USB released slot={hub_slot}\b")
            else:
                exercise_spares(send, wait_for, about_pid, devices[-3], devices[-1])
                wait_for("USB mouse wheel=true")
                exercise_wheel(folder, send)
                exercise_browser(send, wait_for, log)
            if hashlib.sha256(disk.read_bytes()).digest() != original:
                raise RuntimeError("The read-only USB fixture changed")
            mode = "hub" if hub else "root ports"
            print(f"USB-only desktop ({mode}): Winver, unplug, reconnect, Run and Start menu passed", flush=True)
        finally:
            vm.terminate()
            try:
                vm.wait(5)
            except subprocess.TimeoutExpired:
                vm.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--receiver", action="store_true",
                        help="also test BOT recovery and a composite HID receiver (requires QEMU usb-redir)")
    args = parser.parse_args()
    folder = Path(tempfile.mkdtemp(prefix="xhci-", dir=ROOT / "target"))
    print(folder, flush=True)
    iso = folder / "verification.iso"
    subprocess.run([sys.executable, str(ROOT / "scripts/image.py"), str(ROOT),
                    "--output", str(iso), "--verify-xhci"], check=True)
    run(folder, iso, args.kvm, "absent", [], None)
    run(folder, iso, args.kvm, "empty", [], [])
    # Include the extra eight-byte device descriptor read at full speed.
    # The desktop exercise below wraps the event and both transfer rings.
    disk = folder / "usb.raw"
    digest, original = storage_fixture(disk)
    data = run(folder, iso, args.kvm, "mixed", [
        "-device", "usb-kbd,bus=hc.0,port=1,usb_version=1",
        "-device", "usb-mouse,bus=hc.0,port=2",
        "-drive", f"if=none,id=stick,file={disk},format=raw,readonly=on",
        "-device", "usb-storage,bus=hc.0,port=3,drive=stick",
    ], [(1, "03/01/01"), (3, "03/01/02"), (4, "08/06/50")])
    if (f"USB storage verified sectors=16384 digest={digest:08x}" not in data
            or "start=2048 sectors=14336 format=Fat16" not in data
            or hashlib.sha256(disk.read_bytes()).digest() != original):
        raise RuntimeError(f"USB storage check failed, expected {digest:08x}\n{data[-1800:]}")
    print("USB storage: read-only FAT16 discovery and 105 sectors verified", flush=True)
    if args.receiver:
        from usb_bot import run_storage
        log = folder / "bot.log"
        run_storage(folder, guest(iso, log, args.kvm), log, digest)
    desktop(folder, args.kvm, args.receiver)


if __name__ == "__main__":
    main()
