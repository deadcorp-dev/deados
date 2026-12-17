"""Boot one unmodified DeadBoot image as an optical disc and a USB disk."""
import argparse
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time


def rgb_frame(path, width=1024, height=768):
    """Read a complete 8-bit RGB frame in QEMU screendump format."""
    parts = path.read_bytes().split(b"\n", 3)
    if (parts[:3] != [b"P6", f"{width} {height}".encode(), b"255"]
            or len(parts) != 4 or len(parts[3]) != width * height * 3):
        raise RuntimeError(f"Expected a complete {width} by {height} RGB frame in {path.name}")
    return parts[3]


def check_gears(send, wait, folder, reference, width=1024, height=768):
    # Move the cursor off the 300 by 300 client before comparing all pixels.
    for _ in range(3):
        send("mouse_move -60 -60", 0.15)

    def scene():
        send("screendump gears.ppm", 0.35)
        data = rgb_frame(folder / "gears.ppm", width, height)
        left, top = width // 2 - 150, height // 2 - 155
        return b"".join(data[(y*width+left)*3:(y*width+left+300)*3] for y in range(top, top+300))

    def moved(a, b):
        if sum(x != y for x, y in zip(a, b)) < 3000:
            raise RuntimeError("Gears did not move")

    send("sendkey meta_l-r 85", 1)
    wait(r"desktop PE role=1 pid=")
    for c in "glxgears":
        send(f"sendkey {c} 60")
    send("sendkey ret 80", 2)
    pid = wait(r"(?s)desktop PE role=1 pid=.*?desktop PE role=4 pid=(\d+) ").group(1)
    wait(r"DLL captured opengl32\.dll")
    moved(scene(), scene())
    send("sendkey spc 80", 0.8)
    paused = scene()
    if scene() != paused:
        raise RuntimeError("Paused gears moved")
    send("sendkey right 80", 0.5)
    moved(paused, scene())
    send("sendkey r 80", 0.5)
    reset = scene()
    # Rotation may already be near a whole tooth when paused.
    for channel, minimum in enumerate((12000, 3000, 2500)):
        count = sum(max(rgb) > 30 and rgb.index(max(rgb)) == channel
                    for rgb in zip(reset[::3], reset[1::3], reset[2::3]))
        if count < minimum:
            raise RuntimeError(f"Missing gear or wrong color {channel} ({count} pixels)")
    if reference:
        expected = rgb_frame(reference, 300, 300)
        differences = [abs(a-b) for a, b in zip(expected, reset)]
        errors = [max(rgb) for rgb in zip(differences[::3], differences[1::3], differences[2::3])]
        outside = sum(error > 1 for error in errors)
        print(f"OpenGL comparison {errors.count(0)} exact, {outside} outside +/-1 of 90000")
        if outside > 90:
            raise RuntimeError("Gears reset differs from the OpenGL reference")
    send("sendkey spc 80", 0.8)
    moved(scene(), scene())
    send("sendkey esc 80")
    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true")


def check_network_panel(send, folder):
    # The two-adapter 1024x768 guest has a fixed shell scale. Compare only
    # the popup body so clock changes, focus rectangles and the pointer on
    # the footer cannot affect the comparison.
    def body(label):
        send(f"screendump {label}.ppm", 0.35)
        pixels = rgb_frame(folder / f"{label}.ppm")
        return b"".join(pixels[(y*1024+720)*3:(y*1024+1015)*3] for y in range(522, 697))

    closed = body("network-closed")
    send("sendkey meta_l-b 80", 0.5)
    status = body("network-status")
    if status == closed or status.count(b"\xff\xff\xff") < 30000:
        raise RuntimeError("Network status did not open above the taskbar")
    send("sendkey ret 80", 0.4)
    details = body("network-details")
    if sum(a != b for a, b in zip(details, status)) < 1000:
        raise RuntimeError("Network details did not replace the status text")
    send("sendkey f5 80", 0.4)
    if body("network-refresh") != details:
        raise RuntimeError("Refresh lost network detail selection")
    send("sendkey esc 80", 0.4)
    if body("network-escape") != closed:
        raise RuntimeError("Escape did not dismiss network details")

    def click():
        send("mouse_button 1")
        send("mouse_button 0", 0.4)

    # Reach the lower right corner then move back to the network icon.
    for _ in range(9):
        send("mouse_move 70 70", 0.1)
    send("mouse_move -41 -7", 0.3)
    click()
    if body("network-click") != status:
        raise RuntimeError("Clicking the network icon did not reopen status")
    send("mouse_move -41 -17", 0.3)
    click()
    if body("network-footer") != details:
        raise RuntimeError("Mouse and keyboard network details differ")
    send("mouse_move -92 -60", 0.3)
    click()
    if body("network-outside") != closed:
        raise RuntimeError("Outside click did not dismiss network details")


def check_network(send, wait, folder):
    wait(r"network started=2 WLAN recognized=0 other=0 omitted=0")
    for subnet in (31, 32):
        wait(rf"DHCP bound address=10\.{subnet}\.0\.15 ")
    check_network_panel(send, folder)
    # Exercise IP Helper, both adapter indices and the empty WLAN inventory.
    send("sendkey meta_l-r 85", 1)
    wait(r"desktop PE role=1 pid=")

    def enter(command, delay=0.6):
        keys = {" ": "spc", "/": "slash", ".": "dot"}
        for char in command:
            send(f"sendkey {keys.get(char, char)} 50", 0.1)
        send("sendkey ret 65", delay)

    enter("cmd", 1)
    pid = wait(r"(?s)desktop PE role=1 pid=.*?desktop PE role=4 pid=(\d+) ").group(1)

    def report(label, command):
        enter("cls")
        enter(command)
        send(f"screendump {label}.ppm", 0.35)
        pixels = rgb_frame(folder / f"{label}.ppm")
        # Console output only, excluding the command, caret and taskbar.
        return b"".join(pixels[(y*1024+184)*3:(y*1024+824)*3] for y in range(195, 514))

    for _ in range(3):
        send("mouse_move -60 -60", 0.1)
    adapters = report("adapters", "ipconfig /all")
    first = report("first", "netdiag 1")
    second = report("second", "netdiag 2")
    if sum(a != b for a, b in zip(first, second)) < 1000:
        raise RuntimeError("Expected distinct Realtek and Intel diagnostics")
    send("set_link nic1 off")
    wait(r"RTL8139 link=down")
    wait(r"DHCP address withdrawn")
    offline = report("offline", "ipconfig /all")
    # The second interface's rows shift down when IPCONFIG adds two
    # diagnostic lines to the disconnected first adapter.
    stride = 640 * 3 * 16
    if (adapters[3*stride:10*stride] == offline[3*stride:10*stride]
            or adapters[11*stride:17*stride] != offline[13*stride:19*stride]):
        raise RuntimeError("Link loss did not isolate the first adapter")
    send("set_link nic1 on")
    wait(r"(?s)RTL8139 link=down.*RTL8139 link=up.*DHCP bound address=10\.31\.0\.15 ")
    if report("recovered", "ipconfig /all") != adapters:
        raise RuntimeError("Adapter list changed after link recovery")
    report("wireless", "netdiag /wlan")
    enter("exit")
    wait(rf"desktop process exited pid={pid} status=0 mappings_retired=true")


def guest(args, uefi, medium):
    firmware = "Uefi" if uefi else "Bios"
    name = f"{firmware}-{medium}" + ("-ehci" if args.ehci else "")
    print(f"Starting {name}", flush=True)
    with tempfile.TemporaryDirectory(prefix="deadboot-check-") as work:
        folder = Path(work)
        serial = folder / "serial.log"
        cmd = ["qemu-system-x86_64", "-machine", "q35,i8042=off", "-m", "1G", "-smp", "2",
               "-display", "none", "-vga", "std", "-no-reboot",
               "-monitor", "stdio", "-serial", f"file:{serial}",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-device", "usb-ehci,id=hc" if args.ehci else "qemu-xhci,id=hc",
               "-device", "usb-kbd,bus=hc.0,port=1"]
        if args.high_ram:
            # Put most RAM beyond the low PCI hole, even on large hosts.
            cmd[cmd.index("-machine") + 1] += ",max-ram-below-4g=2G"
            cmd[cmd.index("-m") + 1] = "32G"
        if args.network:
            for i, model in enumerate(("rtl8139", "e1000e"), 1):
                cmd += ["-netdev", f"user,id=lan{i},net=10.{30+i}.0.0/24,restrict=on",
                        "-device", f"{model},netdev=lan{i},id=nic{i},mac=52:54:00:ab:cd:0{i}"]
        else:
            cmd += ["-nic", "none"]
        if medium == "dual":
            cmd += ["-device", "usb-ehci,id=second", "-device", "usb-mouse,bus=second.0,port=1"]
        else:
            cmd += ["-device", "usb-mouse,bus=hc.0,port=2"]
        # Keep the older point-and-click cases on their calibrated geometry.
        width, height = (1366, 768) if medium == "wide" else (1024, 768)
        if args.wuxga:
            width, height = 1920, 1200
        cmd += ["-global", f"VGA.xres={width}", "-global", f"VGA.yres={height}"]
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
                    try:
                        pixels = rgb_frame(shot)
                    except RuntimeError:
                        # The firmware can still be switching video modes.
                        pixels = b""
                    start = ((384 - 144 + 48 + 38 * row + 3) * 1024 + 260) * 3
                    if pixels[start:start+3] == b"\x21\x62\xae":
                        return pixels
                if "entry magic" in log():
                    break
            raise RuntimeError(f"{name} did not highlight row {row}")

        with subprocess.Popen(cmd, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
            try:
                menu(0)
                if medium == "wide":
                    # Pause the timer and check wrapping in both directions.
                    send("sendkey up 75")
                    menu(4)
                    send("sendkey down 75")
                    initial = menu(0)
                    for key in ("left", "right", "l", "d"):
                        send(f"sendkey {key} 75")
                        if menu(0) != initial:
                            raise RuntimeError(f"Removed shortcut {key} changed the menu")
                if medium == "dual":
                    send("sendkey e 75")
                elif medium == "writes":
                    # No data disks are attached to this disposable guest.
                    send("sendkey w 75")
                elif medium != "cd":
                    for row in range(1, {"usb": 1, "checkpoint": 2, "basic": 3, "wide": 3, "scaled": 3}[medium] + 1):
                        send("sendkey down 75")
                        menu(row)
                    send("sendkey ret 75")
                wait(rf"boot handoff=DeadBoot slide=0x[0-9a-f]+ firmware={firmware}")
                summary = wait(r"boot regions=\d+ modules=[1-9]\d* command=([^\r\n]*)(?=[\r\n])")
                expected = {"usb": "", "cd": "verbose-boot", "dual": "verbose-boot ehci-usb",
                            "basic": "verbose-boot basic-display", "wide": "verbose-boot basic-display",
                            "scaled": "verbose-boot basic-display", "writes": "usb-fat32-write",
                            "checkpoint": "verbose-boot verify-boot"}[medium]
                if medium in ("checkpoint", "basic", "wide", "scaled"):
                    wait("software graphics requested")
                else:
                    wait(r"Gen6 BLT skipped \(no Intel panel owner\)")
                    wait(r"Gen6 RCS skipped \(no Intel panel owner\)")
                if args.iwl6300_rx or args.iwl6300_calibrate or args.iwl6300_runtime or args.iwl6300_scan or args.iwl6300_lab:
                    wait(r"WLAN firmware integrity=true")
                    if medium == "cd":
                        mode = next(m for m in ("rx", "calibrate", "runtime", "scan", "lab")
                                    if getattr(args, "iwl6300_" + m))
                        expected += " iwl6300-" + mode
                if summary.group(1).strip() != expected:
                    raise RuntimeError(summary.group(0))
                if args.ehci:
                    if medium == "dual":
                        wait("EHCI devices=1 keyboard=true mouse=false")
                        wait("EHCI devices=1 keyboard=false mouse=true")
                    else:
                        wait("EHCI devices=2 keyboard=true mouse=true")
                    wait("input ready keyboard=usb mouse=usb polling=true")
                if medium == "checkpoint":
                    # The checkpoint clears the screen before the final summary.
                    wait(r"(?s)Desktop +1024x768 +1:1.*Gen6 copy check passed \(shadow GGTT, CPU only\)")
                    wait(r"Gen6 3D check +passed \(3 scenes \+ batch recovery \+ 64x64, CPU only\)")
                    wait(r"USB +keyboard=true mouse=true")
                    if args.ehci:
                        wait("EHCI halted, bus mastering disabled")
                    if vm.wait(timeout=60) != 33 or "compositor present" in log():
                        raise RuntimeError(log()[-1600:])
                else:
                    if args.high_ram:
                        mib = int(wait(r"managed RAM=(\d+) MiB")[1])
                        page = int(wait(r"physical page=(0x[0-9a-f]+)")[1], 16)
                        root = int(wait(r"desktop PE role=0 pid=\d+ tid=\d+ root=(0x[0-9a-f]+)")[1], 16)
                        if not 31 * 1024 <= mib <= 32 * 1024 or min(page, root) < 1 << 32:
                            raise RuntimeError(f"Unexpected RAM {mib} MiB page={page:#x} root={root:#x}")
                        print(f"{name} managed {mib} MiB page={page:#x} desktop root={root:#x}", flush=True)
                    if medium in ("basic", "wide", "scaled"):
                        wait("display runtime modes=false")
                    if args.wuxga:
                        wait("display runtime modes=false")
                        wait("framebuffer ready 1920x1200")
                        wait(r"compositor present pid=\d+ fence=\d+ pixels=2304000")
                    else:
                        wait("compositor present pid=")
                    time.sleep(1)
                    if args.network:
                        check_network(send, wait, folder)
                        print(f"Passed {name} network panel, two DHCP leases, IPCONFIG, NETDIAG and link recovery", flush=True)
                        return
                    if args.gears or args.wuxga:
                        check_gears(send, wait, folder, args.gears_reference, width, height)
                        print(f"Passed {name} Gears motion, pause, controls and teardown", flush=True)
                        return
                    if medium in ("wide", "scaled"):
                        setup = wait(r"framebuffer ready (\d+)x(\d+)")
                        w, h = map(int, setup.groups())
                        send("screendump panel.ppm", 0.4)
                        output = wait(r"boot: framebuffer (\d+)x(\d+) pitch=(\d+)")
                        ow, oh, pitch = map(int, output.groups())
                        rgb_frame(folder / "panel.ppm", ow, oh)
                        # OVMF can advertise 1366 while DISPI rounds its active
                        # and virtual widths down to 1360. Keep the GOP desktop.
                        rounded = (uefi and medium == "wide" and (w, h) == (1366, 768)
                                   and (ow, oh, pitch) == (1360, 768, 5440))
                        if ((not rounded and (w, h) != (ow, oh))
                                or medium == "wide" and (ow < 1280 or ow*10 < oh*16)
                                or medium == "scaled" and (ow, oh) != (1024, 768)):
                            raise RuntimeError(f"Bad desktop {w}x{h} or panel {ow}x{oh}")
                        # Exercise the fixed-target scaler using the real Settings
                        # page and wait for its 15-second confirmation to expire.
                        def click(button=1):
                            send(f"mouse_button {button}")
                            send("mouse_button 0", 0.5)

                        def move(x, y):
                            while x or y:
                                dx, dy = max(-75, min(75, x)), max(-75, min(75, y))
                                send(f"mouse_move {dx} {dy}", 0.12)
                                x, y = x - dx, y - dy

                        move(5, 5)
                        click(2)
                        send("sendkey up 75")
                        send("sendkey ret 75", 1)
                        # The Advanced report is modal and must not apply a
                        # change. Compare the center away from focus cues,
                        # the pointer, and the taskbar clock.
                        def center(label):
                            send(f"screendump {label}.ppm", 0.4)
                            frame = rgb_frame(folder / f"{label}.ppm", ow, oh)
                            region = bytearray()
                            for y in range(oh // 2 - 60, oh // 2 + 60):
                                i = (y * ow + ow // 2 - 80) * 3
                                region.extend(frame[i:i + 160 * 3])
                            return region

                        move(20, -93)
                        click()
                        move(42, 166)
                        settings = center("settings")
                        click()
                        report = center("advanced")
                        if sum(a != b for a, b in zip(settings, report)) < 1000:
                            raise RuntimeError("Advanced did not open the display report")
                        send("sendkey ret 75", 0.6)
                        if center("returned") != settings:
                            raise RuntimeError("Enter did not restore Display Properties")
                        offset, desired = (31, "1024x576") if medium == "wide" else (61, "1366x768")
                        for x, y in [(-63, -41), (-46, offset), (116, 60 - offset)]:
                            move(x, y)
                            click()
                        wait(f"display mode changed {desired}x32")
                        send("screendump scaled.ppm", 0.4)
                        rgb_frame(folder / "scaled.ppm", ow, oh)
                        wait(f"display mode changed {w}x{h}x32")
                        print(f"Passed {name}  {w}x{h} -> {desired} -> {w}x{h} on {ow}x{oh}", flush=True)
                        return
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
    parser.add_argument("--high-ram", action="store_true",
                        help="Use 32 GiB with a 2 GiB PCI hole and check high desktop page tables")
    wireless = parser.add_mutually_exclusive_group()
    wireless.add_argument("--iwl6300-lab", action="store_true",
                          help="Check staging and the opt-in wireless diagnostics entry")
    wireless.add_argument("--iwl6300-scan", action="store_true",
                          help="Check Intel firmware staging and passive scan boot option")
    wireless.add_argument("--iwl6300-runtime", action="store_true",
                          help="Check Intel firmware staging and runtime replay boot option")
    wireless.add_argument("--iwl6300-calibrate", action="store_true",
                          help="Check Intel firmware staging and the default calibration option")
    wireless.add_argument("--iwl6300-rx", action="store_true",
                        help="Check the optional Intel firmware module and default RX boot option")
    profile = parser.add_mutually_exclusive_group()
    profile.add_argument("--checkpoint", action="store_true", help="Only check the pre-desktop CPU diagnostics")
    profile.add_argument("--ehci", action="store_true", help="Check EHCI input, dual controllers and stop")
    profile.add_argument("--gears", action="store_true", help="Check Gears motion and keyboard controls")
    profile.add_argument("--network", action="store_true", help="Check two independent Ethernet adapters and WLAN discovery")
    profile.add_argument("--wuxga", action="store_true", help="Check Gears and BasicDisplay composition at 1920x1200")
    profile.add_argument("--wide", action="store_true", help="Only check laptop resolution and rollback")
    parser.add_argument("--gears-reference", type=Path, help="Compare Gears with a Windows PPM")
    options = parser.parse_args()
    if options.gears_reference and not (options.gears or options.wuxga):
        parser.error("--gears-reference requires --gears or --wuxga")
    cases = ("wide", "scaled") if options.wide else ("cd", "usb", "checkpoint", "basic", "writes")
    if options.wuxga or options.gears or options.network:
        cases = ("cd",)
    if options.ehci:
        cases = ("cd", "dual", "checkpoint")
    if options.checkpoint:
        cases = ("checkpoint",)
    for efi in (False, True):
        for mode in cases:
            guest(options, efi, mode)
