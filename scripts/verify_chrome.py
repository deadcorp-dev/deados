"""Launch a local Windows Chrome installation in a disposable, offline QEMU guest.

Run with Linux/WSL Python from the repository root after scripts/build.py.
Neither the distribution ISO nor any existing disk or user profile is used.
"""
import argparse
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

from storage_image import create
from verify_compositor import request


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/chrome-start"


def stage(app, tree, bootstrap):
    version = max((d for d in app.iterdir() if re.fullmatch(r'\d+(\.\d+){3}', d.name)
                   and (d / 'chrome.dll').is_file()),
                  key=lambda p: tuple(map(int, p.name.split('.'))))
    files = [app / "chrome.exe", version / "Locales/en-US.pak"]
    files.extend(f for f in version.iterdir() if f.suffix.lower() in
                 ('.dll', '.pak', '.bin', '.dat', '.manifest', '.json', '.sig'))
    if bootstrap:
        files = [f for f in files if f.name in ("chrome.exe", "chrome_elf.dll")
                 or f.suffix == ".manifest"]
    print(f"Chrome {version.name}, {len(files)} application files", flush=True)
    for source in files:
        dest = tree / "Chrome" / source.relative_to(app)
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, dest)


def fixture_visible(path, activated=False):
    """Check the local page palette in QEMU's uncompressed RGB capture."""
    if not path.is_file():
        return False
    with path.open("rb") as stream:
        if stream.readline().strip() != b"P6":
            return False
        width, height = map(int, stream.readline().split())
        if stream.readline().strip() != b"255":
            return False
        pixels = stream.read()
    if len(pixels) != width * height * 3:
        return False
    # Require flat runs from both the page background and the teal
    # border/button. Browser UI or a blank tab alone cannot pass.
    background = bytes.fromhex("f5dfac" if activated else "e6edf6")
    teal = bytes.fromhex("166979")
    return pixels.count(background * 8) * 8 >= width * height // 20 and pixels.count(teal * 8) >= 64


def exercise(vm, stream, run, args):
    serial = run / "serial.log"

    def wait(marker):
        deadline = time.monotonic() + 300
        while vm.poll() is None and time.monotonic() < deadline:
            text = serial.read_text(errors="replace") if serial.exists() else ""
            if marker in text:
                return
            if 'panic' in text.lower():
                break
            time.sleep(.2)
        raise RuntimeError(f"Failed to reach {marker}")

    def key(code):
        err = request(stream, "human-monitor-command", **{"command-line": "sendkey " + code + " 65"})
        if err:
            raise RuntimeError(err)
        time.sleep(.17)

    def shot(name):
        try:
            request(stream, "screendump", filename=str(run / (name + ".png")), format="png")
        except RuntimeError as error:
            if "libpng" not in str(error):
                raise
        else:
            if name not in ("page", "activated"):
                return
        # The page assertions use raw RGB without an external PNG decoder.
        request(stream, "screendump", filename=str(run / (name + ".ppm")), format="ppm")

    try:
        wait("compositor present pid=")
        time.sleep(2)
        key("meta_l-r")
        wait("desktop PE role=1")
        time.sleep(2.5)
        key("spc")
        key("ctrl-a")
        time.sleep(.45)
        keys = {" ": "spc", ":": "shift-semicolon", "\\": "backslash", ".": "dot",
                "-": "minus", "=": "equal", "/": "slash", "_": "shift-minus"}
        for c in r"c:\chrome\chrome.exe" + args.arguments:
            key(keys.get(c, c))
        shot("run")
        offset = len(serial.read_bytes())
        if args.trace:
            request(stream,"human-monitor-command",**{"command-line":"log exec"})
        key("ret")
        time.sleep(3)
        shot("initial")
        deadline = time.monotonic() + args.seconds
        shown = None
        interacted = False
        page_stage = None
        next_capture = 0
        delay = args.interact_delay
        while time.monotonic() < deadline:
            captured = serial.read_bytes()[offset:]
            if b"deados: panic" in captured or b"deados: stop code=" in captured:
                break
            if args.until_exit and (process := re.search(rb"desktop PE role=4 pid=([0-9]+) ", captured)):
                if b"desktop process exited pid=" + process[1] + b" " in captured:
                    break
            if shown is None and re.search(rb"window show role=4 hwnd=\d+ mode=1\b", captured):
                shown = time.monotonic()
                shot("shown")
            ready = shown is not None and not interacted and time.monotonic() - shown >= delay
            if args.page_check and ready:
                interacted = True
                shot("prompt")
                key("esc")
                page_stage = "page"
                next_capture = time.monotonic() + 1
            elif page_stage and time.monotonic() >= next_capture:
                # The first show can precede both browser and renderer
                # startup. Keep checking for exits and panics between shots.
                shot(page_stage)
                activated = page_stage == "activated"
                if fixture_visible(run / (page_stage + ".ppm"), activated):
                    if activated:
                        break
                    key("spc")
                    page_stage = "activated"
                next_capture = time.monotonic() + 2
            elif args.interact and ready:
                interacted = True
                if args.tab_check:
                    shot("prompt")
                    key("esc")
                    time.sleep(8)
                shot("before")
                key("ctrl-l")
                for c in "deadostest":
                    key(c)
                time.sleep(2)
                shot("address")
                key("esc")
                if args.tab_check:
                    key("ctrl-t")
                    time.sleep(12)
                    shot("newtab")
                    key("ctrl-w")
                    time.sleep(8)
                    shot("closed")
            time.sleep(.5)
        if args.trace:
            request(stream,"human-monitor-command",**{"command-line":"log none"})
        shot("desktop")
        tail = serial.read_bytes()[offset:]
        (run / "launch.log").write_bytes(tail)
        print(tail.decode(errors="replace")[-1400:])
    except Exception:
        if vm.poll() is None:
            shot("error")
        raise


def report_launch(launch):
    """Report observable milestones only. A window handle can be message-only."""
    process = re.search(rb"desktop PE role=4 pid=([0-9]+) ", launch)
    if not process or b"DLL captured chrome_elf.dll" not in launch:
        raise RuntimeError("Chrome process creation was not observed. See run.png and launch.log")
    pid = process[1]
    handles = set(re.findall(rb"window created role=4 pid=" + pid + rb" hwnd=(\d+)", launch))
    top = set()
    message = set()
    for handle, parent in re.findall(rb"window geometry hwnd=(\d+) rect=\S+ parent=(\d+)", launch):
        if handle in handles:
            if parent == b"0":
                top.add(handle)
            elif int(parent) == (1 << 64) - 3:
                message.add(handle)
    print(f"Initial PID {int(pid)} created {len(handles)} window handles "
          f"({len(message)} HWND_MESSAGE, {len(top)} without parent).")
    failures = re.findall(rb"(?:load|procedure) pid=" + pid + rb" [^\r\n]*error=\d+ name=[^\r\n]+", launch)
    if failures:
        print("Last failed lookup (may be optional)", failures[-1].decode(errors="replace"))
    exited = re.search(rb"desktop process exited pid=" + pid + rb" status=(-?\d+)", launch)
    if exited:
        print(f"Initial process exited with status {int(exited[1])}. See launch.log.")
    else:
        print("No initial process exit observed. Inspect desktop.png for browser startup.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--application", type=Path,
                        default=Path("/mnt/c/Program Files/Google/Chrome/Application"))
    parser.add_argument("--arguments", default=r" --no-first-run --user-data-dir=c:\p about:blank")
    parser.add_argument("--trace", action="store_true", help="Record DeadOS runtime calls")
    parser.add_argument("--kvm", action="store_true", help="Use host KVM instead of TCG")
    parser.add_argument("--scsi-cd", action="store_true",
                        help="Use a VirtIO SCSI CD drive for the temporary ISO")
    parser.add_argument("--fat-profile", action="store_true",
                        help="Use a fresh FAT32 root on D: for the disposable profile")
    parser.add_argument("--interact", action="store_true",
                        help="After a show request, focus the address bar, type without submitting and press Escape")
    parser.add_argument("--page-check", action="store_true",
                        help="Stage the local rendering page, dismiss the dialog and press Space on its button")
    parser.add_argument("--tab-check", action="store_true",
                        help="Dismiss the startup dialog and check Ctrl+L, Ctrl+T and Ctrl+W")
    parser.add_argument("--cpus", type=int, choices=(1, 2), default=2)
    parser.add_argument("--interact-delay", type=int, default=10,
                        help="Seconds after the first show request before trying Ctrl+L")
    parser.add_argument("--bootstrap", action="store_true",
                        help="Diagnose only the executable and its startup dependencies")
    parser.add_argument("--seconds", type=int, default=10)
    parser.add_argument("--until-exit", action="store_true",
                        help="End the observation early if the initial process exits")
    args = parser.parse_args()
    if args.page_check:
        if args.bootstrap or args.interact or args.tab_check:
            parser.error("--page-check needs a full launch and its own keyboard sequence")
        args.arguments = args.arguments.removesuffix(" about:blank") + r" c:\check.html"
    args.interact |= args.tab_check
    if args.interact_delay < 0:
        parser.error("--interact-delay cannot be negative")
    if args.kvm and args.trace:
        parser.error("--trace requires TCG execution logging")
    OUT.mkdir(parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(dir=OUT, prefix="run-"))
    print(run, flush=True)
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        tree = directory / "tree"
        stage(args.application, tree, args.bootstrap)
        if args.page_check:
            shutil.copyfile(ROOT / "scripts/fixtures/chrome.html", tree / "check.html")
        iso = directory / "boot.iso"
        subprocess.run([sys.executable, "-B", ROOT / "scripts/image.py", ROOT,
                        "--output", iso, "--fixture-tree", tree], check=True)
        disk = create(directory / "fresh.raw")
        qmp = directory / "qmp"
        cd = ["-cdrom", str(iso)]
        if args.scsi_cd:
            cd = ["-device", "virtio-scsi-pci,id=scsi0",
                  "-drive", f"if=none,file={iso},id=bootcd,media=cdrom,format=raw,readonly=on",
                  "-device", "scsi-cd,drive=bootcd,bus=scsi0.0"]
        cmd = ["qemu-system-x86_64", "-machine", "pc",
               "-accel", "kvm" if args.kvm else "tcg", "-cpu", "host" if args.kvm else "max",
               "-smp", str(args.cpus), "-m", "2048M", "-vga", "std", "-boot", "order=d",
               *cd, "-nic", "none", "-display", "none",
               "-serial", f"file:{run / 'serial.log'}", "-qmp", f"unix:{qmp},server=on,wait=off",
               "-monitor", "none", "-no-reboot", "-audiodev", "none,id=sink",
               "-device", "intel-hda,id=sound", "-device", "hda-output,bus=sound.0,audiodev=sink",
               "-drive", f"file={disk},format=raw,if=ide,index=0"]
        if args.fat_profile:
            profile = directory / "profile.raw"
            with profile.open("xb") as file:
                file.truncate(64 * 1024 * 1024)
            subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", str(profile)], check=True)
            cmd.extend(["-drive", f"file={profile},format=raw,if=none,id=profile",
                        "-device", "virtio-blk-pci,drive=profile,disable-modern=on"])
            args.arguments = args.arguments.replace(r"--user-data-dir=c:\p",
                                                    "--user-data-dir=d:\\")
        if args.trace:
            from pe_contract import Image
            rt = Image(ROOT / "target/user/deados_runtime.dll")
            cmd.extend(["-D", str(directory / "runtime.log"), "-dfilter",
                        f"{rt.base:#x}..{rt.base + rt.image_bytes - 1:#x}"])
        with subprocess.Popen(cmd) as vm, socket.socket(socket.AF_UNIX) as sock:
            try:
                sock.settimeout(20)
                for _ in range(120):
                    try:
                        sock.connect(str(qmp))
                        break
                    except (FileNotFoundError, ConnectionRefusedError):
                        if vm.poll() is not None:
                            raise
                        time.sleep(.1)
                else:
                    raise RuntimeError("QMP unavailable")
                with sock.makefile("rwb", buffering=0) as stream:
                    stream.readline()
                    request(stream, "qmp_capabilities")
                    exercise(vm, stream, run, args)
                    request(stream, "quit")
                    vm.wait(8)
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(8)
                    except subprocess.TimeoutExpired:
                        vm.kill()


        if args.trace:
            methods = {rt.base+v:k for k,v in rt.exports().items() if isinstance(v,int)}
            with (directory / "runtime.log").open() as src, (run / "calls.txt").open("w") as out:
                for line in src:
                    if match := re.search(r"\[[\da-fA-F]+/([\da-fA-F]+)/",line):
                        name = methods.get(int(match[1],16))
                        if name:
                            print(name, file=out)

        launch = (run / "launch.log").read_bytes()
        if b"deados: panic" in launch or b"deados: stop code=" in launch:
            raise RuntimeError("Kernel stopped during launch. See launch.log")
        report_launch(launch)
        if args.page_check:
            if not fixture_visible(run / "page.ppm"):
                raise RuntimeError("The offline page was not visible. See the page capture and launch.log")
            if not fixture_visible(run / "activated.ppm", activated=True):
                raise RuntimeError("The page did not change color after Space. Inspect the captures.")
            print("Observed the offline page colors before and after Space. Inspect both captures for text.")


if __name__ == "__main__":
    main()
