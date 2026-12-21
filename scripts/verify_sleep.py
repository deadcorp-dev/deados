"""Exercise desktop suspend-to-idle in a disposable QEMU PC guest."""
import argparse
from pathlib import Path
import subprocess
import tempfile
import time

from verify_xhci import guest


def exercise(iso, folder, kvm):
    log = folder / "guest.log"
    command = guest(iso, log, kvm, desktop=True)
    command[command.index("pc,i8042=off")] = "pc"
    command[command.index("-smp") + 1] = "2"
    command += ["-device", "intel-hda,id=sound", "-audiodev", "none,id=sink",
                "-device", "hda-micro,bus=sound.0,audiodev=sink"]
    with subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
        def send(command, delay=0.25):
            vm.stdin.write((command + "\n").encode())
            vm.stdin.flush()
            time.sleep(delay)

        def key(name, delay=0.28):
            send(f"sendkey {name} 80", delay)

        def wait(marker, count=1, timeout=12):
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                text = log.read_text(errors="replace") if log.exists() else ""
                if text.count(marker) >= count:
                    return
                if vm.poll() is not None or "panic" in text:
                    break
                time.sleep(0.1)
            raise RuntimeError(f"Missing {marker} #{count} in {log}\n{text[-1100:]}")

        def shot(name):
            path = folder / f"{name}.ppm"
            send(f"screendump {path.name}", 0.4)
            header, size, maximum, data = path.read_bytes().split(b"\n", 3)
            assert header == b"P6" and maximum == b"255"
            w, h = map(int, size.split())
            assert len(data) == w * h * 3
            return data

        def document(name):
            # In the standard 1024x768 desktop compare the active title,
            # text and caret position. Exclude the blinking caret itself.
            data = shot(name)
            assert len(data) == 1024 * 768 * 3

            def region(x, y, width, height):
                return b"".join(data[i:i + 3 * width] for row in range(y, y + height)
                                for i in [3 * (row * 1024 + x)])

            line = region(277, 214, 120, 14)
            ink = [sum(line[3 * x::360].count(level) for level in range(16))
                   for x in range(120)]
            return (region(275, 175, 140, 16), region(276, 549, 145, 12),
                    [n if n < 12 else 0 for n in ink])

        def choose_sleep():
            send("system_powerdown", 1)
            key("down")
            key("down")

        try:
            wait("compositor present pid=", timeout=120)
            time.sleep(1)
            existing = log.read_text(errors="replace").count("desktop PE role=4 ")
            key("meta_l-r", 1.4)
            for letter in "notepad":
                key(letter)
            key("ret", 1.3)
            wait("desktop PE role=4 ", existing + 1)
            for letter in "hello":
                key(letter)
            saved = document("before")
            assert sum(saved[2]) > 25
            choose_sleep()
            shot("choice")
            key("esc", 0.7)
            assert "entering S0 idle" not in log.read_text(errors="replace")
            for cycle in (1, 2):
                choose_sleep()
                key("ret")
                wait("entering S0 idle", cycle)
                key("x")
                assert not any(shot(f"sleep{cycle}"))
                if cycle == 1:
                    time.sleep(5.2)
                send("system_powerdown", 1)
                wait("via power button", cycle)
                assert document(f"awake{cycle}") == saved
                key("a")
                edited = document(f"edit{cycle}")
                assert edited[1] != saved[1] and sum(edited[2]) > sum(saved[2])
                saved = edited
            send("system_powerdown", 1)
            key("ret")
            vm.wait(timeout=15)
        finally:
            if vm.poll() is None:
                vm.kill()
    text = log.read_text(errors="replace")
    assert "panic" not in text and "compositor timeout" not in text
    assert text.count("entering S0 idle") == text.count("resumed S0 idle") == 2
    assert "shutdown authorized action=2" in text and "shutdown processes retired" in text
    print("Two sleep/resume cycles and shutdown passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--kvm", action="store_true")
    args = parser.parse_args()
    folder = Path(tempfile.mkdtemp(prefix="deados-sleep-"))
    print(folder, flush=True)
    exercise(args.iso.resolve(), folder, args.kvm)
