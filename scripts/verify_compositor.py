"""Measure a diskless 1024x768 desktop ISO with QEMU on Linux or WSL."""
import argparse
import json
import os
from pathlib import Path
import re
import socket
import statistics
import subprocess
import tempfile
import time


def request(stream, command, **arguments):
    stream.write(json.dumps({"execute": command, "arguments": arguments}).encode() + b"\n")
    while True:
        reply = json.loads(stream.readline())
        if "error" in reply:
            raise RuntimeError(reply["error"])
        if "return" in reply:
            return reply["return"]


def measure_cpu(pid, name, action):
    def sample():
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12]), time.monotonic()

    before, start = sample()
    action()
    after, end = sample()
    seconds = (after - before) / os.sysconf("SC_CLK_TCK")
    print(f"{name} {100 * seconds / (end - start):.1f}% of one core", flush=True)


def resize(vm, stream, directory):
    """Measure visible catch-up after a USB corner drag, independent of tracing."""
    serial = directory / "serial.log"
    screen = directory / "resize.ppm"

    def send(command, delay=0):
        result = request(stream, "human-monitor-command", **{"command-line": command})
        if result:
            raise RuntimeError(result)
        if delay:
            time.sleep(delay)

    def edge():
        request(stream, "screendump", filename=str(screen))
        # Read the right and bottom borders away from the mouse cursor.
        header, size, maximum, data = screen.read_bytes().split(b"\n", 3)
        if (header, size, maximum) != (b"P6", b"1024 768", b"255"):
            raise RuntimeError(f"Unexpected display {size}")
        if len(data) != 1024 * 768 * 3:
            raise RuntimeError(f"Unexpected resize screenshot length {len(data)}")
        border = bytes.fromhex("808080 404040 3a6ea5")
        row = data[300*3072:301*3072]
        column = b"".join(data[y*3072+1200:y*3072+1203] for y in range(768))
        right, bottom = row.rfind(border), column.rfind(border)
        # A partial redraw can hide a border. Only accept whole RGB pixels.
        if right < 0 or bottom < 0 or right % 3 or bottom % 3:
            return None
        return (right // 3 + 2, bottom // 3 + 2)

    def settle(target):
        start = time.monotonic()
        while True:
            position = edge()
            if position == target:
                return (time.monotonic() - start) * 1000
            if time.monotonic() - start > 20:
                raise RuntimeError(f"Expected border {target}, got {position}")
            time.sleep(0.01)

    deadline = time.monotonic() + 90
    while "compositor present pid=" not in serial.read_text(errors="replace"):
        if vm.poll() is not None or time.monotonic() > deadline:
            raise RuntimeError("Desktop did not start")
        time.sleep(0.1)
    time.sleep(1)
    # From center to My Computer. Large USB deltas use 2x pointer gain.
    for dx, dy in [(-75, -75), (-75, -75), (-75, -25), (-8, 0)]:
        send(f"mouse_move {dx} {dy}", 0.1)
    for _ in range(2):
        send("mouse_button 1", 0.055)
        send("mouse_button 0", 0.075)
    settle((735, 520))
    time.sleep(0.5)
    for dx, dy in [(75, 75)] * 3 + [(75, 17), (43, 0)]:
        send(f"mouse_move {dx} {dy}", 0.1)

    for sign, target in [(1, (825, 610)), (-1, (735, 520))]:
        send("mouse_button 1", 0.15)
        start = time.monotonic()
        for step in range(90):
            send(f"mouse_move {sign} {sign}", 0.008)
            if step == 44:
                middle = edge()
                if middle is None:
                    raise RuntimeError("Missing window border in mid-drag screenshot")
        send("mouse_button 0")
        duration = time.monotonic() - start
        lag = settle(target)
        print(f"Resize to {target}, mid-drag {middle}, input {duration:.3f}s, "
              f"release to visible border {lag:.1f} ms", flush=True)
        time.sleep(0.4)

    # Measure sustained live sizing with one outstanding input at a time.
    # This includes the cost of checking both visible edges via QMP.
    send("mouse_button 1", 0.15)
    started = time.monotonic()
    delta = 0
    for step in [1] * 16 + [-1] * 16:
        send(f"mouse_move {step} {step}")
        delta += step
        settle((735 + delta, 520 + delta))
    print(f"32 live border updates in {time.monotonic() - started:.3f}s", flush=True)
    send("mouse_move 25 25")
    settle((785, 570))
    send("sendkey esc 75", 0.12)
    send("mouse_button 0")
    settle((735, 520))
    time.sleep(0.3)
    log = serial.read_text(errors="replace")
    if edge() != (735, 520) or any(t in log for t in ("input refused", "compositor detached", "panic")):
        raise RuntimeError("Resize did not finish cleanly")
    print("Escape restored the original window", flush=True)


def exercise(vm, stream, directory):
    serial = directory / "serial.log"
    screen = directory / "screen.ppm"

    def wait_for(marker):
        deadline = time.monotonic() + 90
        while vm.poll() is None and time.monotonic() < deadline:
            if marker in serial.read_text(errors="replace"):
                return
            time.sleep(0.1)
        raise RuntimeError(f"guest failed to reach {marker}")

    def send(command, delay=0):
        result = request(stream, "human-monitor-command", **{"command-line": command})
        if result:
            raise RuntimeError(result)
        if delay:
            time.sleep(delay)

    def edge(x):
        request(stream, "screendump", filename=str(screen))
        with screen.open("rb") as image:
            if image.readline() + image.readline() + image.readline() != b"P6\n1024 768\n255\n":
                raise RuntimeError("expected 1024x768 RGB scanout")
            image.seek((558 * 1024 + x) * 3, 1)
            return image.read(12)

    def typing():
        for _ in range(12):
            send("sendkey a 90", 0.21)
            send("sendkey backspace 90", 0.21)

    def drag(sign):
        for _ in range(20):
            send(f"mouse_move {sign * 10} {-sign * 6}", 0.1)

    wait_for("desktop process ready; handing off display")
    time.sleep(3)
    measure_cpu(vm.pid, "idle", lambda: time.sleep(20))
    send("sendkey meta_l-r 90", 0.35)
    wait_for("desktop PE role=1")
    time.sleep(3)
    measure_cpu(vm.pid, "typing", typing)
    # From the center of the initial desktop to the Run title bar.
    for dx, dy in [(-100, 50)] * 4 + [(-12, -19)]:
        send(f"mouse_move {dx} {dy}", 0.23)
    send("mouse_button 1", 0.25)
    measure_cpu(vm.pid, "drag out", lambda: drag(1))
    time.sleep(1)
    measure_cpu(vm.pid, "drag back", lambda: drag(-1))
    time.sleep(1)
    send("mouse_button 0", 0.8)
    send("mouse_button 1", 0.25)

    border = bytes.fromhex("ffffff d4d0c8 d4d0c8 0a246a")
    x = 10
    samples = []
    for step in [10] * 20 + [-10] * 20:
        if edge(x) != border or edge(x + step) == border:
            raise RuntimeError(f"unexpected Run window border at x={x}")
        start = time.monotonic()
        send(f"mouse_move {step} 0")
        x += step
        while edge(x) != border:
            if time.monotonic() - start > 2:
                raise RuntimeError(f"missing repaint at x={x}")
        samples.append(1000 * (time.monotonic() - start))
        time.sleep(0.07)
    send("mouse_button 0", 0.25)
    send("sendkey esc 90", 1)
    log = serial.read_text(errors="replace")
    found = re.search(r"compositor present pid=(\d+)", log)
    if not found or "compositor detached" in log or "panic" in log:
        raise RuntimeError("compositor did not survive the workload")
    allocations = re.findall(
        rf"VM allocated pid={found[1]} base=\S+ bytes=(\d+) reserve=\w+ commit=true", log
    )
    if not allocations:
        raise RuntimeError("missing private allocation records")
    print(f"private buffer commits {sum(map(int, allocations))} bytes")
    print(f"40 input-to-capture samples, median {statistics.median(samples):.2f} ms, "
          f"nearest-rank p95 {sorted(samples)[37]:.2f} ms")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--resize", action="store_true", help="Exercise Explorer corner sizing with USB input")
    parser.add_argument("--kvm", action="store_true", help="Use KVM instead of TCG")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        qmp = directory / "qmp"
        command = [
            "qemu-system-x86_64", "-machine", "q35,i8042=off" if args.resize else "pc",
            "-accel", "kvm" if args.kvm else "tcg", "-cpu", "host" if args.kvm else "max",
            "-smp", "2", "-m", "512M", "-vga", "std", "-global", "VGA.xres=1024", "-global", "VGA.yres=768", "-boot", "order=d",
            "-cdrom", str(args.iso.resolve(strict=True)), "-nic", "none", "-display", "none",
            "-serial", f"file:{directory / 'serial.log'}", "-qmp", f"unix:{qmp},server=on,wait=off",
            "-monitor", "none", "-no-reboot", "-audiodev",
            f"wav,id=sink,path={directory / 'audio.wav'},out.frequency=48000",
            "-device", "intel-hda,id=sound", "-device", "hda-output,bus=sound.0,audiodev=sink",
        ]
        if args.resize:
            command += ["-device", "qemu-xhci,id=hc", "-device", "usb-kbd,bus=hc.0,port=1",
                        "-device", "usb-mouse,bus=hc.0,port=2"]
        with subprocess.Popen(command) as vm, socket.socket(socket.AF_UNIX) as client:
            try:
                client.settimeout(20)
                for _ in range(120):
                    try:
                        client.connect(str(qmp))
                        break
                    except (FileNotFoundError, ConnectionRefusedError):
                        if vm.poll() is not None:
                            raise
                        time.sleep(0.1)
                else:
                    raise RuntimeError("QMP socket unavailable")
                with client.makefile("rwb", buffering=0) as stream:
                    stream.readline()
                    request(stream, "qmp_capabilities")
                    (resize if args.resize else exercise)(vm, stream, directory)
                    request(stream, "quit")
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(5)
                    except subprocess.TimeoutExpired:
                        vm.kill()


if __name__ == "__main__":
    main()
