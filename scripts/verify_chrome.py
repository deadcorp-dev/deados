"""Launch a local Windows Chrome installation in a disposable QEMU guest, offline by default.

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

from storage_image import FILES, create
from verify_compositor import desktop_rgb, request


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
    """Check for the scene and text ink in QEMU's uncompressed RGB capture."""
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
    # Check independent CSS and SVG changes. The card alone can paint
    # before the browser has composited the mountain illustration.
    background = bytes.fromhex("f5dfac" if activated else "e6edf6")
    mountain = bytes.fromhex("bb5539" if activated else "177d99")
    teal = bytes.fromhex("166979")
    if (pixels.count(background * 8) * 8 < width * height // 20
            or pixels.count(teal * 8) < 64 or pixels.count(mountain * 8) < 64):
        return False
    # The birds share the text color. Require ink above and below the
    # mountains so an illustration with empty text boxes fails the check.
    ink = bytes.fromhex("17314c")
    return (pixels.count(ink, 0, pixels.find(mountain * 8)) >= 128
            and pixels.count(ink, pixels.rfind(mountain * 8)) >= 128)


def web_visible(path, stage):
    """Recognize the Chrome 159 HTTP prompt and the two different link layouts."""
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
    if stage in ("prompt", "continue"):
        # The dimmed page, white panel and focused button must all appear.
        color = "0d50bb" if stage == "prompt" else "0b57d0"
        return (pixels.count(bytes.fromhex("666666") * 8) * 8 > width * height // 3
                and pixels.count(bytes.fromhex("ffffff") * 8) * 8 > 80000
                and pixels.count(bytes.fromhex(color)) > 1500
                and (width, height) == (1024, 768)
                and pixels[3 * (230 * width + 714):][:3] == bytes.fromhex(color)
                and pixels[3 * (160 * width + 265):][:3] == bytes.fromhex("ffffff"))
    links = bytes.fromhex("0000ee")
    body = pixels[3 * width * (height // 7): -3 * width * 75]
    lower = body[3 * width * (height // 2):]
    if body.count(links) < 900 or body.count(bytes(3)) < 1000:
        return False
    if stage == "cern":
        return lower.count(links) < 10
    return stage == "project" and lower.count(links) > 100


def scroll_position(path):
    """Top of Chrome 159's vertical thumb in the 1024x768 HTTPS guest."""
    pixels = desktop_rgb(path)
    # Ignore the arrows and antialiased ends. A dimmed track (e.g. the
    # unresponsive page dialog) must not be mistaken for a stationary thumb.
    column = pixels[(193 * 1024 + 1003) * 3:711 * 1024 * 3:1024 * 3]
    return column.find(bytes([139]) * 12)


def exercise(vm, stream, run, args, serial):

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
        hold = " 30" if args.https_check else " 65"
        err = request(stream, "human-monitor-command", **{"command-line": "sendkey " + code + hold})
        if err:
            raise RuntimeError(err)
        time.sleep(.07 if args.https_check else .17)

    def shot(name):
        # Keep the QEMU display thread off slow shared host mounts. Publish
        # only completed snapshots to the artifact directory.
        def capture(fmt):
            path = serial.parent / f"{name}.{fmt}"
            request(stream, "screendump", filename=str(path), format=fmt)
            shutil.copyfile(path, run / path.name)

        try:
            capture("png")
        except RuntimeError as error:
            if "libpng" not in str(error):
                raise
        else:
            if name not in ("page", "activated", "cern", "project", "web"):
                return
        # The page assertions use raw RGB without an external PNG decoder.
        capture("ppm")

    try:
        wait("compositor present pid=")
        time.sleep(2)
        key("meta_l-r")
        wait("desktop PE role=1")
        time.sleep(2.5)
        key("spc")
        key("ctrl-a")
        time.sleep(.45)
        keys = {'"': "shift-apostrophe", "M": "shift-m", "A": "shift-a", "P": "shift-p",
                ",": "comma", "*": "shift-8", " ": "spc", ":": "shift-semicolon", "\\": "backslash", ".": "dot",
                "-": "minus", "=": "equal", "/": "slash", "_": "shift-minus"}
        for c in r"c:\chrome\chrome.exe" + args.arguments:
            key(keys.get(c, c))
        if args.https_check:
            time.sleep(4)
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
        web_stage = "prompt"
        next_capture = 0
        scroll = [-1, -1, 1, 1] + (["pgdn"] * 5 + ["pgup"] * 5) * 4 + ["home"]
        positions = []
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
            if args.scroll_check and ready and time.monotonic() >= next_capture:
                # Keep the raw scanout on the VM host. Retain one labelled
                # screenshot per input so a late recovery can't mask a stall.
                step = len(positions)
                shot(f"scroll{step:02d}")
                path = serial.parent / "thumb.ppm"
                request(stream, "screendump", filename=str(path), format="ppm")
                positions.append(scroll_position(path))
                print(f"Scroll {step} at {args.seconds - (deadline - time.monotonic()):.1f}s, "
                      f"thumb {positions[-1]}", flush=True)
                if step == len(scroll):
                    break
                action = scroll[step]
                if isinstance(action, int):
                    err = request(stream, "human-monitor-command",
                                  **{"command-line": f"mouse_move 0 0 {action}"})
                    if err:
                        raise RuntimeError(err)
                else:
                    key(action)
                next_capture = time.monotonic() + 5
            elif args.https_check and shown is not None and time.monotonic() >= next_capture:
                shot("https")
                next_capture = time.monotonic() + 10
            if args.https_check and args.interact and ready:
                # A cold profile can still be starting when the server
                # times out. Retry the original URL once on request.
                shot("before")
                key("ctrl-r")
                interacted = True
            elif args.web_check and ready and time.monotonic() >= next_capture:
                # The VM can reach only the reviewed HTTP fixture. Never
                # change persistent browser settings or accept a TLS error.
                log = serial.parent / "cern.log"
                records = log.read_text() if log.exists() else ""
                shot("web")
                capture = run / "web.ppm"
                if " / 200 " in records and web_stage != "project":
                    web_stage = "cern"
                if web_visible(capture, web_stage):
                    if web_stage == "prompt":
                        key("shift-tab")
                        web_stage = "continue"
                    elif web_stage == "continue":
                        key("spc")
                        web_stage = "waiting"
                    elif web_stage == "cern":
                        shot("cern")
                        key("tab")
                        key("ret")
                        web_stage = "project"
                    elif web_stage == "project" and " /hypertext/WWW/TheProject.html 200 " in records:
                        shot("project")
                        break
                next_capture = time.monotonic() + 3
            elif args.page_check and ready:
                interacted = True
                shot("prompt")
                # Escape cancels a pending navigation in a regular tab. A
                # fresh FAT profile normally opens without a profile dialog.
                if not args.fat_profile:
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
        if args.https_check and shown is not None and time.monotonic() >= deadline:
            # A large live page can occupy the renderer for several seconds
            # even after the corresponding browser controls accept input.
            key("ctrl-l")
            time.sleep(25)
            shot("address")
            if args.interact:
                # The first enabled toolbar button is Stop or Reload
                # on this fresh, single-entry history. Tab to site info.
                key("alt-shift-t")
                time.sleep(2)
                key("tab")
                time.sleep(2)
                key("spc")
                time.sleep(30)
                shot("connection")
        tail = serial.read_bytes()[offset:]
        (run / "launch.log").write_bytes(tail)
        print(tail.decode(errors="replace")[-1400:])
        if args.scroll_check:
            if len(positions) != len(scroll) + 1 or -1 in positions:
                raise RuntimeError("Incomplete scroll sequence or missing scrollbar. Inspect scroll captures.")
            if not (positions[0] < positions[1] < positions[2] > positions[3] > positions[4]):
                raise RuntimeError("Wheel did not move the page down twice and back up twice.")
            # Individual inputs can coalesce. Require progress on every leg.
            for i in range(4, len(scroll) - 1, 10):
                if not positions[i] < positions[i + 5] > positions[i + 10]:
                    raise RuntimeError(f"Page stopped responding during scroll steps {i} to {i + 10}")
            if positions[-1] != positions[0]:
                raise RuntimeError("Home did not restore the initial scroll position.")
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
                        help="Use a fresh FAT32 volume for the disposable profile directory on D:")
    parser.add_argument("--interact", action="store_true",
                        help="After a show request, focus the address bar, type without submitting and press Escape")
    parser.add_argument("--https-check", action="store_true",
                        help="Open the live US Microsoft homepage through two fixed TCP forwards. "
                             "Use --interact to reload once after --interact-delay seconds.")
    parser.add_argument("--scroll-check", action="store_true",
                        help="After --interact-delay, exercise the wheel, PageDown, PageUp and Home "
                             "on the HTTPS page for about four minutes")
    parser.add_argument("--web-check", action="store_true",
                        help="Allow the isolated guest to fetch two reviewed public CERN pages live")
    parser.add_argument("--page-check", action="store_true",
                        help="Stage the local page, dismiss the DOSFS profile dialog and test the button")
    parser.add_argument("--app-window", action="store_true",
                        help="Use Chrome's app window for the local page check")
    parser.add_argument("--tab-check", action="store_true",
                        help="Dismiss the startup dialog and check Ctrl+L, Ctrl+T and Ctrl+W")
    parser.add_argument("--memory-mib", type=int, choices=(2048, 4096), default=2048,
                        help="Guest memory in MiB")
    parser.add_argument("--cpus", type=int, choices=(1, 2), default=2)
    parser.add_argument("--interact-delay", type=int, default=10,
                        help="Seconds after the first show request before trying Ctrl+L")
    parser.add_argument("--bootstrap", action="store_true",
                        help="Diagnose only the executable and its startup dependencies")
    parser.add_argument("--seconds", type=int, default=10)
    parser.add_argument("--until-exit", action="store_true",
                        help="End the observation early if the initial process exits")
    args = parser.parse_args()
    if args.scroll_check and (not args.https_check or args.interact):
        parser.error("--scroll-check requires --https-check without --interact")
    if args.https_check:
        if args.bootstrap or args.tab_check or args.page_check or args.app_window or args.web_check:
            parser.error("--https-check requires a separate regular browser launch")
        from fixtures.chrome_https import HOSTS
        mappings = ",".join(f"MAP {host} 10.0.2.{100+i}" for i, host in enumerate(HOSTS))
        args.arguments = (args.arguments.removesuffix(" about:blank")
                          + f' --host-resolver-rules="{mappings}" https://www.microsoft.com/en-us/')
    if args.web_check:
        if args.bootstrap or args.interact or args.tab_check or args.page_check or args.app_window:
            parser.error("--web-check requires a separate full launch")
        args.arguments = (args.arguments.removesuffix(" about:blank")
                          + " --proxy-server=http=10.0.2.100:8080 --proxy-bypass-list=*.com"
                          + " --app=http://info.cern.ch/")
    if args.app_window and not args.page_check:
        parser.error("--app-window requires --page-check")
    if args.page_check:
        if args.bootstrap or args.interact or args.tab_check:
            parser.error("--page-check needs a full launch and its own keyboard sequence")
        target = " --app=file:///c:/check.html" if args.app_window else r" c:\check.html"
        args.arguments = args.arguments.removesuffix(" about:blank") + target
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
                        "--output", iso, "--fixture-tree", tree, "--brief-vm"], check=True)
        # Browser profile creation can exhaust the default directory while
        # the renderer is still starting. Use the larger supported geometry.
        disk = create(directory / "fresh.raw", files=30 if args.page_check or args.web_check or args.https_check else FILES)
        # Keep byte-at-a-time UART output local to the VM host. On WSL
        # writing each byte across the Windows mount can dominate startup.
        serial = directory / "serial.log"
        qmp = directory / "qmp"
        cd = ["-cdrom", str(iso)]
        if args.scsi_cd:
            cd = ["-device", "virtio-scsi-pci,id=scsi0",
                  "-drive", f"if=none,file={iso},id=bootcd,media=cdrom,format=raw,readonly=on",
                  "-device", "scsi-cd,drive=bootcd,bus=scsi0.0"]
        network = ["-nic", "none"]
        if args.https_check:
            relay = directory / "https.py"
            if not re.fullmatch(r"/[A-Za-z0-9_./-]+", str(relay)):
                parser.error("--https-check needs a simple temporary directory path")
            shutil.copyfile(ROOT / "scripts/fixtures/chrome_https.py", relay)
            forwards = [f"guestfwd=tcp:10.0.2.{100+i}:443-cmd:python3 {relay} {i}"
                        for i in range(len(HOSTS))]
            network = ["-netdev", "user,id=eth0,restrict=on," + ",".join(forwards),
                       "-device", "rtl8139,netdev=eth0"]
        if args.web_check:
            # There is no general Internet or LAN route. guestfwd runs a
            # fixed, read-only HTTP proxy once per connection, with no listener.
            proxy = directory / "cern.py"
            if not re.fullmatch(r"/[A-Za-z0-9_./-]+", str(proxy)):
                parser.error("--web-check needs a simple temporary directory path")
            shutil.copyfile(ROOT / "scripts/fixtures/chrome_web.py", proxy)
            network = ["-netdev", "user,id=eth0,restrict=on,"
                       f"guestfwd=tcp:10.0.2.100:8080-cmd:python3 {proxy}",
                       "-device", "rtl8139,netdev=eth0"]
        cmd = ["qemu-system-x86_64", "-machine", "pc",
               "-accel", "kvm" if args.kvm else "tcg", "-cpu", "host" if args.kvm else "max",
               "-smp", str(args.cpus), "-m", f"{args.memory_mib}M", "-vga", "std", "-boot", "order=d",
               *cd, *network, "-display", "none",
               "-serial", f"file:{serial}", "-qmp", f"unix:{qmp},server=on,wait=off",
               "-monitor", "none", "-no-reboot", "-audiodev", "none,id=sink",
               "-device", "intel-hda,id=sound", "-device", "hda-output,bus=sound.0,audiodev=sink",
               "-drive", f"file={disk},format=raw,if=ide,index=0"]
        if args.fat_profile:
            profile = directory / "profile.raw"
            with profile.open("xb") as file:
                # Sparse volume sized for FAT32 with page-sized clusters.
                file.truncate(512 * 1024 * 1024)
            subprocess.run(["mkfs.fat", "-F", "32", "-s", "8", str(profile)], check=True)
            cmd.extend(["-object", "iothread,id=fat_io",
                        "-drive", f"file={profile},format=raw,if=none,id=profile",
                        "-device", "virtio-blk-pci,drive=profile,disable-modern=on,iothread=fat_io"])
            # A bare drive root is not equivalent to a profile directory.
            # Leave explicitly selected alternate paths alone.
            if r"--user-data-dir=c:\p" in args.arguments.split():
                subprocess.run(["mmd", "-i", str(profile), "::p"], check=True)
                args.arguments = re.sub(r"(?<!\S)--user-data-dir=c:\\p(?!\S)",
                                        lambda _: r"--user-data-dir=d:\p", args.arguments)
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
                    exercise(vm, stream, run, args, serial)
                    request(stream, "quit")
                    vm.wait(8)
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(8)
                    except subprocess.TimeoutExpired:
                        vm.kill()
                        vm.wait()
                if serial.exists():
                    shutil.copyfile(serial, run / "serial.log")
                if args.https_check and args.fat_profile and r"--log-file=d:\p\test.log" in args.arguments.split():
                    # Read only the requested diagnostic log after shutdown.
                    subprocess.run(["mcopy", "-i", str(profile), "::p/test.log", str(run / "app.log")],
                                   stderr=subprocess.DEVNULL, check=False)
                if args.https_check and relay.with_suffix(".log").exists():
                    shutil.copyfile(relay.with_suffix(".log"), run / "https.log")
                if args.web_check and proxy.with_suffix(".log").exists():
                    shutil.copyfile(proxy.with_suffix(".log"), run / "web.log")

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
        if args.https_check:
            print("Inspect the screenshots for the Microsoft page and connection status. "
                  "TCP byte counts alone do not verify TLS or rendering.")
        if args.web_check:
            if not all(web_visible(run / (page + ".ppm"), page) for page in ("cern", "project")):
                raise RuntimeError("Live navigation incomplete. Inspect desktop, web.log and launch.log")
            print("Observed both live CERN responses, page text and links. Inspect cern and project.")
        if args.page_check:
            if not fixture_visible(run / "page.ppm"):
                raise RuntimeError("The offline page or its text was not visible. See the page capture and launch.log")
            if not fixture_visible(run / "activated.ppm", activated=True):
                raise RuntimeError("The page did not change color after Space. Inspect the captures.")
            print("Observed page colors and text pixels before and after Space. Inspect both captures for legibility.")


if __name__ == "__main__":
    main()
