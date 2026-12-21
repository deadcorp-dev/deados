"""Exercise desktop suspend-to-idle or ACPI S3 in a disposable QEMU PC guest."""
import argparse
from pathlib import Path
import re
import subprocess
import tempfile
import time

from verify_xhci import guest


def sleep_methods(profile):
    def method(name, body):
        assert len(body) + 6 < 64
        return bytes((0x14, len(body) + 6)) + name + b"\x01" + body

    if profile in ("timed", "locked", "overtime"):
        # A local level-zero mutex around each wait. The rejected variants
        # leave it owned or exceed the per-hook time allowance.
        mutex = b"\x5b\x01LOCK\x00"
        acquire = b"\x5b\x23LOCK\xff\xff"
        release = b"\x5b\x27LOCK"
        if profile == "locked":
            return mutex + method(b"_PTS", acquire)
        if profile == "overtime":
            return method(b"_PTS", b"\x5b\x21\x0a\x64" * 11)
        return (mutex + method(b"_PTS", acquire + b"\x5b\x21\x0a\x32" + release)
                + method(b"_WAK", acquire + b"\x5b\x21\x01" + release
                         + b"\xa4\x12\x04\x02\x00\x00"))
    if profile == "runaway":
        # While (One) {} must exhaust the interpreter budget before entry.
        return method(b"_PTS", b"\xa2\x02\x01")
    if profile == "packages":
        # While (Local0 < 3) { LIST[Local0] = Arg0; Local0++ }
        # The wake test reads the final slot, initially uninitialized.
        return (b"\x08LIST\x12\x02\x03"
                + method(b"_PTS", b"\x70\x00\x60\xa2\x10\x95\x60\x0a\x03"
                                  b"\x70\x68\x88LIST\x60\x00\x75\x60")
                + method(b"_WAK", b"\xa0\x13\x93\x83\x88LIST\x0a\x02\x00\x0a\x03"
                                  b"\xa4\x12\x04\x02\x00\x00\xa4\x12\x04\x02\x01\x00"))
    # Store Arg0 in FLAG for _WAK or attempt an unbound field write.
    target = b"SLPT" if profile == "blocked" else b"FLAG"
    return (b"\x08FLAG\x00" + method(b"_PTS", b"\x70\x68" + target)
            + method(b"_WAK", b"\xa0\x0e\x93FLAG\x0a\x03\xa4\x12\x04\x02\x00\x00"
                              b"\xa4\x12\x04\x02\x01\x00"))


def exercise(iso, folder, kvm, s3=False, cpus=2, disable_s3=False, aml=None, hda=False, duplex=False,
             no_codec=False):
    log = folder / "guest.log"
    command = guest(iso, log, kvm, desktop=True)
    command[command.index("pc,i8042=off")] = "pc"
    mode = "S3" if s3 else "S0 idle"
    command[command.index("-smp") + 1] = str(cpus)
    if s3 or disable_s3 or aml or no_codec:
        # Use an IDE CD and omit persistent storage.
        command = command[:command.index("virtio-scsi-pci,id=scsi0") - 1]
        command += ["-cdrom", str(iso)]
        if no_codec:
            command += ["-device", "intel-hda,id=sound"]
        if hda:
            command += ["-device", "intel-hda,id=sound",
                        "-audiodev", "wav,id=sink,path=test.wav,out.frequency=48000",
                        "-device", "hda-output,bus=sound.0,audiodev=sink"]
        if duplex:
            from verify_capture import synthetic_input
            command += ["-device", "intel-hda,id=sound", *synthetic_input(folder)]
        if aml:
            (folder / "hooks.aml").write_bytes(sleep_methods(aml))
            command += ["-acpitable", "sig=SSDT,rev=2,data=hooks.aml"]
        if disable_s3:
            command += ["-global", "PIIX4_PM.disable_s3=1"]
    else:
        command += ["-device", "intel-hda,id=sound", "-audiodev", "none,id=sink",
                    "-device", "hda-micro,bus=sound.0,audiodev=sink"]
    monitor = folder / "monitor.log"
    with monitor.open("wb") as out, subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=out) as vm:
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

        def check_pointer(cycle):
            # The pointer starts in the empty center of the Notepad client.
            # Ignore all other pixels, including the blinking text caret.
            def center(data):
                return b"".join(data[i:i + 3 * 192] for row in range(330, 440)
                                for i in [3 * (row * 1024 + 416)])

            before = center(shot(f"pointer{cycle}"))
            send("mouse_move 24 0" if cycle == 1 else "mouse_move -24 0")
            assert center(shot(f"moved{cycle}")) != before, "PS/2 pointer did not move"

        def choose_sleep():
            send("system_powerdown", 1)
            key("down")
            key("down")

        def start_duplex():
            previous = log.read_text(errors="replace")
            key("meta_l-r", 1.2)
            for letter in r"c:\mic.exe d":
                key({":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc"}.get(letter, letter))
            key("ret", 0.45)
            wait("desktop PE role=4 ", previous.count("desktop PE role=4 ") + 1)
            started = log.read_text(errors="replace")[len(previous):]
            return re.search(r"desktop PE role=4 pid=(\d+) ", started).group(1)

        try:
            wait("compositor present pid=", timeout=120)
            time.sleep(1)
            if s3:
                wait("S3 profile admitted=true", timeout=1)
            elif aml in ("blocked", "runaway", "locked", "overtime"):
                reason = {"blocked": "Unbound", "locked": "Type"}.get(aml, "Limit")
                wait(f"S3 AML refused {reason}", timeout=1)
                wait("S3 profile admitted=false", timeout=1)
            elif no_codec:
                wait("HDA start failed no codec", timeout=1)
                wait("S3 profile admitted=false", timeout=1)
            elif disable_s3:
                wait("S3 profile admitted=false", timeout=1)
            startup = log.read_text(errors="replace")
            existing = startup.count("desktop PE role=4 ")
            shown = startup.count("window show role=4 ")
            key("meta_l-r", 1.4)
            for letter in "notepad":
                key(letter)
            key("ret", 1.3)
            wait("desktop PE role=4 ", existing + 1)
            # Process creation precedes the frame, edit control and status
            # bar. Early keystrokes can go to the launcher on a busy host.
            wait("window show role=4 ", shown + 3)
            time.sleep(0.3)
            for letter in "hello":
                key(letter)
            # Let the final keystroke reach the compositor before taking
            # the reference image, including on a busy KVM host.
            time.sleep(0.6)
            saved = document("before")
            assert sum(saved[2]) > 25
            choose_sleep()
            shot("choice")
            key("esc", 0.7)
            assert "entering " + mode not in log.read_text(errors="replace")
            for cycle in (1, 2):
                if duplex:
                    pid = start_duplex()
                choose_sleep()
                key("ret")
                wait("entering " + mode, cycle)
                if s3:
                    for _ in range(15):
                        send("info status")
                        if monitor.read_bytes().count(b"suspended") >= cycle:
                            break
                    else:
                        raise RuntimeError(f"QEMU did not suspend during cycle {cycle} in {monitor}")
                    time.sleep(1)
                    send("system_wakeup", 1.5)
                    wait("S3 firmware return", cycle)
                    wait(f"S3 CPUs online={cpus}", cycle)
                    wait("resumed S3", cycle)
                    if hda or duplex:
                        wait("S3 HDA restored wake=true", cycle)
                    if duplex:
                        wait(f"desktop process exited pid={pid} ")
                        result = re.search(rf"desktop process exited pid={pid} status=(\S+) mappings_retired=true",
                                           log.read_text(errors="replace"))
                        assert result and result.group(1) == "0", f"Duplex probe failed in {log}: {result}"
                else:
                    key("x")
                    assert not any(shot(f"sleep{cycle}"))
                    if cycle == 1:
                        time.sleep(5.2)
                    send("system_powerdown", 1)
                    wait("via power button", cycle)
                assert document(f"awake{cycle}") == saved
                if s3:
                    check_pointer(cycle)
                key("a", 0.7)
                edited = document(f"edit{cycle}")
                assert edited[1] != saved[1] and sum(edited[2]) > sum(saved[2])
                saved = edited
            if hda:
                # PS/2 uses one pixel per count. The two pointer checks
                # above returned the pointer to the center.
                for _ in range(4):
                    send("mouse_move 106 92", 0.15)
                send("mouse_button 2")
                send("mouse_button 0", 0.6)
                key("end")
                shot("sound")
                key("ret", 1.3)
            send("system_powerdown", 1)
            key("ret")
            vm.wait(timeout=15)
        finally:
            if vm.poll() is None:
                vm.kill()
    text = log.read_text(errors="replace")
    assert "panic" not in text and "compositor timeout" not in text
    assert text.count("entering " + mode) == text.count("resumed " + mode) == 2
    waits = re.findall(r"S3 AML Stall requested (\d+) us", text)
    assert waits == (["51", "51"] if aml == "timed" else [])
    if s3:
        statuses = re.findall(r"S3 firmware return PM1_STS=(0x[0-9a-f]+)", text)
        assert len(statuses) == 2 and all(int(s, 16) & 0x8000 for s in statuses)
        assert text.count("S3 profile admitted=true") == 1
        if aml:
            assert text.count("S3 AML PTS/WAK=(true, true)") == 2
        for slot in range(1, cpus):
            # Two suspends, then a final park after a successful restart.
            assert text.count(f"cpu {slot} parked ") == 3
    assert "shutdown authorized action=2" in text and "shutdown processes retired" in text
    if hda or duplex:
        assert text.count("HDA Virtual codecs=") == 3
        assert "resume failed" not in text and "S3 HDA offline" not in text
    if hda:
        from verify_hda import measure_menu
        measure_menu(folder / "test.wav", (1,))
    print(f"Two {mode} sleep/resume cycles and shutdown passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--kvm", action="store_true")
    parser.add_argument("--cpus", type=int, choices=(1, 2, 4), default=2)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--s3", action="store_true", help="Require a --qemu-s3 image and genuine firmware resume")
    mode.add_argument("--disable-s3", action="store_true",
                      help="Hide S3 in QEMU and require a --qemu-s3 image to fall back to S0")
    mode.add_argument("--no-codec", action="store_true",
                      help="Require S0 fallback with an unbound Intel HDA controller")
    mode.add_argument("--aml", choices=("methods", "blocked", "packages", "runaway",
                                        "timed", "locked", "overtime"),
                      help="Inject SSDT sleep methods and verify S3 or the expected S0 fallback")
    audio = parser.add_mutually_exclusive_group()
    audio.add_argument("--hda", action="store_true", help="Check stereo sound after S3")
    audio.add_argument("--duplex", action="store_true", help="Run the WASAPI sleep probe from C:\\mic.exe")
    args = parser.parse_args()
    if (args.hda or args.duplex) and not args.s3:
        parser.error("audio verification requires --s3")
    folder = Path(tempfile.mkdtemp(prefix="deados-sleep-"))
    print(folder, flush=True)
    exercise(args.iso.resolve(), folder, args.kvm, args.s3 or args.aml in ("methods", "packages", "timed"),
             args.cpus, args.disable_s3, args.aml, args.hda, args.duplex, args.no_codec)
