"""Check Firefox loading XUL in an offline, disposable AMD64 desktop.

Use Linux/WSL Python after building the kernel and providers. The check
reports subsequent exceptions separately. Loading XUL alone does not
establish a working UI.
"""
import argparse
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

from storage_image import create
from verify_xhci import ROOT, guest


def window_activity(data, pid):
    """Count recorded requests for the initial process, including child controls."""
    created = set(re.findall(rb"window created role=4 pid=" + pid + rb" hwnd=(\d+)", data))
    shown = {hwnd for hwnd, mode in re.findall(rb"window show role=4 hwnd=(\d+) mode=(\d+)", data)
             if mode != b"0" and hwnd in created}
    return len(created), len(shown)


def exercise(vm, log, out, probe, profile, observe):
    def send(command, delay=.2):
        vm.stdin.write((command + "\n").encode())
        vm.stdin.flush()
        time.sleep(delay)

    def wait(pattern, offset=0, timeout=90):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline and vm.poll() is None:
            data = log.read_bytes()[offset:] if log.exists() else b""
            if b"deados: panic" in data or b"deados: stop code=" in data:
                raise RuntimeError("Kernel stopped during launch")
            match = re.search(pattern, data)
            if match:
                return match
            time.sleep(.2)
        raise RuntimeError(f"Missing guest marker {pattern!r}. See {out / 'serial.log'}")

    def run(path):
        start = log.stat().st_size
        send("sendkey meta_l-r 85")
        wait(rb"window show role=1 ", start)
        time.sleep(1.5)
        keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc", "-": "minus"}
        for char in path:
            send(f"sendkey {keys.get(char, char)} 55")
        offset = log.stat().st_size
        send("sendkey ret 80")
        return offset, wait(rb"desktop PE role=4 pid=(\d+) ", offset)[1]

    wait(rb"compositor present pid=", timeout=240)
    time.sleep(2)
    if probe:
        start, pid = run(r"c:\probe.exe")
        status = wait(rb"desktop process exited pid=" + pid + rb" status=(-?\d+) mappings_retired=(\w+)", start)
        if status.groups() != (b"0", b"true"):
            raise RuntimeError(f"Native API probe failed, {status[0].decode()}")
        print("Native API probe passed", flush=True)

    command = r"c:\core\firefox.exe"
    if profile:
        command += r" -profile c:\profile"
    start, pid = run(command)
    wait(rb"DLL loaded pid=" + pid + rb" name=nss3\.dll ", start)
    print("Firefox launcher loaded NSS", flush=True)
    loaded = b"DLL loaded pid=" + pid + b" name=xul.dll "
    exited = rb"desktop process exited pid=" + pid + rb" status=(-?\d+) mappings_retired=(\w+)"
    exception = b"user exception pid=" + pid + b" "
    raised = b"raised exception pid=" + pid + b" "
    wait(rb"|".join((re.escape(loaded), exited, re.escape(exception))), start)
    deadline = time.monotonic() + observe
    while time.monotonic() < deadline:
        if vm.poll() is not None:
            raise RuntimeError("VM stopped during launch")
        if re.search(exited, log.read_bytes()[start:]):
            break
        time.sleep(.5)
    shot = log.parent / "desktop.ppm"
    send(f"screendump {shot}", .7)
    shutil.copyfile(shot, out / shot.name)
    data = log.read_bytes()[start:]
    if b"deados: panic" in data or b"deados: stop code=" in data:
        raise RuntimeError("Kernel stopped during launch")
    if loaded in data:
        created, shown = window_activity(data, pid)
        print(f"XUL loaded. Initial process created {created} windows, requested display of {shown}.")
        print("Check the desktop capture for the browser window.")
    for line in data.splitlines():
        if any(tag in line for tag in (exception, raised, b"DLL dependency", b"unresolved import",
                                       b"name=C:\\core\\xul.dll", b"desktop process exited pid=" + pid + b" ")):
            print(line.decode(errors="replace"))
    if loaded not in data:
        raise RuntimeError(f"Firefox failed before loading XUL. See {out / 'serial.log'}")
    if exception in data or raised in data:
        print("Firefox raised an exception. Browser startup unverified.")
    if re.search(exited, data):
        print("The initial Firefox process exited during the observation period.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("core", type=Path, help="Clean extracted Firefox installer core directory")
    parser.add_argument("ucrt", type=Path, help="Windows SDK x64 redist ucrtbase.dll")
    parser.add_argument("--probe", type=Path, help="Built native_startup.rs executable")
    parser.add_argument("--profile", action="store_true",
                        help="Use an explicit profile on a disposable DOSFS disk")
    parser.add_argument("--observe", type=int, default=45,
                        help="Seconds to observe Firefox after loading XUL")
    parser.add_argument("--kvm", action="store_true")
    args = parser.parse_args()
    if args.observe < 1:
        parser.error("--observe must be positive")
    for path in (args.core / "firefox.exe", args.core / "xul.dll", args.ucrt):
        if not path.is_file():
            parser.error(f"Missing {path}")
    output = ROOT / "target/firefox-start"
    output.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(dir=output))
    print(out, flush=True)
    with tempfile.TemporaryDirectory() as work:
        folder = Path(work)
        tree = folder / "tree"
        app = tree / "core"
        shutil.copytree(args.core, app, symlinks=True)
        if any(p.is_symlink() for p in app.rglob("*")):
            parser.error("Use a clean extracted directory without symlinks")
        shutil.copyfile(args.ucrt, app / "ucrtbase.dll")
        if args.probe:
            shutil.copyfile(args.probe, tree / "probe.exe")
        iso = folder / "guest.iso"
        log = folder / "serial.log"
        subprocess.run([sys.executable, "-B", ROOT / "scripts/image.py", ROOT,
                        "--fixture-tree", tree, "--output", iso], check=True)
        cmd = guest(iso, log, args.kvm, desktop=True)
        cmd[cmd.index("-m") + 1] = "4G"
        cmd[cmd.index("-smp") + 1] = "2"
        cmd.extend(["-device", "qemu-xhci,id=hc", "-device", "usb-kbd", "-device", "usb-mouse"])
        if args.profile:
            disk = create(folder / "profile.raw", files=30)
            cmd.extend(["-drive", f"file={disk},format=raw,if=ide,index=0"])
        with subprocess.Popen(cmd, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                exercise(vm, log, out, args.probe, args.profile, args.observe)
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(8)
                    except subprocess.TimeoutExpired:
                        vm.kill()
                        vm.wait()
                if log.exists():
                    shutil.copyfile(log, out / "serial.log")


if __name__ == "__main__":
    main()
