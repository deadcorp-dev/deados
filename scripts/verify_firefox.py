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


def work_area(path):
    # Exclude the clock in the 28-pixel taskbar (deados_abi::TASKBAR_HEIGHT).
    header = b"P6\n1024 768\n255\n"
    ppm = path.read_bytes()
    if not ppm.startswith(header) or len(ppm) != len(header) + 1024 * 768 * 3:
        raise RuntimeError(f"Unexpected desktop capture in {path}")
    return ppm[len(header):-28 * 1024 * 3]


def blank_toolbar(path):
    # Inside the maximized client, clear of the caption and pointer.
    pixels = work_area(path)
    width = 1024 * 3
    start = 40 * width + 100 * 3
    solid = pixels[start:start + 3] * 800
    return all(pixels[row:row + len(solid)] == solid
               for row in range(start, start + 70 * width, width))


def check_interaction(out):
    """Identical captures rule out visible progress. Differences still need review."""
    initial = work_area(out / ("focus.ppm" if (out / "focus.ppm").exists() else "desktop.ppm"))
    if all(work_area(out / name) == initial for name in ("address.ppm", "navigation.ppm")):
        raise RuntimeError(f"No visible response to address entry or navigation. See {out}")
    print("Inspect address.ppm and navigation.ppm for the text and loaded page.")


def attach_profile(cmd, folder, source=None):
    volume = folder / "data.raw"
    if source is None:
        with volume.open("xb") as file:
            file.truncate(512 * 1024 * 1024)
        subprocess.run(["mkfs.fat", "-F", "32", "-s", "8", volume], check=True)
    else:
        # Never pass the saved profile to QEMU. Even a failed boot can write it.
        subprocess.run(["cp", "--sparse=always", "--", source, volume], check=True)
    cmd.extend(["-drive", f"file={volume},format=raw,if=none,id=profile",
                "-device", "virtio-blk-pci,drive=profile,disable-modern=on"])
    return volume


def exercise(vm, log, out, probe, profile, observe, interact, click_address=False):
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
        time.sleep(2.5)
        keys = {":": "shift-semicolon", "\\": "backslash", ".": "dot", " ": "spc", "-": "minus"}
        for char in path:
            send(f"sendkey {keys.get(char, char)} 90", .32)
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
        command += " -profile " + profile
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
    if interact:
        data = log.read_bytes()[start:]
        if not window_activity(data, pid)[1] or re.search(exited, data):
            raise RuntimeError(f"No live Firefox show request. See {out}")
        # A show request can precede the first browser paint by many
        # seconds. Do not count the transition from a blank client to
        # the toolbar as a response to typing.
        if blank_toolbar(out / "desktop.ppm"):
            raise RuntimeError(f"Blank toolbar before input. Increase --observe. See {out}")
        if click_address:
            # Clamp at the top left. The guest doubles these HID deltas,
            # putting the pointer at (416, 88) on the 1024x768 desktop.
            # Take a fresh baseline after the click to exclude motion.
            for _ in range(12):
                send("mouse_move -90 -90", .08)
            for _ in range(5):
                send("mouse_move 40 0", .09)
            send("mouse_move 8 44", .3)
            send("mouse_button 1", .12)
            send("mouse_button 0", 3)
            send(f"screendump {shot}", .7)
            shutil.copyfile(shot, out / "focus.ppm")
        else:
            send("sendkey ctrl-l 130", 3)
        for key in ["a", "b", "o", "u", "t", "shift-semicolon", "a", "b", "o", "u", "t"]:
            send(f"sendkey {key} 110", .48)
        send(f"screendump {shot}", .7)
        shutil.copyfile(shot, out / "address.ppm")
        send("sendkey ret 80", 10)
        send(f"screendump {shot}", .7)
        shutil.copyfile(shot, out / "navigation.ppm")
        if not re.search(exited, log.read_bytes()[start:]):
            before_close = log.stat().st_size
            send("sendkey alt-f4 100", 15)
            destroyed = re.findall(rb"window destroyed role=4 pid=" + pid + rb" hwnd=(\d+)",
                                   log.read_bytes()[before_close:])
            if destroyed:
                print(f"Firefox destroyed {len(destroyed)} window(s) after Alt+F4.")
            send(f"screendump {shot}", .7)
            shutil.copyfile(shot, out / "close.ppm")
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
    profiles = parser.add_mutually_exclusive_group()
    profiles.add_argument("--fat-profile", action="store_const", const=r"d:\profile", dest="profile",
                          help="Use a disposable FAT32 profile on D: with DOSFS on C:")
    profiles.add_argument("--profile", action="store_const", const=r"c:\profile",
                          help="Use an explicit profile on a disposable DOSFS disk")
    profiles.add_argument("--profile-image", type=Path,
                          help="Boot a disposable copy of a previous test's profile.raw on D:")
    parser.add_argument("--keep-profile", action="store_true",
                        help="Save the FAT32 disk after QEMU stops for another test boot")
    parser.add_argument("--cpus", type=int, choices=[1, 2], default=2)
    parser.add_argument("--observe", type=int, default=45,
                        help="Seconds to observe Firefox after loading XUL")
    parser.add_argument("--interact", action="store_true",
                        help="After a show request, capture Ctrl+L, about:about and Alt+F4")
    parser.add_argument("--click-address", action="store_true",
                        help="Click the address field instead of using Ctrl+L during --interact")
    parser.add_argument("--kvm", action="store_true")
    args = parser.parse_args()
    if args.click_address and not args.interact:
        parser.error("--click-address requires --interact")
    if args.profile_image:
        if not args.profile_image.is_file() or args.profile_image.stat().st_size != 512 * 1024 * 1024:
            parser.error("Expected a 512 MiB raw test profile image")
        args.profile = r"d:\profile"
    if args.keep_profile and args.profile != r"d:\profile":
        parser.error("--keep-profile requires --fat-profile or --profile-image")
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
        cmd[cmd.index("-smp") + 1] = str(args.cpus)
        cmd.extend(["-device", "qemu-xhci,id=hc", "-device", "usb-kbd", "-device", "usb-mouse"])
        volume = None
        if args.profile:
            disk = create(folder / "profile.raw", files=30)
            cmd.extend(["-drive", f"file={disk},format=raw,if=ide,index=0"])
            if args.profile.startswith("d:"):
                volume = attach_profile(cmd, folder, args.profile_image)
        with subprocess.Popen(cmd, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                exercise(vm, log, out, args.probe, args.profile, args.observe, args.interact,
                         args.click_address)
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
        if volume:
            # Read the profile only after QEMU has released the disk.
            if args.keep_profile:
                subprocess.run(["cp", "--sparse=always", volume, out / "profile.raw"], check=True)
            listing = subprocess.run(["mdir", "-b", "-i", volume, "::/profile"],
                                     stdout=subprocess.PIPE, check=True).stdout
            (out / "profile.txt").write_bytes(listing)
            files = {path.rsplit(b"/", 1)[-1].lower() for path in listing.splitlines()}
            if not {b"prefs.js", b"compatibility.ini"} <= files:
                raise RuntimeError(f"Missing Firefox profile files. See {out}")
            print("Verified profile preferences and compatibility file on D:")
        if args.interact:
            check_interaction(out)


if __name__ == "__main__":
    main()
