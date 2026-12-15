"""Boot one unmodified DeadBoot image as an optical disc and a USB disk."""
import argparse
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time


def guest(args, uefi, medium):
    firmware = "Uefi" if uefi else "Bios"
    name = f"{firmware}-{medium}"
    print(f"Starting {name}", flush=True)
    with tempfile.TemporaryDirectory(prefix="deadboot-check-") as work:
        folder = Path(work)
        serial = folder / "serial.log"
        cmd = ["qemu-system-x86_64", "-machine", "q35,i8042=off", "-m", "1G", "-smp", "2",
               "-display", "none", "-vga", "std", "-no-reboot", "-nic", "none",
               "-monitor", "stdio", "-serial", f"file:{serial}",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-device", "qemu-xhci,id=hc", "-device", "usb-kbd,bus=hc.0,port=1",
               "-device", "usb-mouse,bus=hc.0,port=2"]
        cmd += ["-enable-kvm", "-cpu", "host"] if args.kvm else ["-cpu", "max"]
        if uefi:
            shutil.copyfile(args.vars, folder / "vars.fd")
            cmd += ["-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={args.code.resolve()}",
                    "-drive", "if=pflash,unit=1,format=raw,file=vars.fd"]
        iso = args.iso.resolve()
        if medium == "usb":
            cmd += ["-drive", f"if=none,file={iso},format=raw,readonly=on,id=stick",
                    "-device", "usb-storage,bus=hc.0,port=3,drive=stick,bootindex=1"]
        else:
            cmd += ["-boot", "order=d", "-cdrom", str(iso)]

        def log():
            return serial.read_text(errors="replace") if serial.exists() else ""

        def send(command, delay=0.2):
            vm.stdin.write((command + "\n").encode())
            vm.stdin.flush()
            time.sleep(delay)

        def wait(pattern):
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                data = log()
                match = re.search(pattern, data)
                if match:
                    return match
                if vm.poll() is not None or "panic" in data:
                    break
                time.sleep(0.1)
            raise RuntimeError(f"Missing {pattern} in {name}\n{log()[-1600:]}")

        def menu(row):
            # QEMU stdvga exposes the same 1024x768 mode to VBE and GOP.
            deadline = time.monotonic() + 60
            while time.monotonic() < deadline and vm.poll() is None:
                send("screendump menu.ppm")
                shot = folder / "menu.ppm"
                if shot.exists():
                    pixels = shot.read_bytes().split(b"\n", 3)
                    start = ((384 - 152 + 48 + 38 * row + 3) * 1024 + 260) * 3
                    if (len(pixels) == 4 and pixels[1] == b"1024 768"
                            and pixels[3][start:start+3] == b"\x21\x62\xae"):
                        return
                if "entry magic" in log():
                    break
            raise RuntimeError(f"{name} did not highlight row {row}")

        with subprocess.Popen(cmd, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                menu(0)
                if medium == "writes":
                    # No data disks are attached to this disposable guest.
                    send("sendkey w 75")
                elif medium != "cd":
                    for row in range(1, {"usb": 1, "checkpoint": 2, "basic": 3}[medium] + 1):
                        send("sendkey down 75")
                        menu(row)
                    send("sendkey ret 75")
                wait(rf"boot handoff=DeadBoot slide=0x[0-9a-f]+ firmware={firmware}")
                summary = wait(r"boot regions=\d+ modules=[1-9]\d* command=([^\r\n]*)")
                expected = {"usb": "", "cd": "verbose-boot",
                            "basic": "verbose-boot basic-display", "writes": "usb-fat32-write",
                            "checkpoint": "verbose-boot verify-boot"}[medium]
                if summary.group(1).strip() != expected:
                    raise RuntimeError(summary.group(0))
                if medium == "checkpoint":
                    if vm.wait(timeout=60) != 33 or "compositor present" in log():
                        raise RuntimeError(log()[-1600:])
                else:
                    if medium == "basic":
                        wait("display runtime modes=false")
                    wait("compositor present pid=")
                    time.sleep(1)
                    send("sendkey meta_l-r 90", 1)
                    pid = wait(r"desktop PE role=1 pid=(\d+) ").group(1)
                    for dx, dy in [(-75, 75), (-75, 75), (-4, 7)]:
                        send(f"mouse_move {dx} {dy}")
                    send("mouse_button 1")
                    send("mouse_button 0")
                    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true")
                if "panic" in log():
                    raise RuntimeError(log()[-1600:])
                print(f"Passed {name}  {summary.group(0)}", flush=True)
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        vm.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("iso", type=Path)
    parser.add_argument("--code", type=Path, required=True, help="OVMF code image")
    parser.add_argument("--vars", type=Path, required=True, help="Matching OVMF variable template")
    parser.add_argument("--kvm", action="store_true")
    options = parser.parse_args()
    for efi in (False, True):
        for mode in ("cd", "usb", "checkpoint", "basic", "writes"):
            guest(options, efi, mode)
